//! Canonical layers compiled into the shared renderers and blending compositor.
//! No I/O, clocks, SDKs, producers or executable connector definitions live here.
//! A preview owns its own instance and supplies synthetic input/facts explicitly.
use crate::automation::{AutomationConfig, AutomationRuntime, Rule, RuleMode, Scene};
use crate::catalog;
use crate::compositor::{self, KeyMask};
use crate::device::DeviceInfo;
use crate::external::{EventBatch, Snapshot};
use crate::focus::{self, FocusConfig};
use crate::key_targets::canonical_coord;
use crate::layout::{MatrixCoord, Zone, target_order};
use crate::meter::{
    FieldBatch, FieldProvider, FieldSignal, MeterReading, MetricSample, MetricSet, MetricSnapshot,
    ReadingSample, Readings, SignalReading, SignalSlot,
};
use crate::reactive::ReactiveSimulation;
use crate::render::{Color, Frame, PaletteName, RenderContext};
use crate::ripple::{KeyGeometry, RippleSimulation};
use crate::setup::{Activation, Layer, Renderer, SetupDocument, Target};
use crate::signal_condition::{CompiledGroup, Evaluation, Verdict};
use crate::signal_pulse::Breath;
use crate::transitions::{FrameTransition, TransitionInspection};
use std::collections::BTreeSet;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Requirements {
    /// At most one enabled analog consumer is allowed, even across conditions.
    pub analog_input: bool,
    pub named_targets: bool,
    pub light_bar: bool,
    pub metrics: MetricSet,
}

enum Simulation {
    None,
    Reactive(Box<ReactiveSimulation>),
    Ripples(Box<RippleSimulation>),
}

struct CompiledLayer {
    transition: FrameTransition,
    definition: Layer,
    signal: Option<SignalSlot>,
    show_when: Option<CompiledGroup>,
    // Simulation never latches an alert into the live reading.
    live_band: Option<usize>,
    preview_band: Option<usize>,
    band: Option<usize>,
    breath: Option<Breath>,
    coordinates: Vec<MatrixCoord>,
    zones: Vec<Zone>,
    simulation: Simulation,
    variant_simulations: Vec<Simulation>,
    variant_conditions: AutomationRuntime,
}

/// The one selected appearance before cross-layer occlusion. No UI or I/O.
#[derive(Clone, Copy, Debug)]
pub struct SelectedAppearance<'a> {
    pub layer_id: &'a str,
    /// None means the compatible base/fallback appearance.
    pub variant_id: Option<&'a str>,
    pub activation: &'a Activation,
    pub renderer: &'a Renderer,
    pub brightness: u8,
    pub started: Option<Duration>,
    pub expires: Option<Duration>,
    /// Conditional animation time on the evaluator's unscaled clock.
    /// None for Always appearances, which use the caller's setup elapsed time.
    pub elapsed: Option<Duration>,
}

pub struct CompiledSetup {
    layers: Vec<CompiledLayer>,
    conditions: AutomationRuntime,
    requirements: Requirements,
    input_available: bool,
    readings: Readings,
}

/// Cached evaluator evidence, including appearances that lost internal priority.
#[derive(Clone, Debug)]
pub struct AppearanceCondition<'a> {
    pub variant_id: Option<&'a str>,
    pub name: &'a str,
    pub enabled: bool,
    pub activation: &'a Activation,
    pub matched: bool,
    /// Condition eligibility before layer/appearance enablement and input gating.
    pub active: bool,
    pub started: Option<Duration>,
    pub expires: Option<Duration>,
}

/// Per-layer diagnostics for control and the desktop. Values retain the native
/// signal precision. Resolved RGB precedes brightness and compositing.
#[derive(Debug, serde::Serialize)]
pub struct VisualizationReading {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_when: Option<crate::signal_condition::ConditionReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activation_active: Option<bool>,
    pub signal_id: String,
    pub health: crate::meter::Health,
    pub active: bool,
    pub value_bp: Option<u16>,
    pub value_milli: Option<i64>,
    pub unit: Option<String>,
    #[serde(flatten)]
    pub output: VisualizationOutput,
}

#[derive(Debug, serde::Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum VisualizationOutput {
    SignalPulse {
        period_ms: Option<u32>,
        brightness: Option<u8>,
    },
    ThresholdIndicator {
        band: Option<usize>,
        resolved_rgb: Option<[u8; 3]>,
    },
    GradientMeter {
        normalized_bp: Option<u16>,
        lit_count: usize,
    },
    ColorScale {
        resolved_rgb: Option<[u8; 3]>,
        clamped: bool,
    },
}

pub struct LayerInspection<'a> {
    pub definition: &'a Layer,
    pub signal: Option<SignalReading<'a>>,
    pub meter: Option<MeterReading<'a>>,
    /// Selected-key membership from `inspect_key`; false for `inspect_layers`.
    pub covers: bool,
    pub target_mask: KeyMask,
    pub conditions: Vec<AppearanceCondition<'a>>,
    pub show_when: Option<Evaluation>,
}

impl CompiledSetup {
    /// Read-only evidence from this compiled document and its existing evaluators.
    /// Does not observe facts, replay events, or create another evaluator.
    pub fn inspect_key(
        &self,
        ctx: &RenderContext<'_>,
        coord: MatrixCoord,
    ) -> Vec<LayerInspection<'_>> {
        let mut layers = self.inspect_layers(ctx);
        for layer in &mut layers {
            layer.covers = ctx
                .layout
                .targets()
                .find(|key| key.coord == coord)
                .is_some_and(|key| layer.target_mask.contains(key));
        }
        layers
    }

    /// Cached eligibility and compiled targets for the complete logical stack.
    /// No renderer runs here, including for inactive/disabled layers.
    pub fn inspect_layers(&self, ctx: &RenderContext<'_>) -> Vec<LayerInspection<'_>> {
        self.layers
            .iter()
            .map(|layer| {
                let condition =
                    |id, name, enabled, activation, runtime: &AutomationRuntime, variant_id| {
                        let timing = runtime.activation_timing(id);
                        AppearanceCondition {
                            variant_id,
                            name,
                            enabled,
                            activation,
                            matched: matches!(activation, Activation::Always {})
                                || runtime.is_matched(id),
                            active: activation_active(id, activation, runtime),
                            started: timing.map(|(start, _)| start),
                            expires: timing.and_then(|(_, end)| end),
                        }
                    };
                let definition = &layer.definition;
                let mut conditions = vec![condition(
                    &definition.id,
                    "Base / fallback",
                    true,
                    &definition.activation,
                    &self.conditions,
                    None,
                )];
                conditions.extend(definition.variants.iter().map(|v| {
                    condition(
                        &v.id,
                        &v.name,
                        v.enabled,
                        &v.activation,
                        &layer.variant_conditions,
                        Some(v.id.as_str()),
                    )
                }));
                LayerInspection {
                    definition,
                    signal: layer.reading(&self.readings),
                    meter: layer.meter(&self.readings),
                    covers: false,
                    target_mask: layer.target_mask(ctx),
                    conditions,
                    show_when: layer.evaluation(),
                }
            })
            .collect()
    }

    /// Validates all data and resource conflicts before any live acquisition.
    pub fn compile(document: &SetupDocument) -> Result<Self, String> {
        Self::compile_with_fields(document, &[])
    }

    /// Supply additional numeric definitions in memory, without extending
    /// persisted setup versions or granting access to a connection.
    pub fn compile_with_fields(
        document: &SetupDocument,
        fields: &[FieldSignal],
    ) -> Result<Self, String> {
        document.validate_with_fields(fields)?;
        // Resolve demand before binding shared slots, even when the first
        // consumer is disabled or the conditions initially hide the layer.
        let required: BTreeSet<_> = document
            .layers
            .iter()
            .filter(|layer| layer.enabled)
            .flat_map(Layer::signal_ids)
            .collect();
        let mut readings = Readings::default();
        let mut requirements = Requirements::default();
        let mut analog_count = 0;
        let mut conditions = AutomationConfig::default();
        // Conditions use the existing lease/event/transition evaluator; its scene
        // is only a validated placeholder and is never rendered.
        conditions
            .scenes
            .insert("condition".into(), Scene::default());
        let mut layers = Vec::new();
        for definition in &document.layers {
            let mut bind = |id: &str| {
                readings.bind(
                    id,
                    &mut requirements.metrics,
                    document,
                    fields,
                    required.contains(id),
                )
            };
            let signal = definition.renderer.signal_id().map(&mut bind);
            let show_when = definition.show_when.as_ref().map(|group| group.bind(bind));
            let simulation = Simulation::for_renderer(&definition.renderer);
            let variant_simulations = definition
                .variants
                .iter()
                .map(|variant| Simulation::for_renderer(&variant.renderer))
                .collect();
            // Mutually exclusive appearances are a single logical SDK consumer.
            if definition.enabled
                && (needs_input(&definition.renderer)
                    || definition
                        .variants
                        .iter()
                        .any(|v| v.enabled && needs_input(&v.renderer)))
            {
                analog_count += 1;
            }
            let mut variant_config = AutomationConfig::default();
            variant_config
                .scenes
                .insert("condition".into(), Scene::default());
            for variant in &definition.variants {
                if let Some(rule) = activation_rule(&variant.id, &variant.activation) {
                    variant_config.rules.push(rule);
                }
            }
            let mut coordinates = Vec::new();
            let mut target_zones = Vec::new();
            if let Target::Selection {
                zones,
                keys,
                groups,
            } = &definition.target
            {
                target_zones.extend(zones.iter().copied().map(Zone::from));
                for name in keys
                    .iter()
                    .chain(groups.iter().flat_map(|id| document.groups[id].iter()))
                {
                    let coord = canonical_coord(name).expect("validated key");
                    for pixel in coord.expand() {
                        if !coordinates.contains(&pixel) {
                            coordinates.push(pixel);
                        }
                    }
                }
                if matches!(definition.renderer, Renderer::GradientMeter { .. }) {
                    // Selection order must not change the physical fill direction.
                    coordinates.sort_by_key(|&coord| target_order(coord));
                }
                requirements.named_targets |= !coordinates.is_empty();
                requirements.light_bar |= coordinates.iter().any(|c| c.is_bar());
            }
            if let Some(rule) = activation_rule(&definition.id, &definition.activation) {
                conditions.rules.push(rule);
            }
            layers.push(CompiledLayer {
                transition: FrameTransition::default(),
                definition: definition.clone(),
                signal,
                show_when,
                live_band: None,
                preview_band: None,
                band: None,
                breath: None,
                coordinates,
                zones: target_zones,
                simulation,
                variant_simulations,
                variant_conditions: AutomationRuntime::new(variant_config)?
                    .follow_state_leases()
                    .configured_event_durations(),
            });
        }
        if analog_count > 1 {
            return Err(
                "at most one enabled analog-input layer (ripples or reactive) is supported".into(),
            );
        }
        requirements.analog_input = analog_count == 1;
        Ok(Self {
            layers,
            conditions: AutomationRuntime::new(conditions)?.configured_event_durations(),
            requirements,
            input_available: true,
            readings,
        })
    }

    /// Install after observing the current tick. Replace the whole frame so
    /// omitted metrics cannot keep a previous value.
    pub fn set_metric_snapshot(&mut self, metrics: MetricSnapshot) {
        self.set_readings(metrics, |_, _| None);
    }

    /// Read each demanded connection cache once. This callback must not do I/O.
    pub fn set_readings(
        &mut self,
        metrics: MetricSnapshot,
        read: impl FnMut(FieldProvider, &str) -> Option<FieldBatch>,
    ) {
        self.readings.capture(metrics, read);
        self.update_signal_state();
    }

    pub fn set_preview_samples(&mut self, mut lookup: impl FnMut(&str) -> Option<MetricSample>) {
        self.set_preview_readings(|id| lookup(id).map(ReadingSample::System));
    }

    /// Replace private preview inputs by signal ID before normalization.
    pub fn set_preview_readings(&mut self, lookup: impl FnMut(&str) -> Option<ReadingSample>) {
        self.readings.set_preview(lookup);
        self.update_signal_state();
    }

    fn update_signal_state(&mut self) {
        for layer in &mut self.layers {
            if layer.definition.enabled
                && let Some(group) = &mut layer.show_when
            {
                group.update(&self.readings);
                if group.evaluation.result != Verdict::Pass || !layer.has_sample(&self.readings) {
                    layer.breath = None;
                }
            }
            // Track threshold history independently of conditional visibility.
            let Renderer::ThresholdIndicator { threshold, .. } = &layer.definition.renderer else {
                continue;
            };
            let (live, preview) = self
                .readings
                .samples(layer.signal.expect("compiled indicator"));
            layer.live_band = live
                .value_milli()
                .and_then(|v| threshold.resolve(v, layer.live_band));
            layer.preview_band = preview
                .and_then(|s| s.value_milli())
                .and_then(|v| threshold.resolve(v, layer.preview_band));
            layer.band = if preview.is_some() {
                layer.preview_band
            } else {
                layer.live_band
            };
        }
    }

    /// Sequence and receipt age shared by all fields in the captured batch.
    pub fn field_publication(
        &self,
        provider: FieldProvider,
        connection_id: &str,
    ) -> Option<(u64, Duration)> {
        self.readings.publication(provider, connection_id)
    }

    pub fn visualizations(&self) -> std::collections::BTreeMap<String, VisualizationReading> {
        self.layers
            .iter()
            .filter_map(|layer| {
                let reading = layer.reading(&self.readings)?;
                let active = layer.appearance(&self.conditions).is_some()
                    && layer.has_sample(&self.readings);
                let sample = reading.sample;
                let (value_bp, value_milli) = match sample {
                    ReadingSample::System(s) => (s.value_bp(), None),
                    ReadingSample::Field(_) => (None, sample.value_milli().map(|v| v.get())),
                };
                let output = match &layer.definition.renderer {
                    Renderer::SignalPulse { pulse, .. } => VisualizationOutput::SignalPulse {
                        period_ms: pulse.period_ms(reading),
                        brightness: active
                            .then(|| layer.breath.map_or(pulse.low_brightness, |s| s.brightness)),
                    },
                    Renderer::ThresholdIndicator { threshold, .. } => {
                        VisualizationOutput::ThresholdIndicator {
                            band: layer.band,
                            resolved_rgb: sample
                                .value_milli()
                                .and_then(|_| threshold.color(layer.band)),
                        }
                    }
                    Renderer::ColorScale { stops, .. } => {
                        let raw = sample.value_milli();
                        let range = stops.stops();
                        VisualizationOutput::ColorScale {
                            resolved_rgb: raw.map(|value| {
                                let color = stops.resolve(value);
                                [color.red, color.green, color.blue]
                            }),
                            clamped: raw.is_some_and(|v| {
                                v.get() < range[0].value_milli
                                    || v.get() > range[range.len() - 1].value_milli
                            }),
                        }
                    }
                    Renderer::GradientMeter { .. } => {
                        let meter = reading.meter(&layer.coordinates);
                        VisualizationOutput::GradientMeter {
                            normalized_bp: meter.normalized_bp,
                            lit_count: if active { meter.lit_count } else { 0 },
                        }
                    }
                    _ => return None,
                };
                Some((
                    layer.definition.id.clone(),
                    VisualizationReading {
                        show_when: layer
                            .show_when
                            .as_ref()
                            .filter(|_| layer.definition.enabled)
                            .map(|group| group.report(&self.readings)),
                        activation_active: layer.show_when.as_ref().map(|_| {
                            activation_active(
                                &layer.definition.id,
                                &layer.definition.activation,
                                &self.conditions,
                            )
                        }),
                        signal_id: reading.signal_id.into(),
                        health: sample.health(),
                        active,
                        value_bp,
                        value_milli,
                        unit: reading.unit.map(str::to_owned),
                        output,
                    },
                ))
            })
            .collect()
    }

    /// Cached evidence independent of renderer health and external activation.
    pub fn signal_condition(&self, layer_id: &str) -> Option<Evaluation> {
        self.layers
            .iter()
            .find(|l| l.definition.id == layer_id)?
            .evaluation()
    }

    pub fn signal_reading(&self, layer_id: &str) -> Option<SignalReading<'_>> {
        self.layers
            .iter()
            .find(|layer| layer.definition.id == layer_id)?
            .reading(&self.readings)
    }

    pub fn meter_reading(&self, layer_id: &str) -> Option<MeterReading<'_>> {
        self.layers
            .iter()
            .find(|layer| layer.definition.id == layer_id)?
            .meter(&self.readings)
    }

    pub fn requirements(&self) -> Requirements {
        self.requirements
    }

    /// Adopt a fully compiled/device-validated candidate after persistence.
    /// No fallible work, hardware acquisition, or producer lifecycle occurs here.
    /// Unchanged renderers retain simulations; unchanged activation declarations
    /// retain their deadlines. New conditions baseline current state, not events.
    pub fn reconfigure(
        &mut self,
        mut candidate: Self,
        snapshot: &Snapshot,
        events: &EventBatch,
        now: Duration,
    ) {
        self.observe(snapshot, events, now);
        candidate.baseline(snapshot, now);
        let preserved: Vec<_> = candidate
            .layers
            .iter()
            .filter_map(|layer| {
                self.layers
                    .iter()
                    .find(|old| {
                        old.definition.id == layer.definition.id
                            && old.definition.enabled == layer.definition.enabled
                            && old.definition.activation == layer.definition.activation
                    })
                    .map(|_| layer.definition.id.as_str())
            })
            .collect();
        candidate
            .conditions
            .preserve_rules_from(&self.conditions, &preserved);
        for layer in &mut candidate.layers {
            if let Some(old) = self.layers.iter_mut().find(|old| {
                old.definition.id == layer.definition.id
                    && old.definition.enabled == layer.definition.enabled
            }) {
                if let (
                    Renderer::SignalPulse {
                        signal_id: prior, ..
                    },
                    Renderer::SignalPulse { signal_id, .. },
                ) = (&old.definition.renderer, &layer.definition.renderer)
                    && prior == signal_id
                    && old.definition.activation == layer.definition.activation
                {
                    layer.breath = old.breath;
                }
                if old.definition.renderer == layer.definition.renderer {
                    std::mem::swap(&mut layer.simulation, &mut old.simulation);
                }
                let mut preserved_variants = Vec::new();
                for (index, variant) in layer.definition.variants.iter().enumerate() {
                    if let Some((old_index, old_variant)) = old
                        .definition
                        .variants
                        .iter()
                        .enumerate()
                        .find(|(_, old)| old.id == variant.id && old.enabled == variant.enabled)
                    {
                        if old_variant.activation == variant.activation {
                            preserved_variants.push(variant.id.as_str());
                        }
                        if old_variant.renderer == variant.renderer {
                            std::mem::swap(
                                &mut layer.variant_simulations[index],
                                &mut old.variant_simulations[old_index],
                            );
                        }
                    }
                }
                layer
                    .variant_conditions
                    .preserve_rules_from(&old.variant_conditions, &preserved_variants);
            }
        }
        candidate.input_available = self.input_available;
        candidate.readings.retain_from(
            &self.readings,
            self.requirements.metrics,
            candidate.requirements.metrics,
        );
        candidate.update_signal_state();
        *self = candidate;
    }

    pub fn validate_device(&self, info: &DeviceInfo) -> Result<(), String> {
        if self.requirements.analog_input
            || self.requirements.named_targets
            || self.layers.iter().any(|layer| layer.signal.is_some())
        {
            crate::key_targets::validate_device(info)?;
        }
        Ok(())
    }

    pub fn event_cursor(&self) -> u64 {
        self.conditions.event_cursor()
    }

    /// Resume baselines leased state but deliberately discards historical events.
    pub fn baseline(&mut self, snapshot: &Snapshot, now: Duration) {
        self.conditions.baseline(snapshot, now);
        for layer in &mut self.layers {
            layer.variant_conditions.baseline(snapshot, now);
            layer.breath = None;
            layer.transition.clear();
        }
    }

    pub fn observe(&mut self, snapshot: &Snapshot, events: &EventBatch, now: Duration) {
        if now < self.conditions.observed_at() {
            return;
        }
        self.readings.advance(now - self.conditions.observed_at());
        self.update_signal_state();
        self.conditions.observe(snapshot, events, now);
        for layer in &mut self.layers {
            layer.variant_conditions.observe(snapshot, events, now);
            // Expiry/removal is a safety boundary, not a visual fade to stale
            // pixels. Check provenance too: a rapid retarget's frozen frame can
            // still contain an older appearance than its displayed endpoint.
            let invalid = layer
                .transition
                .history_ids()
                .any(|id| !layer.history_available(id, &self.conditions, snapshot, now));
            if invalid || layer.appearance(&self.conditions).is_none() {
                layer.breath = None;
                layer.transition.clear();
            }
        }
    }

    /// Registry failure hides only conditional layers.
    pub fn clear_conditions(&mut self, now: Duration) {
        self.baseline(
            &Snapshot {
                revision: 0,
                event_cursor: self.event_cursor(),
                states: Vec::new(),
            },
            now,
        );
    }

    /// Input failure hides only input-dependent layers; other layers still render.
    /// Call advance_input after recovery to make them visible again.
    pub fn input_unavailable(&mut self) {
        self.reset_input();
        self.input_available = false;
    }

    pub fn reset_input(&mut self) {
        // Non-input appearances must keep fading even in an input-capable layer.
        for layer in &mut self.layers {
            let affected = layer
                .appearance(&self.conditions)
                .is_some_and(|(_, simulation)| !matches!(simulation, Simulation::None))
                || layer
                    .transition
                    .history_ids()
                    .any(|id| layer.input_appearance(id));
            if affected {
                layer.transition.clear();
            }
        }
        for layer in &mut self.layers {
            for simulation in
                std::iter::once(&mut layer.simulation).chain(&mut layer.variant_simulations)
            {
                match simulation {
                    Simulation::Reactive(sim) => sim.clear(),
                    Simulation::Ripples(sim) => **sim = RippleSimulation::default(),
                    Simulation::None => {}
                }
            }
        }
        self.input_available = true;
    }

    pub fn advance_input(&mut self, dt: f32, keys: &[(u16, f32)]) {
        self.input_available = true;
        for layer in &mut self.layers {
            if !layer.definition.enabled {
                continue;
            }
            for simulation in std::iter::once(&mut layer.simulation).chain(
                layer
                    .variant_simulations
                    .iter_mut()
                    .zip(&layer.definition.variants)
                    .filter(|(_, variant)| variant.enabled)
                    .map(|(simulation, _)| simulation),
            ) {
                match simulation {
                    Simulation::Reactive(sim) => sim.advance(dt, keys.iter().copied()),
                    Simulation::Ripples(sim) => sim.advance(dt, keys.iter().copied()),
                    Simulation::None => {}
                }
            }
        }
    }

    /// Deterministic isolated demo input, identical for GUI/headless callers.
    /// This never publishes facts or reads a shared live registry.
    pub fn preview_tick(&mut self, tick: u32) {
        self.preview_tick_at(tick, 0.1);
    }

    /// Same demo at a caller-supplied simulation step (for FPS-faithful previews).
    pub fn preview_tick_at(&mut self, tick: u32, dt: f32) {
        if tick == 0 {
            self.reset_input();
        }
        const KEYS: [u16; 8] = [0x04, 0x09, 0x0d, 0x09, 0x04, 0x09, 0x0f, 0x09];
        let input = (tick % 4 < 2).then_some((KEYS[((tick / 4) % 8) as usize], 0.9));
        let keys: Vec<_> = input.into_iter().collect();
        self.advance_input(dt, &keys);
    }

    /// ctx supplies geometry and display tick; elapsed is UNSCALED setup time.
    /// Global brightness multiplies layer brightness once; palette/speed are
    /// canonical per-layer settings, independent of the legacy global clock.
    /// Uncovered keys and non-key cells are black. Higher stack index blends over
    /// lower layers. Final channels respect the global ceiling after blending.
    /// Only explicitly configured transitions retain bounded outgoing pixels.
    pub fn render(&self, ctx: &RenderContext<'_>, elapsed: Duration) -> Frame {
        let layers = self.composition(ctx, elapsed);
        compositor::compose_capped(
            Frame::black(),
            ctx.layout,
            &layers,
            Duration::ZERO,
            ctx.brightness,
        )
    }

    /// Explicit mutable frame boundary shared by live output and preview.
    /// Selection/event evaluation happens only in observe/baseline, never reads.
    pub fn prepare_render(&mut self, ctx: &RenderContext<'_>, elapsed: Duration) {
        self.prepare_preview(ctx, elapsed, false);
    }

    /// The desktop may hold pulses at peak for a motion-free preview.
    /// This flag never enters a setup or the device runtime.
    pub fn prepare_preview(
        &mut self,
        ctx: &RenderContext<'_>,
        elapsed: Duration,
        steady_pulses: bool,
    ) {
        let now = self.conditions.observed_at();
        for layer in &mut self.layers {
            if let Renderer::SignalPulse { pulse, .. } = layer.definition.renderer {
                layer.breath = layer
                    .appearance(&self.conditions)
                    .and_then(|_| layer.reading(&self.readings))
                    .and_then(|reading| pulse.period_ms(reading))
                    .map(|period| {
                        Breath::sample(layer.breath, elapsed, pulse, period, steady_pulses)
                    });
                continue;
            }
            if layer.definition.transition.duration_ms == 0 {
                layer.transition.clear();
                continue;
            }
            let Some((appearance, simulation)) = layer.appearance(&self.conditions) else {
                layer.transition.clear();
                continue;
            };
            if !self.input_available && !matches!(simulation, Simulation::None) {
                layer.transition.clear();
                continue;
            }
            let selected = appearance.variant_id.unwrap_or("").to_owned();
            let mask = layer.target_mask(ctx);
            let frame = render_appearance(
                appearance,
                simulation,
                ctx,
                elapsed,
                &mask,
                layer.reading(&self.readings),
                layer,
            );
            layer
                .transition
                .prepare(now, &selected, frame, layer.definition.transition);
        }
    }

    pub fn transition(&self, layer_id: &str) -> Option<&TransitionInspection> {
        let layer = self
            .layers
            .iter()
            .find(|layer| layer.definition.id == layer_id)?;
        let selected = self.selected_appearance(layer_id)?;
        (layer.transition.selected() == Some(selected.variant_id.unwrap_or("")))
            .then(|| layer.transition.inspection())
            .flatten()
    }

    pub fn selected_appearance(&self, layer_id: &str) -> Option<SelectedAppearance<'_>> {
        let layer = self
            .layers
            .iter()
            .find(|layer| layer.definition.id == layer_id)?;
        if !layer.has_sample(&self.readings) {
            return None;
        }
        let (appearance, simulation) = layer.appearance(&self.conditions)?;
        (self.input_available || matches!(simulation, Simulation::None)).then_some(appearance)
    }

    /// Read-only logical-layer diagnostics against the complete canonical stack.
    /// Inactive conditions retain target coverage; black pixels are still opaque.
    pub fn diagnostics(&self, ctx: &RenderContext<'_>) -> Vec<crate::automation::RuleDiagnostic> {
        let contributions = self.composition(ctx, Duration::ZERO);
        let base_conditions = self.conditions.diagnostics(ctx);
        self.layers
            .iter()
            .enumerate()
            .map(|(index, layer)| {
                let definition = &layer.definition;
                let appearance = self.selected_appearance(&definition.id);
                let variant_conditions = layer.variant_conditions.diagnostics(ctx);
                let selected_condition = appearance.and_then(|selected| {
                    if let Some(id) = selected.variant_id {
                        variant_conditions
                            .iter()
                            .find(|condition| condition.rule_id == id)
                    } else {
                        base_conditions
                            .iter()
                            .find(|condition| condition.rule_id == definition.id)
                    }
                });
                let matched = if let Some(selected) = appearance {
                    matches!(selected.activation, Activation::Always {})
                        || selected_condition.is_some_and(|condition| condition.matched)
                } else {
                    base_conditions
                        .iter()
                        .filter(|condition| condition.rule_id == definition.id)
                        .chain(variant_conditions.iter())
                        .any(|condition| condition.matched)
                };
                let targeted_keys = ctx
                    .layout
                    .targets()
                    .filter(|key| {
                        layer.coordinates.contains(&key.coord)
                            || (!key.coord.is_bar()
                                && (matches!(definition.target, Target::Whole {})
                                    || layer.zones.contains(&key.zone)))
                    })
                    .count();
                let visible_keys = ctx
                    .layout
                    .targets()
                    .filter(|key| {
                        compositor::contributing_layers(&contributions, key, Duration::ZERO)
                            .iter()
                            .any(|&i| contributions[i].priority == index as i32)
                    })
                    .count();
                crate::automation::RuleDiagnostic {
                    rule_id: definition.id.clone(),
                    scene: definition.name.clone(),
                    matched,
                    active: appearance.is_some(),
                    priority: index as i32,
                    expires: appearance.and_then(|selected| selected.expires),
                    targeted_keys,
                    visible_keys,
                }
            })
            .collect()
    }

    pub fn composition(
        &self,
        ctx: &RenderContext<'_>,
        elapsed: Duration,
    ) -> Vec<compositor::Layer> {
        self.layers
            .iter()
            .enumerate()
            .filter_map(|(index, layer)| {
                let (appearance, simulation) = layer.appearance(&self.conditions)?;
                if !layer.has_sample(&self.readings)
                    || (!self.input_available && !matches!(simulation, Simulation::None))
                {
                    return None;
                }
                let mask = layer.target_mask(ctx);
                Some(compositor::Layer {
                    opacity: layer.definition.opacity,
                    blend: layer.definition.blend,
                    frame: layer
                        .transition
                        .frame()
                        .filter(|_| {
                            layer.transition.selected() == Some(appearance.variant_id.unwrap_or(""))
                        })
                        .cloned()
                        .unwrap_or_else(|| {
                            render_appearance(
                                appearance,
                                simulation,
                                ctx,
                                elapsed,
                                &mask,
                                layer.reading(&self.readings),
                                layer,
                            )
                        }),
                    mask,
                    priority: index as i32,
                    expires: None,
                })
            })
            .collect()
    }
}

impl CompiledLayer {
    fn evaluation(&self) -> Option<Evaluation> {
        self.show_when
            .as_ref()
            .filter(|_| self.definition.enabled)
            .map(|g| g.evaluation)
    }

    fn has_sample(&self, readings: &Readings) -> bool {
        if let Renderer::ThresholdIndicator { threshold, .. } = &self.definition.renderer
            && threshold.color(self.band).is_none()
        {
            return false;
        }
        self.signal.is_none_or(|slot| readings.is_ready(slot))
    }

    fn reading<'a>(&self, readings: &'a Readings) -> Option<SignalReading<'a>> {
        self.signal.map(|slot| readings.reading(slot))
    }

    fn meter<'a>(&'a self, readings: &'a Readings) -> Option<MeterReading<'a>> {
        if !matches!(self.definition.renderer, Renderer::GradientMeter { .. }) {
            return None;
        }
        Some(self.reading(readings)?.meter(&self.coordinates))
    }

    fn input_appearance(&self, id: &str) -> bool {
        let renderer = self
            .definition
            .variants
            .iter()
            .find(|v| v.id == id)
            .map_or(&self.definition.renderer, |v| &v.renderer);
        matches!(
            renderer,
            Renderer::Reactive { .. } | Renderer::Ripples { .. }
        )
    }

    fn history_available(
        &self,
        id: &str,
        conditions: &AutomationRuntime,
        snapshot: &Snapshot,
        now: Duration,
    ) -> bool {
        let (rule_id, activation, runtime) =
            self.definition.variants.iter().find(|v| v.id == id).map_or(
                (&self.definition.id, &self.definition.activation, conditions),
                |v| (&v.id, &v.activation, &self.variant_conditions),
            );
        match activation {
            Activation::Always {} => true,
            Activation::WhileState {
                source, instance, ..
            } => snapshot.states.iter().any(|fact| {
                fact.identity.source == *source
                    && instance
                        .as_ref()
                        .is_none_or(|id| *id == fact.identity.instance)
                    && now < fact.expires_at
            }),
            _ => activation_active(rule_id, activation, runtime),
        }
    }

    fn target_mask(&self, ctx: &RenderContext<'_>) -> KeyMask {
        match self.definition.target {
            Target::Whole {} => KeyMask::Whole,
            Target::Selection { .. } => KeyMask::Coordinates(
                ctx.layout
                    .targets()
                    .filter(|key| {
                        self.coordinates.contains(&key.coord)
                            || (!key.coord.is_bar() && self.zones.contains(&key.zone))
                    })
                    .map(|key| key.coord)
                    .collect(),
            ),
        }
    }

    fn appearance<'a>(
        &'a self,
        conditions: &AutomationRuntime,
    ) -> Option<(SelectedAppearance<'a>, &'a Simulation)> {
        let layer = &self.definition;
        if !layer.enabled
            || self
                .show_when
                .as_ref()
                .is_some_and(|g| g.evaluation.result != Verdict::Pass)
        {
            return None;
        }
        let selected = layer
            .variants
            .iter()
            .enumerate()
            .filter(|(_, variant)| {
                variant.enabled
                    && activation_active(&variant.id, &variant.activation, &self.variant_conditions)
            })
            .max_by_key(|(index, variant)| (is_transient(&variant.activation), *index));
        let (variant_id, activation, renderer, brightness, simulation, timing, observed_at) =
            if let Some((index, variant)) = selected {
                (
                    Some(variant.id.as_str()),
                    &variant.activation,
                    &variant.renderer,
                    variant.brightness.unwrap_or(layer.brightness),
                    &self.variant_simulations[index],
                    self.variant_conditions.activation_timing(&variant.id),
                    self.variant_conditions.observed_at(),
                )
            } else {
                if !activation_active(&layer.id, &layer.activation, conditions) {
                    return None;
                }
                (
                    None,
                    &layer.activation,
                    &layer.renderer,
                    layer.brightness,
                    &self.simulation,
                    conditions.activation_timing(&layer.id),
                    conditions.observed_at(),
                )
            };
        Some((
            SelectedAppearance {
                layer_id: &layer.id,
                variant_id,
                activation,
                renderer,
                brightness,
                started: timing.map(|(started, _)| started),
                expires: timing.and_then(|(_, expires)| expires),
                elapsed: timing.map(|(started, _)| observed_at.saturating_sub(started)),
            },
            simulation,
        ))
    }
}

fn masked_color(ctx: &RenderContext<'_>, mask: &KeyMask, color: Color) -> Frame {
    let mut frame = Frame::transparent();
    let color = color.scale(ctx.brightness);
    for key in ctx.layout.targets().filter(|k| mask.contains(k)) {
        frame.set_coord(key.coord, color);
        frame.set_alpha_coord(key.coord, 255);
    }
    frame
}

fn render_appearance(
    appearance: SelectedAppearance<'_>,
    simulation: &Simulation,
    ctx: &RenderContext<'_>,
    elapsed: Duration,
    mask: &KeyMask,
    reading: Option<SignalReading<'_>>,
    layer: &CompiledLayer,
) -> Frame {
    let renderer = appearance.renderer;
    let brightness = appearance.brightness;
    let elapsed = appearance.elapsed.unwrap_or(elapsed);
    let default_palette = renderer
        .catalog_id()
        .and_then(|id| catalog::all().iter().find(|entry| entry.id == id))
        .map_or(PaletteName::default(), |entry| entry.defaults.palette);
    let (palette, speed) = match renderer {
        Renderer::Effect { palette, speed, .. } => (palette.unwrap_or(default_palette), *speed),
        Renderer::Reactive { palette, .. } | Renderer::Ripples { palette, .. } => {
            (palette.unwrap_or(default_palette), 100)
        }
        _ => (default_palette, 100),
    };
    let ctx = RenderContext {
        animation_seconds: elapsed.as_secs_f64() * f64::from(speed) / 100.0,
        brightness: ((u16::from(brightness) * u16::from(ctx.brightness)) / 255) as u8,
        palette,
        ..ctx.clone()
    };
    match renderer {
        Renderer::GradientMeter { colors, .. } => reading
            .expect("compiled meter")
            .meter(&layer.coordinates)
            .frame(colors, ctx.brightness),
        Renderer::SignalPulse { pulse, .. } => {
            let level = layer.breath.map_or(pulse.low_brightness, |s| s.brightness);
            let [r, g, b] = pulse.color;
            masked_color(&ctx, mask, Color::new(r, g, b).scale(level))
        }
        Renderer::ThresholdIndicator { threshold, .. } => threshold
            .color(layer.band)
            .map_or_else(Frame::transparent, |[r, g, b]| {
                masked_color(&ctx, mask, Color::new(r, g, b))
            }),
        Renderer::ColorScale { stops, .. } => stops.render(
            reading.expect("compiled color scale").sample,
            ctx.layout,
            mask,
            ctx.brightness,
        ),
        Renderer::Effect { effect, .. } => effect.render(&ctx),
        Renderer::Reactive { .. } => match simulation {
            Simulation::Reactive(sim) => sim.render(&ctx),
            _ => unreachable!(),
        },
        Renderer::Ripples {
            base_color,
            ripple_color,
            ..
        } => {
            let Simulation::Ripples(sim) = simulation else {
                unreachable!()
            };
            let geometry: Vec<_> = ctx
                .layout
                .keys()
                .iter()
                .map(|key| KeyGeometry {
                    row: key.coord.row,
                    column: key.coord.column,
                    x: key.x,
                    y: key.y,
                })
                .collect();
            let palette = ctx.palette.palette();
            let colors = sim.render(
                &geometry,
                |position| {
                    let color = palette.gradient(position);
                    [color.red, color.green, color.blue]
                },
                ctx.brightness,
                *base_color,
                *ripple_color,
            );
            let mut frame = Frame::black();
            for (key, [r, g, b]) in ctx.layout.keys().iter().zip(colors) {
                frame.set_coord(key.coord, Color::new(r, g, b));
            }
            frame
        }
        Renderer::Focus {
            focus_minutes,
            break_minutes,
            cycles,
            start_paused,
            meeting_safe,
            dim,
        } => {
            let config = FocusConfig {
                focus_minutes: *focus_minutes,
                break_minutes: *break_minutes,
                cycles: *cycles,
                start_paused: *start_paused,
                meeting_safe: *meeting_safe,
                dim: *dim,
            };
            focus::render_focus(&ctx, focus::state_after(&config, elapsed), *dim)
        }
        Renderer::Solid { color }
        | Renderer::Pulse { color, .. }
        | Renderer::Sweep { color, .. } => {
            let mut color = Color::new(color[0], color[1], color[2]).scale(ctx.brightness);
            if let Renderer::Pulse { period_ms, .. } = renderer {
                let phase = elapsed.as_secs_f64() * 1000.0 / *period_ms as f64;
                color = color.scale(
                    (64.0 + 191.0 * (0.5 - 0.5 * (phase * std::f64::consts::TAU).cos())) as u8,
                );
            }
            let mut keys: Vec<_> = ctx
                .layout
                .targets()
                .filter(|key| mask.contains(key))
                .collect();
            keys.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
            let count = keys.len();
            let transparent = matches!(
                renderer,
                Renderer::Sweep {
                    background: crate::setup::SweepBackground::Transparent {},
                    ..
                }
            );
            let mut frame = if transparent {
                Frame::transparent()
            } else {
                Frame::black()
            };
            for (index, key) in keys.into_iter().enumerate() {
                if !transparent && key.coord.is_bar() {
                    frame.set_alpha_coord(key.coord, 255);
                }
                let amount = if let Renderer::Sweep { period_ms, .. } = renderer {
                    let head = (elapsed.as_secs_f64() * (count as f64 * 1000.0 / *period_ms as f64))
                        as usize
                        % count.max(1);
                    let distance = (head + count - index) % count.max(1);
                    if distance < 4 {
                        255u8.saturating_sub((distance * 60) as u8)
                    } else {
                        0
                    }
                } else {
                    255
                };
                if transparent {
                    frame.set_coord(key.coord, color);
                    frame.set_alpha_coord(key.coord, amount);
                } else if let Renderer::Sweep {
                    background: crate::setup::SweepBackground::Solid { color: background },
                    ..
                } = renderer
                {
                    let background = Color::new(background[0], background[1], background[2])
                        .scale(ctx.brightness);
                    let channel = |a: u8, b: u8| {
                        ((u16::from(a) * u16::from(amount)
                            + u16::from(b) * u16::from(255 - amount))
                            / 255) as u8
                    };
                    frame.set_coord(
                        key.coord,
                        Color::new(
                            channel(color.red, background.red),
                            channel(color.green, background.green),
                            channel(color.blue, background.blue),
                        ),
                    );
                } else {
                    frame.set_coord(key.coord, color.scale(amount));
                }
            }
            frame
        }
    }
}

fn needs_input(renderer: &Renderer) -> bool {
    matches!(
        renderer,
        Renderer::Reactive { .. } | Renderer::Ripples { .. }
    )
}

impl Simulation {
    fn for_renderer(renderer: &Renderer) -> Self {
        match renderer {
            Renderer::Reactive { effect, .. } => {
                Self::Reactive(Box::new(ReactiveSimulation::new(*effect)))
            }
            Renderer::Ripples { .. } => Self::Ripples(Box::default()),
            _ => Self::None,
        }
    }
}

fn is_transient(activation: &Activation) -> bool {
    matches!(
        activation,
        Activation::OnEvent { .. } | Activation::OnTransition { .. }
    )
}

fn activation_active(id: &str, activation: &Activation, conditions: &AutomationRuntime) -> bool {
    matches!(activation, Activation::Always {}) || conditions.is_active(id)
}

fn activation_rule(id: &str, activation: &Activation) -> Option<Rule> {
    let (source, instance, mode, state, event, from_state, duration_ms) = match activation {
        Activation::Always {} => return None,
        Activation::WhileState {
            source,
            instance,
            state,
        } => (
            source,
            instance,
            RuleMode::WhileState,
            state.clone(),
            None,
            None,
            None,
        ),
        Activation::OnEvent {
            source,
            instance,
            event,
            duration_ms,
        } => (
            source,
            instance,
            RuleMode::OnEvent,
            None,
            Some(event.clone()),
            None,
            Some(*duration_ms),
        ),
        Activation::OnTransition {
            source,
            instance,
            from_state,
            state,
            duration_ms,
        } => (
            source,
            instance,
            RuleMode::OnTransition,
            Some(state.clone()),
            None,
            from_state.clone(),
            Some(*duration_ms),
        ),
    };
    Some(Rule {
        id: id.into(),
        source: source.clone(),
        instance: instance.clone(),
        mode,
        state,
        event,
        from_state,
        duration_ms,
        scene: "condition".into(),
        priority: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::EffectKind;
    use crate::external::{Message, Payload, Registry};
    use crate::layout::KeyboardLayout;
    use crate::meter::{Health, MetricObservation, MetricSample};
    use crate::reactive::ReactiveKind;
    use crate::setup::{BehaviorVariant, Metric, SCHEMA_VERSION, TargetZone};
    use std::collections::BTreeMap;

    fn layer(id: &str, renderer: Renderer, target: Target) -> Layer {
        Layer {
            transition: Default::default(),
            opacity: 255,
            blend: Default::default(),
            id: id.into(),
            name: id.into(),
            enabled: true,
            brightness: 255,
            activation: Activation::Always {},
            show_when: None,
            variants: Vec::new(),
            renderer,
            target,
        }
    }
    fn document(layers: Vec<Layer>) -> SetupDocument {
        SetupDocument {
            layer_groups: vec![],
            signals: vec![],
            field_signals: vec![],
            schema_version: SCHEMA_VERSION,
            revision: 0,
            id: "test".into(),
            name: "Test".into(),
            layers,
            groups: BTreeMap::new(),
        }
    }
    fn effect(effect: EffectKind) -> Renderer {
        Renderer::Effect {
            effect,
            palette: None,
            speed: 100,
        }
    }
    fn selection(keys: &[&str]) -> Target {
        Target::Selection {
            keys: keys.iter().map(|key| key.to_string()).collect(),
            zones: vec![],
            groups: vec![],
        }
    }
    fn context<'a>(info: &'a DeviceInfo, layout: &'a KeyboardLayout) -> RenderContext<'a> {
        RenderContext {
            info,
            layout,
            brightness: 255,
            palette: PaletteName::Heat,
            tick: 11,
            animation_seconds: 999.0,
        }
    }
    fn render(doc: &SetupDocument, seconds: f64) -> Frame {
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        CompiledSetup::compile(doc)
            .unwrap()
            .render(&context(&info, &layout), Duration::from_secs_f64(seconds))
    }

    fn two_metrics() -> SetupDocument {
        let mut doc: SetupDocument =
            serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
        let mut gauge = doc.signals[0].clone();
        gauge.id = "gauge".into();
        gauge.name = "Gauge".into();
        gauge.metric = Metric::MemoryUsage;
        doc.signals.push(gauge);
        doc.schema_version = doc.minimum_schema_version();
        doc.layers.push(layer(
            "numbers",
            Renderer::GradientMeter {
                signal_id: "gauge".into(),
                colors: [[10, 20, 30]; 3],
            },
            selection(&["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"]),
        ));
        doc
    }

    #[test]
    fn metrics_render_and_report_independently_from_one_snapshot() {
        let mut doc = two_metrics();
        let mut duplicate = doc.layers[1].clone();
        duplicate.id = "arrows".into();
        duplicate.target = selection(&["ArrowUp", "ArrowDown"]);
        doc.layers.push(duplicate);
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let ctx = context(&info, &layout);
        let mut reads = Vec::new();
        let snapshot = MetricSnapshot::capture(runtime.requirements().metrics, |metric| {
            reads.push(metric);
            let value = match metric {
                Metric::CpuUsage => 2500,
                Metric::MemoryUsage => 6000,
                other => panic!("unexpected demand for {other:?}"),
            };
            MetricObservation {
                sample: MetricSample::ready(value).unwrap(),
                sequence: 1,
                age: Some(Duration::ZERO),
            }
        });
        runtime.set_metric_snapshot(snapshot);
        runtime.prepare_render(&ctx, Duration::ZERO);
        let frame = runtime.render(&ctx, Duration::ZERO);
        assert_eq!(frame.get(0, 3), Color::new(118, 203, 144));
        assert_eq!(frame.get(0, 4), Color::new(0, 0, 0));
        assert_eq!(frame.get(1, 6), Color::new(10, 20, 30));
        assert_eq!(frame.get(1, 7), Color::new(0, 0, 0));
        let inspected = runtime.inspect_key(&ctx, canonical_coord("6").unwrap());
        assert!(inspected[1].covers);
        assert_eq!(inspected[1].meter.unwrap().value_bp, Some(6000));
        let diagnostics = runtime.diagnostics(&ctx);
        assert_eq!(diagnostics[0].visible_keys, 3);
        assert_eq!(diagnostics[1].visible_keys, 6);
        assert_eq!(diagnostics[2].visible_keys, 1);
        assert_eq!(reads, [Metric::CpuUsage, Metric::MemoryUsage]);

        // Replacing the frame drops the missing CPU slot without hiding the gauge.
        runtime.set_metric_snapshot(MetricSnapshot::single(
            Metric::MemoryUsage,
            MetricSample::ready(10000).unwrap(),
        ));
        assert!(runtime.selected_appearance("meter").is_none());
        assert_eq!(
            runtime.meter_reading("meter").unwrap().health,
            Health::Unavailable
        );
        assert_eq!(runtime.meter_reading("numbers").unwrap().lit_count, 10);
        assert_eq!(
            runtime.render(&ctx, Duration::ZERO).get(0, 1),
            Color::new(0, 0, 0)
        );
    }

    #[test]
    fn metric_reconfiguration_preserves_only_fresh_continuing_demand() {
        let mut doc = two_metrics();
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        let registry = Registry::default();
        let apply = |runtime: &mut CompiledSetup, doc: &SetupDocument| {
            runtime.reconfigure(
                CompiledSetup::compile(doc).unwrap(),
                &registry.snapshot(),
                &registry.events_since(runtime.event_cursor()),
                Duration::from_secs(1),
            );
        };
        runtime.set_metric_snapshot(MetricSnapshot::capture(
            runtime.requirements().metrics,
            |metric| MetricObservation {
                sample: MetricSample::ready(if metric == Metric::CpuUsage {
                    5000
                } else {
                    7500
                })
                .unwrap(),
                age: Some(Duration::from_secs(2)),
                sequence: 9,
            },
        ));
        // Preview ticks continue even in the absence of new sample requests.
        runtime.observe(
            &registry.snapshot(),
            &registry.events_since(0),
            Duration::from_millis(999),
        );
        assert_eq!(runtime.meter_reading("meter").unwrap().value_bp, Some(5000));
        doc.layers.reverse();
        apply(&mut runtime, &doc);
        assert_eq!(
            runtime.meter_reading("meter").unwrap().health,
            Health::Stale
        );
        assert!(runtime.selected_appearance("meter").is_none());
        assert_eq!(
            runtime.meter_reading("numbers").unwrap().value_bp,
            Some(7500)
        );

        // Keep the same signal and layer IDs while changing their metric.
        doc.signals[0].metric = Metric::MemoryUsage;
        doc.layers[0].enabled = false;
        apply(&mut runtime, &doc);
        assert!(!runtime.requirements().metrics.contains(Metric::CpuUsage));
        assert_eq!(runtime.meter_reading("meter").unwrap().value_bp, Some(7500));
        doc.signals[0].metric = Metric::CpuUsage;
        apply(&mut runtime, &doc);
        assert!(!runtime.requirements().metrics.contains(Metric::MemoryUsage));
        assert_eq!(runtime.meter_reading("meter").unwrap().value_bp, None);
        doc.layers[0].enabled = true;
        apply(&mut runtime, &doc);
        assert_eq!(runtime.meter_reading("numbers").unwrap().value_bp, None);
    }

    fn publish(registry: &mut Registry, sequence: u64, payload: Payload, now: u64) {
        registry
            .apply(
                Message {
                    schema_version: 1,
                    source: "pi".into(),
                    instance: "a".into(),
                    sequence,
                    payload,
                },
                Duration::from_millis(now),
            )
            .unwrap();
    }
    fn observe(runtime: &mut CompiledSetup, registry: &mut Registry, now: u64) {
        let now = Duration::from_millis(now);
        registry.expire(now).unwrap();
        runtime.observe(
            &registry.snapshot(),
            &registry.events_since(runtime.event_cursor()),
            now,
        );
    }

    fn fact(registry: &mut Registry, instance: &str, sequence: u64, payload: Payload, now: u64) {
        registry
            .apply(
                Message {
                    schema_version: 1,
                    source: "custom-source".into(),
                    instance: instance.into(),
                    sequence,
                    payload,
                },
                Duration::from_millis(now),
            )
            .unwrap();
    }
    fn state(value: &str, ttl_ms: u64) -> Payload {
        Payload::State {
            state: value.into(),
            ttl_ms,
        }
    }
    fn event(ttl_ms: u64) -> Payload {
        Payload::Event {
            event: "finished".into(),
            ttl_ms,
        }
    }
    fn while_state(value: Option<&str>) -> Activation {
        Activation::WhileState {
            source: "custom-source".into(),
            instance: None,
            state: value.map(str::to_owned),
        }
    }
    fn variant(id: &str, activation: Activation, color: [u8; 3]) -> BehaviorVariant {
        BehaviorVariant {
            id: id.into(),
            name: id.into(),
            enabled: true,
            activation,
            renderer: Renderer::Solid { color },
            brightness: None,
        }
    }
    fn behavior() -> Layer {
        let mut layer = layer(
            "sessions",
            Renderer::Solid { color: [10; 3] },
            selection(&["F1"]),
        );
        layer.activation = while_state(None);
        layer.variants = vec![
            variant(
                "finished",
                Activation::OnEvent {
                    source: "custom-source".into(),
                    instance: None,
                    event: "finished".into(),
                    duration_ms: 50,
                },
                [0, 255, 0],
            ),
            variant("idle", while_state(Some("idle")), [0, 0, 255]),
            variant("working", while_state(Some("working")), [255, 0, 0]),
        ];
        layer
    }
    fn selected(runtime: &CompiledSetup) -> Option<&str> {
        runtime
            .selected_appearance("sessions")
            .and_then(|appearance| appearance.variant_id)
    }

    #[test]
    fn controlled_fades_retarget_without_replay_and_release_at_event_deadline() {
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let ctx = context(&info, &layout);
        let coord = canonical_coord("F1").unwrap();
        let mut definition = behavior();
        definition.transition.duration_ms = 100;
        definition.variants[0].activation = Activation::OnEvent {
            source: "custom-source".into(),
            instance: None,
            event: "finished".into(),
            duration_ms: 400,
        };
        let mut runtime = CompiledSetup::compile(&document(vec![definition])).unwrap();
        let mut registry = Registry::default();
        fact(&mut registry, "a", 1, state("idle", 2000), 0);
        runtime.baseline(&registry.snapshot(), Duration::ZERO);
        runtime.prepare_render(&ctx, Duration::ZERO);
        let pixel = |runtime: &CompiledSetup| runtime.render(&ctx, Duration::ZERO).get_coord(coord);
        assert_eq!(pixel(&runtime), Color::new(0, 0, 255)); // startup baselines, no fade
        fact(&mut registry, "a", 2, state("working", 2000), 100);
        observe(&mut runtime, &mut registry, 100);
        runtime.prepare_render(&ctx, Duration::from_millis(100));
        assert_eq!(pixel(&runtime), Color::new(0, 0, 255));
        observe(&mut runtime, &mut registry, 150);
        runtime.prepare_render(&ctx, Duration::from_millis(150));
        assert_eq!(pixel(&runtime), Color::new(128, 0, 128));
        fact(&mut registry, "a", 3, event(1000), 150);
        observe(&mut runtime, &mut registry, 150);
        runtime.prepare_render(&ctx, Duration::from_millis(150));
        assert_eq!(pixel(&runtime), Color::new(128, 0, 128)); // interrupted from visible frame
        let expiry = runtime.selected_appearance("sessions").unwrap().expires;
        assert_eq!(expiry, Some(Duration::from_millis(550)));
        observe(&mut runtime, &mut registry, 200);
        runtime.prepare_render(&ctx, Duration::from_millis(200));
        let before = runtime.render(&ctx, Duration::from_millis(200));
        assert_eq!(before.get_coord(coord), Color::new(64, 128, 64));
        for _ in 0..4 {
            runtime.input_unavailable(); // GUI's repeated call cannot cancel non-input fades
            runtime.prepare_render(&ctx, Duration::from_millis(200));
            assert_eq!(runtime.render(&ctx, Duration::ZERO), before);
            assert_eq!(runtime.transition("sessions").unwrap().progress, 0.5);
        }
        fact(&mut registry, "a", 4, state("working", 2000), 250);
        observe(&mut runtime, &mut registry, 250);
        assert_eq!(
            runtime.selected_appearance("sessions").unwrap().expires,
            expiry
        );
        runtime.prepare_render(&ctx, Duration::from_millis(250));
        assert_eq!(pixel(&runtime), Color::new(0, 255, 0));
        observe(&mut runtime, &mut registry, 550);
        runtime.prepare_render(&ctx, Duration::from_millis(550));
        assert_eq!(pixel(&runtime), Color::new(255, 0, 0)); // expiry never visually extended
        assert!(runtime.transition("sessions").is_none());
        runtime.baseline(&registry.snapshot(), Duration::from_millis(600));
        runtime.prepare_render(&ctx, Duration::from_millis(600));
        assert_eq!(pixel(&runtime), Color::new(255, 0, 0));
        assert!(runtime.transition("sessions").is_none()); // resume has no old completion/fade
    }

    #[test]
    fn source_expiry_removal_and_input_loss_hard_hide_but_noninput_variants_still_fade() {
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let ctx = context(&info, &layout);
        let coord = canonical_coord("F1").unwrap();
        for remove in [false, true] {
            let mut definition = behavior();
            definition.transition.duration_ms = 1000;
            let mut runtime = CompiledSetup::compile(&document(vec![definition])).unwrap();
            let mut registry = Registry::default();
            fact(&mut registry, "a", 1, state("idle", 200), 0);
            runtime.baseline(&registry.snapshot(), Duration::ZERO);
            runtime.prepare_render(&ctx, Duration::ZERO);
            fact(&mut registry, "a", 2, state("working", 100), 100);
            observe(&mut runtime, &mut registry, 100);
            runtime.prepare_render(&ctx, Duration::from_millis(100));
            if remove {
                fact(&mut registry, "a", 3, Payload::Remove {}, 150);
            }
            let now = if remove { 150 } else { 200 };
            observe(&mut runtime, &mut registry, now);
            assert_eq!(runtime.render(&ctx, Duration::ZERO), Frame::black());
            runtime.prepare_render(&ctx, Duration::from_millis(now));
            assert!(runtime.transition("sessions").is_none());
        }
        let mut definition = behavior();
        definition.transition.duration_ms = 100;
        definition.renderer = Renderer::Reactive {
            effect: ReactiveKind::Afterimage,
            palette: None,
        };
        let mut runtime = CompiledSetup::compile(&document(vec![definition])).unwrap();
        let mut registry = Registry::default();
        fact(&mut registry, "a", 1, state("idle", 2000), 0);
        runtime.baseline(&registry.snapshot(), Duration::ZERO);
        runtime.input_unavailable();
        runtime.prepare_render(&ctx, Duration::ZERO);
        fact(&mut registry, "a", 2, state("working", 2000), 100);
        observe(&mut runtime, &mut registry, 100);
        runtime.input_unavailable();
        runtime.prepare_render(&ctx, Duration::from_millis(100));
        observe(&mut runtime, &mut registry, 150);
        runtime.input_unavailable();
        runtime.prepare_render(&ctx, Duration::from_millis(150));
        assert_eq!(
            runtime.render(&ctx, Duration::ZERO).get_coord(coord),
            Color::new(128, 0, 128)
        );
        // Enter the input-dependent base, then fail input. No fading input survives.
        fact(&mut registry, "a", 3, state("other", 2000), 200);
        observe(&mut runtime, &mut registry, 200);
        runtime.advance_input(0.1, &[(0x04, 1.0)]);
        runtime.prepare_render(&ctx, Duration::from_millis(200));
        runtime.input_unavailable();
        assert_eq!(runtime.render(&ctx, Duration::ZERO), Frame::black());
        assert!(runtime.transition("sessions").is_none());
        runtime.advance_input(0.1, &[(0x04, 1.0)]);
        runtime.prepare_render(&ctx, Duration::from_millis(200));
        fact(&mut registry, "a", 4, state("idle", 2000), 250);
        observe(&mut runtime, &mut registry, 250);
        runtime.input_unavailable(); // selection changed before failure was delivered
        runtime.prepare_render(&ctx, Duration::from_millis(250));
        assert_eq!(
            runtime.render(&ctx, Duration::ZERO).get_coord(coord),
            Color::new(0, 0, 255)
        );
        assert!(runtime.transition("sessions").is_none());
    }

    #[test]
    fn rapid_retarget_does_not_hold_an_expired_ancestor_inside_a_mixed_frame() {
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let ctx = context(&info, &layout);
        let mut definition = layer(
            "sessions",
            Renderer::Solid { color: [10; 3] },
            Target::Whole {},
        );
        definition.transition.duration_ms = 1000;
        definition.variants = [("a", [255, 0, 0]), ("b", [0, 0, 255]), ("c", [0, 255, 0])]
            .into_iter()
            .map(|(id, color)| {
                variant(
                    id,
                    Activation::WhileState {
                        source: "custom-source".into(),
                        instance: Some(id.into()),
                        state: None,
                    },
                    color,
                )
            })
            .collect();
        let mut runtime = CompiledSetup::compile(&document(vec![definition])).unwrap();
        let mut registry = Registry::default();
        fact(&mut registry, "a", 1, state("active", 200), 0);
        runtime.baseline(&registry.snapshot(), Duration::ZERO);
        runtime.prepare_render(&ctx, Duration::ZERO);
        fact(&mut registry, "b", 1, state("active", 1000), 100);
        observe(&mut runtime, &mut registry, 100);
        runtime.prepare_render(&ctx, Duration::from_millis(100));
        observe(&mut runtime, &mut registry, 150);
        runtime.prepare_render(&ctx, Duration::from_millis(150));
        fact(&mut registry, "c", 1, state("active", 1000), 150);
        observe(&mut runtime, &mut registry, 150);
        runtime.prepare_render(&ctx, Duration::from_millis(150));
        assert_eq!(runtime.transition("sessions").unwrap().from, "b");
        assert!(
            runtime
                .render(&ctx, Duration::ZERO)
                .get_coord(layout.keys()[0].coord)
                .red
                > 0
        );
        observe(&mut runtime, &mut registry, 200);
        runtime.prepare_render(&ctx, Duration::from_millis(200));
        assert_eq!(
            runtime
                .render(&ctx, Duration::ZERO)
                .get_coord(layout.keys()[0].coord),
            Color::new(0, 255, 0)
        );
        assert!(runtime.transition("sessions").is_none());
    }

    #[test]
    fn fade_brightness_opacity_cap_and_readonly_explanations_share_one_composition() {
        use crate::explanations::{ExplanationContext, ExplanationMode, analyze_coverage};
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let mut ctx = context(&info, &layout);
        ctx.brightness = 128;
        let coord = canonical_coord("F1").unwrap();
        let background = layer(
            "background",
            Renderer::Solid { color: [100; 3] },
            Target::Whole {},
        );
        let mut definition = behavior();
        definition.brightness = 128;
        definition.opacity = 128;
        definition.transition.duration_ms = 100;
        let mut runtime = CompiledSetup::compile(&document(vec![background, definition])).unwrap();
        let mut registry = Registry::default();
        fact(&mut registry, "a", 1, state("idle", 2000), 0);
        runtime.baseline(&registry.snapshot(), Duration::ZERO);
        runtime.prepare_render(&ctx, Duration::ZERO);
        fact(&mut registry, "a", 2, state("working", 2000), 100);
        observe(&mut runtime, &mut registry, 100);
        runtime.prepare_render(&ctx, Duration::from_millis(100));
        observe(&mut runtime, &mut registry, 150);
        runtime.prepare_render(&ctx, Duration::from_millis(150));
        let frame = runtime.render(&ctx, Duration::from_millis(150));
        assert_eq!(frame.get_coord(coord), Color::new(41, 25, 41));
        assert!(frame.as_bytes().iter().all(|value| *value <= 128));
        let snapshot = registry.snapshot();
        for elapsed in [Duration::MAX, Duration::ZERO, Duration::from_millis(150)] {
            let context = ExplanationContext {
                render: &ctx,
                elapsed,
                snapshot: &snapshot,
                now: Duration::from_millis(150),
                mode: ExplanationMode::Scenario,
            };
            let report = analyze_coverage(&runtime, &context);
            assert_eq!(report.frame, frame);
            let explanation = report.explain_key(&runtime, &context, coord).unwrap();
            assert_eq!(explanation.color, frame.get_coord(coord));
            assert_eq!(
                explanation.layers[1].selected_variant.as_deref(),
                Some("working")
            );
            assert_eq!(
                explanation.layers[1].transition.as_ref().unwrap().from,
                "idle"
            );
            assert_eq!(
                explanation.layers[1].transition.as_ref().unwrap().progress,
                0.5
            );
        }
        assert_eq!(runtime.render(&ctx, Duration::from_millis(150)), frame);
        // A stale observation is ignored, including its transition history.
        runtime.observe(
            &Snapshot {
                revision: 0,
                event_cursor: 0,
                states: vec![],
            },
            &EventBatch {
                cursor: 0,
                gap: false,
                events: vec![],
            },
            Duration::ZERO,
        );
        assert_eq!(runtime.render(&ctx, Duration::from_millis(150)), frame);
    }

    #[test]
    fn logical_behavior_aggregates_sessions_with_one_targeted_appearance_and_fixed_deadlines() {
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let ctx = context(&info, &layout);
        let mut runtime = CompiledSetup::compile(&document(vec![behavior()])).unwrap();
        let mut registry = Registry::default();
        runtime.baseline(&registry.snapshot(), Duration::ZERO);
        fact(&mut registry, "a", 1, state("idle", 200), 1);
        observe(&mut runtime, &mut registry, 1);
        assert_eq!(selected(&runtime), Some("idle"));
        fact(&mut registry, "a", 2, state("working", 200), 10);
        fact(&mut registry, "b", 1, state("idle", 200), 15);
        observe(&mut runtime, &mut registry, 15);
        assert_eq!(selected(&runtime), Some("working"));
        fact(&mut registry, "a", 3, event(200), 20);
        let repeated_batch = registry.events_since(runtime.event_cursor());
        observe(&mut runtime, &mut registry, 20);
        assert_eq!(selected(&runtime), Some("finished")); // transient beats later working
        let appearance = runtime.selected_appearance("sessions").unwrap();
        assert_eq!(appearance.started, Some(Duration::from_millis(20)));
        assert_eq!(appearance.expires, Some(Duration::from_millis(70)));
        let composed = runtime.composition(&ctx, Duration::from_millis(20));
        assert_eq!(composed.len(), 1);
        assert_eq!(composed[0].priority, 0);
        let frame = runtime.render(&ctx, Duration::from_millis(20));
        assert_eq!(
            frame.get_coord(canonical_coord("F1").unwrap()),
            Color::new(0, 255, 0)
        );
        assert_eq!(
            frame.get_coord(canonical_coord("F2").unwrap()),
            Color::BLACK
        );
        fact(&mut registry, "a", 4, state("working", 500), 30);
        runtime.observe(
            &registry.snapshot(),
            &repeated_batch,
            Duration::from_millis(30),
        );
        assert_eq!(
            runtime.selected_appearance("sessions").unwrap().expires,
            Some(Duration::from_millis(70))
        );
        observe(&mut runtime, &mut registry, 69);
        assert_eq!(selected(&runtime), Some("finished"));
        observe(&mut runtime, &mut registry, 70);
        assert_eq!(selected(&runtime), Some("working"));
        fact(&mut registry, "a", 5, Payload::Remove, 80);
        observe(&mut runtime, &mut registry, 80);
        assert_eq!(selected(&runtime), Some("idle"));
        observe(&mut runtime, &mut registry, 215);
        assert!(runtime.selected_appearance("sessions").is_none());
        assert!(runtime.composition(&ctx, Duration::ZERO).is_empty());
    }

    #[test]
    fn state_backed_event_windows_follow_current_presence_without_restarting_and_hide_on_removal() {
        let mut definition = behavior();
        if let Activation::OnEvent { duration_ms, .. } = &mut definition.variants[0].activation {
            *duration_ms = 500;
        }
        let mut runtime = CompiledSetup::compile(&document(vec![definition])).unwrap();
        let mut registry = Registry::default();
        runtime.baseline(&registry.snapshot(), Duration::ZERO);
        fact(&mut registry, "a", 1, state("working", 50), 0);
        fact(&mut registry, "b", 1, state("idle", 500), 0);
        fact(&mut registry, "a", 2, event(500), 10);
        observe(&mut runtime, &mut registry, 10);
        assert_eq!(
            runtime.selected_appearance("sessions").unwrap().expires,
            Some(Duration::from_millis(510))
        );
        fact(&mut registry, "a", 3, state("working", 500), 20);
        observe(&mut runtime, &mut registry, 20);
        observe(&mut runtime, &mut registry, 50);
        assert_eq!(selected(&runtime), Some("finished")); // renewal keeps presence, not a new event
        assert_eq!(
            runtime.selected_appearance("sessions").unwrap().expires,
            Some(Duration::from_millis(510))
        );
        fact(&mut registry, "a", 4, event(500), 60);
        observe(&mut runtime, &mut registry, 60);
        assert_eq!(selected(&runtime), Some("finished"));
        fact(&mut registry, "a", 5, Payload::Remove, 70);
        observe(&mut runtime, &mut registry, 70);
        assert_eq!(selected(&runtime), Some("idle")); // another session cannot keep a's transient alive
        fact(&mut registry, "b", 2, event(500), 80);
        observe(&mut runtime, &mut registry, 80);
        observe(&mut runtime, &mut registry, 500);
        assert!(runtime.selected_appearance("sessions").is_none());
    }

    #[test]
    fn behavior_transitions_heartbeats_repeated_snapshots_and_resume_never_replay() {
        let mut definition = behavior();
        definition.variants.push(variant(
            "transition",
            Activation::OnTransition {
                source: "custom-source".into(),
                instance: None,
                from_state: Some("working".into()),
                state: "idle".into(),
                duration_ms: 50,
            },
            [255, 255, 0],
        ));
        let mut runtime = CompiledSetup::compile(&document(vec![definition])).unwrap();
        let mut registry = Registry::default();
        fact(&mut registry, "a", 1, state("working", 500), 0);
        runtime.baseline(&registry.snapshot(), Duration::ZERO);
        fact(&mut registry, "a", 2, state("idle", 500), 10);
        fact(&mut registry, "a", 3, event(500), 10);
        observe(&mut runtime, &mut registry, 10);
        assert_eq!(selected(&runtime), Some("transition")); // later transient wins tie
        fact(&mut registry, "a", 4, state("idle", 500), 20);
        observe(&mut runtime, &mut registry, 20);
        assert_eq!(
            runtime.selected_appearance("sessions").unwrap().expires,
            Some(Duration::from_millis(60))
        );
        observe(&mut runtime, &mut registry, 30);
        runtime.baseline(&registry.snapshot(), Duration::from_millis(40));
        assert_eq!(selected(&runtime), Some("idle"));
        runtime.observe(
            &registry.snapshot(),
            &registry.events_since(0),
            Duration::from_millis(45),
        );
        assert_eq!(selected(&runtime), Some("idle"));
        observe(&mut runtime, &mut registry, 60);
        assert_eq!(selected(&runtime), Some("idle"));
        runtime.clear_conditions(Duration::from_millis(70));
        assert!(runtime.selected_appearance("sessions").is_none());
        runtime.baseline(&registry.snapshot(), Duration::from_millis(80));
        assert_eq!(selected(&runtime), Some("idle"));
    }

    #[test]
    fn event_only_behavior_obeys_configured_window_disabled_variants_and_base_fallback() {
        let mut definition = behavior();
        definition.variants[0].brightness = Some(128);
        let mut runtime = CompiledSetup::compile(&document(vec![definition.clone()])).unwrap();
        let mut registry = Registry::default();
        runtime.baseline(&registry.snapshot(), Duration::ZERO);
        fact(&mut registry, "a", 1, event(20), 1);
        observe(&mut runtime, &mut registry, 1);
        assert_eq!(selected(&runtime), Some("finished"));
        assert_eq!(
            runtime.selected_appearance("sessions").unwrap().brightness,
            128
        );
        observe(&mut runtime, &mut registry, 21);
        assert_eq!(selected(&runtime), Some("finished"));
        observe(&mut runtime, &mut registry, 51);
        assert!(runtime.selected_appearance("sessions").is_none());
        fact(&mut registry, "a", 2, state("unknown-state", 50), 52);
        observe(&mut runtime, &mut registry, 52);
        assert_eq!(
            runtime.selected_appearance("sessions").unwrap().variant_id,
            None
        );
        definition.variants[0].enabled = false;
        let mut runtime = CompiledSetup::compile(&document(vec![definition.clone()])).unwrap();
        runtime.baseline(&registry.snapshot(), Duration::from_millis(52));
        fact(&mut registry, "a", 3, event(50), 53);
        observe(&mut runtime, &mut registry, 53);
        assert_eq!(
            runtime.selected_appearance("sessions").unwrap().variant_id,
            None
        );
        definition.enabled = false;
        let mut runtime = CompiledSetup::compile(&document(vec![definition])).unwrap();
        runtime.baseline(&registry.snapshot(), Duration::from_millis(23));
        assert!(runtime.selected_appearance("sessions").is_none());
    }

    #[test]
    fn variant_input_budget_is_per_logical_layer_and_input_failure_hides_only_selected_input() {
        let mut definition = behavior();
        definition.renderer = Renderer::Reactive {
            effect: ReactiveKind::Heatmap,
            palette: None,
        };
        definition.variants[1].renderer = Renderer::Ripples {
            palette: None,
            base_color: None,
            ripple_color: None,
        };
        definition.variants[2].renderer = Renderer::Reactive {
            effect: ReactiveKind::Afterimage,
            palette: None,
        };
        let mut runtime = CompiledSetup::compile(&document(vec![definition.clone()])).unwrap();
        assert!(runtime.requirements().analog_input);
        let other = Layer {
            id: "other".into(),
            ..definition.clone()
        };
        assert!(CompiledSetup::compile(&document(vec![definition.clone(), other])).is_err());
        let mut registry = Registry::default();
        fact(&mut registry, "a", 1, state("working", 100), 0);
        runtime.baseline(&registry.snapshot(), Duration::ZERO);
        assert_eq!(selected(&runtime), Some("working"));
        runtime.preview_tick(1);
        runtime.input_unavailable();
        assert!(runtime.selected_appearance("sessions").is_none());
        fact(&mut registry, "a", 2, event(50), 1);
        observe(&mut runtime, &mut registry, 1);
        assert_eq!(selected(&runtime), Some("finished")); // solid transient unaffected by input failure
        runtime.advance_input(0.1, &[]);
        observe(&mut runtime, &mut registry, 51);
        assert_eq!(selected(&runtime), Some("working"));
        definition.renderer = Renderer::Solid { color: [0; 3] };
        definition.variants[1].enabled = false;
        definition.variants[2].enabled = false;
        assert!(
            !CompiledSetup::compile(&document(vec![definition]))
                .unwrap()
                .requirements()
                .analog_input
        );
    }

    #[test]
    fn variant_rule_capacity_is_bounded_per_layer_not_legacy_global_64() {
        let mut definition = behavior();
        definition.variants = (0..16)
            .map(|index| {
                variant(
                    &format!("variant-{index}"),
                    while_state(Some("working")),
                    [1; 3],
                )
            })
            .collect();
        let doc = document(
            (0..5)
                .map(|index| Layer {
                    id: format!("layer-{index}"),
                    ..definition.clone()
                })
                .collect(),
        );
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        let mut registry = Registry::default();
        fact(&mut registry, "a", 1, state("working", 50), 0);
        runtime.baseline(&registry.snapshot(), Duration::ZERO);
        assert_eq!(
            runtime.selected_appearance("layer-4").unwrap().variant_id,
            Some("variant-15")
        );
    }

    #[test]
    fn variant_brightness_overrides_once_and_black_variant_is_opaque_over_background() {
        let mut status = behavior();
        status.brightness = 32;
        status.variants = vec![
            variant("first", Activation::Always {}, [255; 3]),
            variant("last", Activation::Always {}, [255, 0, 0]),
        ];
        status.variants[1].brightness = Some(128);
        let background = layer(
            "background",
            Renderer::Solid { color: [255; 3] },
            Target::Whole {},
        );
        let mut doc = document(vec![background, status]);
        let runtime = CompiledSetup::compile(&doc).unwrap();
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let mut ctx = context(&info, &layout);
        ctx.brightness = 128;
        assert_eq!(selected(&runtime), Some("last"));
        assert_eq!(
            runtime
                .render(&ctx, Duration::ZERO)
                .get_coord(canonical_coord("F1").unwrap()),
            Color::new(64, 0, 0)
        );
        assert_eq!(runtime.composition(&ctx, Duration::ZERO).len(), 2);
        doc.layers[1].variants[1].renderer = Renderer::Solid { color: [0; 3] };
        let frame = CompiledSetup::compile(&doc)
            .unwrap()
            .render(&ctx, Duration::ZERO);
        assert_eq!(
            frame.get_coord(canonical_coord("F1").unwrap()),
            Color::BLACK
        );
        assert_eq!(
            frame.get_coord(canonical_coord("F2").unwrap()),
            Color::new(128, 128, 128)
        );
    }

    #[test]
    fn variant_reconfigure_preserves_deadlines_and_session_identity_across_reorder() {
        let mut doc = document(vec![behavior()]);
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        let mut registry = Registry::default();
        runtime.baseline(&registry.snapshot(), Duration::ZERO);
        fact(&mut registry, "a", 1, state("working", 200), 0);
        fact(&mut registry, "a", 2, event(200), 10);
        observe(&mut runtime, &mut registry, 10);
        doc.layers[0].variants.reverse();
        doc.layers[0].name = "Renamed".into();
        doc.layers[0].target = Target::Whole {};
        runtime.reconfigure(
            CompiledSetup::compile(&doc).unwrap(),
            &registry.snapshot(),
            &registry.events_since(runtime.event_cursor()),
            Duration::from_millis(20),
        );
        let appearance = runtime.selected_appearance("sessions").unwrap();
        assert_eq!(appearance.variant_id, Some("finished"));
        assert_eq!(appearance.started, Some(Duration::from_millis(10)));
        assert_eq!(appearance.elapsed, Some(Duration::from_millis(10)));
        assert_eq!(appearance.expires, Some(Duration::from_millis(60)));
        fact(&mut registry, "a", 3, Payload::Remove, 30);
        observe(&mut runtime, &mut registry, 30);
        assert!(runtime.selected_appearance("sessions").is_none()); // preserved identity still gates transient
    }

    #[test]
    fn changed_or_new_variants_baseline_without_replaying_events_during_reconfigure() {
        let mut doc = document(vec![behavior()]);
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        let mut registry = Registry::default();
        runtime.baseline(&registry.snapshot(), Duration::ZERO);
        fact(&mut registry, "a", 1, state("working", 200), 0);
        fact(&mut registry, "a", 2, event(200), 10);
        // Unchanged variants see new events exactly once even if an edit arrives before observe.
        runtime.reconfigure(
            CompiledSetup::compile(&doc).unwrap(),
            &registry.snapshot(),
            &registry.events_since(runtime.event_cursor()),
            Duration::from_millis(10),
        );
        assert_eq!(selected(&runtime), Some("finished"));
        if let Activation::OnEvent { duration_ms, .. } = &mut doc.layers[0].variants[0].activation {
            *duration_ms = 100;
        }
        runtime.reconfigure(
            CompiledSetup::compile(&doc).unwrap(),
            &registry.snapshot(),
            &registry.events_since(0),
            Duration::from_millis(20),
        );
        assert_eq!(selected(&runtime), Some("working"));
        doc.layers[0].variants[0].id = "new-identity".into();
        runtime.reconfigure(
            CompiledSetup::compile(&doc).unwrap(),
            &registry.snapshot(),
            &registry.events_since(0),
            Duration::from_millis(30),
        );
        assert_eq!(selected(&runtime), Some("working"));
        fact(&mut registry, "a", 3, event(200), 40);
        observe(&mut runtime, &mut registry, 40);
        assert_eq!(selected(&runtime), Some("new-identity"));
        doc.layers[0].variants[0].enabled = false;
        runtime.reconfigure(
            CompiledSetup::compile(&doc).unwrap(),
            &registry.snapshot(),
            &registry.events_since(0),
            Duration::from_millis(45),
        );
        doc.layers[0].variants[0].enabled = true;
        runtime.reconfigure(
            CompiledSetup::compile(&doc).unwrap(),
            &registry.snapshot(),
            &registry.events_since(0),
            Duration::from_millis(46),
        );
        assert_eq!(selected(&runtime), Some("working"));
    }

    #[test]
    fn variant_reconfigure_reuses_simulation_by_id_not_index() {
        let mut definition = behavior();
        definition.target = Target::Whole {};
        definition.variants[2].renderer = Renderer::Reactive {
            effect: ReactiveKind::Afterimage,
            palette: None,
        };
        let mut doc = document(vec![definition]);
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        let mut registry = Registry::default();
        fact(&mut registry, "a", 1, state("working", 200), 0);
        runtime.baseline(&registry.snapshot(), Duration::ZERO);
        runtime.advance_input(0.1, &[(0x04, 0.9)]);
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let ctx = context(&info, &layout);
        let before = runtime.render(&ctx, Duration::ZERO);
        assert_ne!(before, Frame::black());
        doc.layers[0].variants.reverse();
        runtime.reconfigure(
            CompiledSetup::compile(&doc).unwrap(),
            &registry.snapshot(),
            &registry.events_since(0),
            Duration::from_millis(1),
        );
        assert_eq!(before, runtime.render(&ctx, Duration::ZERO));
        runtime.reset_input();
        assert_eq!(runtime.render(&ctx, Duration::ZERO), Frame::black());
    }

    #[test]
    fn latest_session_occurrence_replaces_slot_without_queued_replay() {
        let mut runtime = CompiledSetup::compile(&document(vec![behavior()])).unwrap();
        let mut registry = Registry::default();
        runtime.baseline(&registry.snapshot(), Duration::ZERO);
        fact(&mut registry, "a", 1, state("working", 200), 0);
        fact(&mut registry, "b", 1, state("idle", 200), 0);
        fact(&mut registry, "a", 2, event(200), 1);
        observe(&mut runtime, &mut registry, 1);
        fact(&mut registry, "b", 2, event(200), 20);
        observe(&mut runtime, &mut registry, 20);
        assert_eq!(
            runtime.selected_appearance("sessions").unwrap().expires,
            Some(Duration::from_millis(70))
        );
        fact(&mut registry, "b", 2, event(200), 25); // duplicate protocol sequence, no renewal
        observe(&mut runtime, &mut registry, 25);
        assert_eq!(
            runtime.selected_appearance("sessions").unwrap().expires,
            Some(Duration::from_millis(70))
        );
        fact(&mut registry, "b", 3, Payload::Remove, 30);
        observe(&mut runtime, &mut registry, 30);
        assert_eq!(selected(&runtime), Some("working")); // a's earlier completion is not replayed
    }

    #[test]
    fn matrix_black_top_reorder_and_disabled_are_opaque_not_pixel_transparency() {
        let matrix = layer("matrix", effect(EffectKind::Matrix), Target::Whole {});
        let black = layer(
            "black",
            Renderer::Solid { color: [0; 3] },
            selection(&["a", "f1"]),
        );
        let mut doc = document(vec![matrix.clone(), black.clone()]);
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let mut ctx = context(&info, &layout);
        ctx.animation_seconds = 0.7;
        let expected = EffectKind::Matrix.render(&ctx);
        let result = render(&doc, 0.7);
        for key in layout.keys() {
            let expected = if ["a", "f1"]
                .iter()
                .any(|name| canonical_coord(name) == Some(key.coord))
            {
                Color::BLACK
            } else {
                expected.get_coord(key.coord)
            };
            assert_eq!(result.get_coord(key.coord), expected);
        }
        assert_ne!(result, Frame::black());
        doc.layers.swap(0, 1);
        assert_eq!(render(&doc, 0.7), expected);
        doc.layers = vec![matrix, black];
        doc.layers[1].enabled = false;
        assert_eq!(render(&doc, 0.7), expected);
    }

    #[test]
    fn reconfigure_preserves_unrelated_input_simulation_across_reorder_and_edit() {
        let mut doc = document(vec![
            layer("matrix", effect(EffectKind::Matrix), Target::Whole {}),
            layer(
                "input",
                Renderer::Reactive {
                    effect: ReactiveKind::Afterimage,
                    palette: None,
                },
                selection(&["a"]),
            ),
        ]);
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        for tick in 0..7 {
            runtime.preview_tick(tick);
        }
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let ctx = context(&info, &layout);
        let a = canonical_coord("a").unwrap();
        let before = runtime.render(&ctx, Duration::from_secs(1)).get_coord(a);
        let Simulation::Reactive(sim) = &runtime.layers[1].simulation else {
            panic!()
        };
        let address = &**sim as *const _;
        doc.layers[0].renderer = effect(EffectKind::Aurora);
        doc.layers[0].target = selection(&["s"]);
        doc.layers.swap(0, 1);
        let registry = Registry::default();
        runtime.reconfigure(
            CompiledSetup::compile(&doc).unwrap(),
            &registry.snapshot(),
            &registry.events_since(0),
            Duration::ZERO,
        );
        let Simulation::Reactive(sim) = &runtime.layers[0].simulation else {
            panic!()
        };
        assert_eq!(&**sim as *const _, address);
        assert_eq!(
            runtime.render(&ctx, Duration::from_secs(1)).get_coord(a),
            before
        );
        assert_eq!(
            runtime.layers[1].definition.renderer,
            effect(EffectKind::Aurora)
        );
        let mut invalid = doc.clone();
        invalid.layers[0].name.clear();
        assert!(CompiledSetup::compile(&invalid).is_err());
        assert_eq!(
            runtime.render(&ctx, Duration::from_secs(1)).get_coord(a),
            before
        );
    }

    #[test]
    fn reconfigure_keeps_deadlines_and_pending_events_but_never_replays_for_new_rules() {
        let mut transient = layer(
            "event",
            Renderer::Solid { color: [0, 255, 0] },
            Target::Whole {},
        );
        transient.activation = Activation::OnEvent {
            source: "pi".into(),
            instance: None,
            event: "done".into(),
            duration_ms: 200,
        };
        let mut doc = document(vec![
            layer("base", effect(EffectKind::Matrix), Target::Whole {}),
            transient,
        ]);
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        let mut registry = Registry::default();
        runtime.baseline(&registry.snapshot(), Duration::ZERO);
        publish(
            &mut registry,
            1,
            Payload::Event {
                event: "done".into(),
                ttl_ms: 1000,
            },
            20,
        );
        // This event has not been ticked yet: adoption must not drop it for the
        // old rule or replay it for a freshly duplicated rule.
        let mut new_rule = doc.layers[1].clone();
        new_rule.id = "new".into();
        doc.layers.push(new_rule);
        doc.layers[0].renderer = effect(EffectKind::Aurora);
        runtime.reconfigure(
            CompiledSetup::compile(&doc).unwrap(),
            &registry.snapshot(),
            &registry.events_since(runtime.event_cursor()),
            Duration::from_millis(100),
        );
        assert!(runtime.conditions.is_active("event"));
        assert!(!runtime.conditions.is_active("new"));
        observe(&mut runtime, &mut registry, 219);
        assert!(runtime.conditions.is_active("event"));
        // Another unrelated edit must preserve, not extend, the original deadline.
        doc.layers[0].brightness = 90;
        runtime.reconfigure(
            CompiledSetup::compile(&doc).unwrap(),
            &registry.snapshot(),
            &registry.events_since(runtime.event_cursor()),
            Duration::from_millis(219),
        );
        observe(&mut runtime, &mut registry, 220);
        assert!(!runtime.conditions.is_active("event"));
        assert!(!runtime.conditions.is_active("new"));
        doc.layers[1].activation = Activation::OnEvent {
            source: "pi".into(),
            instance: None,
            event: "done".into(),
            duration_ms: 900,
        };
        runtime.reconfigure(
            CompiledSetup::compile(&doc).unwrap(),
            &registry.snapshot(),
            &registry.events_since(0),
            Duration::from_millis(230),
        );
        assert!(!runtime.conditions.is_active("event"));
    }

    #[test]
    fn disjoint_effects_and_union_masks_preserve_sparse_physical_gaps() {
        let mut doc = document(vec![
            layer(
                "aurora",
                effect(EffectKind::Aurora),
                selection(&["a", "f1"]),
            ),
            layer(
                "prism",
                effect(EffectKind::Prism),
                Target::Selection {
                    keys: vec!["space".into()],
                    zones: vec![TargetZone::Arrows],
                    groups: vec!["home".into()],
                },
            ),
        ]);
        doc.groups
            .insert("home".into(), vec!["f1".into(), "f3".into()]);
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let ctx = context(&info, &layout);
        let runtime = CompiledSetup::compile(&doc).unwrap();
        let contributions = runtime.composition(&ctx, Duration::from_secs(1));
        assert_eq!(contributions.len(), 2);
        let result = runtime.render(&ctx, Duration::from_secs(1));
        for key in layout.keys() {
            let winner = compositor::winning_layer(&contributions, key, Duration::ZERO);
            let expected = winner.map_or(Color::BLACK, |i| {
                contributions[i].frame.get_coord(key.coord)
            });
            assert_eq!(result.get_coord(key.coord), expected);
        }
        let f1 = layout
            .keys()
            .iter()
            .find(|key| key.coord == canonical_coord("f1").unwrap())
            .unwrap();
        assert_eq!(
            compositor::winning_layer(&contributions, f1, Duration::ZERO),
            Some(1)
        );
        assert_eq!(result.get(0, 2), Color::BLACK); // F2 sits between the selected F1 and F3
        assert_eq!(result.get(0, 13), Color::BLACK); // unassigned cell after F12
        assert_eq!(
            result.get_coord(canonical_coord("s").unwrap()),
            Color::BLACK
        );
        assert_eq!(render(&document(vec![]), 1.0), Frame::black());
    }

    #[test]
    fn palette_speed_layer_brightness_and_global_safety_multiplier_are_applied_once() {
        let mut doc = document(vec![layer(
            "aurora",
            Renderer::Effect {
                effect: EffectKind::Aurora,
                palette: Some(PaletteName::Ocean),
                speed: 230,
            },
            Target::Whole {},
        )]);
        doc.layers[0].brightness = 180;
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let mut ctx = context(&info, &layout);
        ctx.brightness = 90;
        let runtime = CompiledSetup::compile(&doc).unwrap();
        let frame = runtime.render(&ctx, Duration::from_secs(2));
        let expected_ctx = RenderContext {
            brightness: (180u16 * 90 / 255) as u8,
            palette: PaletteName::Ocean,
            animation_seconds: 4.6,
            ..ctx.clone()
        };
        assert_eq!(frame, EffectKind::Aurora.render(&expected_ctx));
        ctx.animation_seconds = 0.0;
        assert_eq!(frame, runtime.render(&ctx, Duration::from_secs(2)));
        ctx.brightness = 0;
        assert_eq!(runtime.render(&ctx, Duration::from_secs(2)), Frame::black());
        ctx.brightness = 255;
        assert_ne!(frame, runtime.render(&ctx, Duration::from_secs(2)));
    }

    #[test]
    fn pulse_period_and_sweep_cover_the_entire_mask_including_black_pixels() {
        let pulse = document(vec![layer(
            "pulse",
            Renderer::Pulse {
                color: [255, 80, 0],
                period_ms: 2000,
            },
            selection(&["a"]),
        )]);
        let a = canonical_coord("a").unwrap();
        assert_eq!(render(&pulse, 0.0).get_coord(a), Color::new(64, 20, 0));
        assert_eq!(render(&pulse, 1.0).get_coord(a), Color::new(255, 80, 0));
        assert_eq!(render(&pulse, 2.0).get_coord(a), Color::new(64, 20, 0));
        let sweep = document(vec![
            layer(
                "base",
                Renderer::Solid { color: [0, 0, 255] },
                Target::Whole {},
            ),
            layer(
                "sweep",
                Renderer::Sweep {
                    background: Default::default(),
                    color: [255, 0, 0],
                    period_ms: 2000,
                },
                selection(&["a", "s", "d", "f", "g", "h"]),
            ),
        ]);
        let start = render(&sweep, 0.0);
        assert_eq!(start.get_coord(a), Color::new(255, 0, 0));
        assert_eq!(start.get_coord(canonical_coord("s").unwrap()), Color::BLACK);
        assert_eq!(
            start.get_coord(canonical_coord("j").unwrap()),
            Color::new(0, 0, 255)
        );
        assert_eq!(
            start.get_coord(canonical_coord("h").unwrap()),
            Color::new(195, 0, 0)
        );
        let later = render(&sweep, 1.0);
        assert_eq!(later.get_coord(a), Color::new(75, 0, 0));
        assert_eq!(
            later.get_coord(canonical_coord("s").unwrap()),
            Color::new(135, 0, 0)
        );
        assert_eq!(
            later.get_coord(canonical_coord("f").unwrap()),
            Color::new(255, 0, 0)
        );
        assert_eq!(later.get_coord(canonical_coord("g").unwrap()), Color::BLACK);
    }

    #[test]
    fn conditional_base_and_variant_render_on_activation_clock_and_match_legacy_primitives() {
        use crate::automation::SceneKind;
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let ctx = context(&info, &layout);
        let keys: Vec<String> = ["F1", "F2", "F3", "F4", "F5", "F6"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        for (renderer, kind, legacy_effect) in [
            (
                Renderer::Pulse {
                    color: [0, 180, 255],
                    period_ms: 2000,
                },
                SceneKind::Pulse,
                None,
            ),
            (
                Renderer::Sweep {
                    background: Default::default(),
                    color: [0, 180, 255],
                    period_ms: 600,
                },
                SceneKind::Sweep,
                None,
            ),
            (
                effect(EffectKind::Matrix),
                SceneKind::Effect,
                Some(EffectKind::Matrix),
            ),
        ] {
            for as_variant in [false, true] {
                let mut layer = layer(
                    "sessions",
                    renderer.clone(),
                    Target::Selection {
                        keys: keys.clone(),
                        zones: vec![],
                        groups: vec![],
                    },
                );
                layer.activation = while_state(Some("working"));
                if as_variant {
                    let mut appearance = variant("working", layer.activation.clone(), [0; 3]);
                    appearance.renderer = renderer.clone();
                    layer.variants.push(appearance);
                }
                let mut config = AutomationConfig::default();
                config
                    .rules
                    .push(activation_rule("legacy", &layer.activation).unwrap());
                config.scenes.insert(
                    "condition".into(),
                    Scene {
                        kind,
                        effect: legacy_effect,
                        keys: keys.clone(),
                        ..Scene::default()
                    },
                );
                let mut legacy = AutomationRuntime::new(config).unwrap();
                let mut runtime = CompiledSetup::compile(&document(vec![layer])).unwrap();
                let mut registry = Registry::default();
                legacy.baseline(&registry.snapshot(), Duration::ZERO);
                runtime.baseline(&registry.snapshot(), Duration::ZERO);
                fact(&mut registry, "a", 1, state("working", 5000), 10);
                for now in [10, 110, 310, 1010, 2010] {
                    observe(&mut runtime, &mut registry, now);
                    legacy.observe(
                        &registry.snapshot(),
                        &registry.events_since(legacy.event_cursor()),
                        Duration::from_millis(now),
                    );
                    assert_eq!(
                        runtime.selected_appearance("sessions").unwrap().elapsed,
                        Some(Duration::from_millis(now - 10))
                    );
                    let expected = compositor::compose(
                        Frame::black(),
                        &layout,
                        &legacy.layers(&ctx),
                        Duration::from_millis(now),
                    );
                    assert_eq!(
                        runtime.render(&ctx, Duration::from_secs(999)),
                        expected,
                        "{kind:?} variant={as_variant} now={now}"
                    );
                }
            }
        }
    }
    #[test]
    fn every_catalog_renderer_keeps_its_actual_renderer_and_default_palette() {
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        for entry in catalog::all() {
            if let catalog::RendererKind::Static(effect_kind) = entry.renderer {
                let doc = document(vec![layer("effect", effect(effect_kind), Target::Whole {})]);
                let ctx = RenderContext {
                    palette: entry.defaults.palette,
                    animation_seconds: 1.0,
                    ..context(&info, &layout)
                };
                assert_eq!(render(&doc, 1.0), effect_kind.render(&ctx), "{}", entry.id);
            }
        }
    }

    #[test]
    fn live_resource_conflicts_reject_even_conditionally_hidden_analog_layers() {
        let reactive = layer(
            "reactive",
            Renderer::Reactive {
                effect: ReactiveKind::Afterimage,
                palette: None,
            },
            Target::Whole {},
        );
        let mut ripple = layer(
            "ripples",
            Renderer::Ripples {
                palette: None,
                base_color: None,
                ripple_color: None,
            },
            selection(&["a"]),
        );
        ripple.activation = Activation::WhileState {
            source: "absent".into(),
            instance: None,
            state: None,
        };
        let mut doc = document(vec![reactive, ripple]);
        assert!(
            CompiledSetup::compile(&doc)
                .err()
                .unwrap()
                .contains("one enabled analog")
        );
        doc.layers[1].enabled = false;
        let runtime = CompiledSetup::compile(&doc).unwrap();
        assert!(runtime.requirements().analog_input);
        let mut invalid = DeviceInfo::synthetic_80he();
        invalid.max_columns = 21;
        assert!(runtime.validate_device(&invalid).is_err());
    }

    #[test]
    fn reactive_preview_is_isolated_deterministic_and_input_failure_reveals_background() {
        for kind in [
            ReactiveKind::Afterimage,
            ReactiveKind::Heatmap,
            ReactiveKind::Constellation,
        ] {
            let doc = document(vec![
                layer(
                    "base",
                    Renderer::Solid { color: [23, 0, 0] },
                    Target::Whole {},
                ),
                layer(
                    "reaction",
                    Renderer::Reactive {
                        effect: kind,
                        palette: Some(PaletteName::Ocean),
                    },
                    selection(&["a", "s", "d", "f"]),
                ),
            ]);
            let mut a = CompiledSetup::compile(&doc).unwrap();
            let mut b = CompiledSetup::compile(&doc).unwrap();
            let untouched = CompiledSetup::compile(&doc).unwrap();
            let info = DeviceInfo::synthetic_80he();
            let layout = KeyboardLayout::for_device(&info);
            let ctx = context(&info, &layout);
            for tick in 0..12 {
                a.preview_tick(tick);
                b.preview_tick(tick);
                assert_eq!(
                    a.render(&ctx, Duration::ZERO),
                    b.render(&ctx, Duration::ZERO)
                );
            }
            assert_ne!(
                a.render(&ctx, Duration::ZERO),
                untouched.render(&ctx, Duration::ZERO)
            );
            a.input_unavailable();
            let base = render(&document(vec![doc.layers[0].clone()]), 0.0);
            assert_eq!(a.render(&ctx, Duration::ZERO), base);
            a.advance_input(0.1, &[(0x04, 1.0)]);
            assert_ne!(a.render(&ctx, Duration::ZERO), base);
            a.preview_tick(0);
            b.preview_tick(0);
            assert_eq!(
                a.render(&ctx, Duration::ZERO),
                b.render(&ctx, Duration::ZERO)
            );
        }
    }

    #[test]
    fn ripple_two_tone_and_focus_reuse_shared_pure_implementations() {
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let ctx = context(&info, &layout);
        let doc = document(vec![layer(
            "ripple",
            Renderer::Ripples {
                palette: None,
                base_color: Some([0, 0, 20]),
                ripple_color: Some([255, 255, 0]),
            },
            selection(&["a", "s"]),
        )]);
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        assert_eq!(
            runtime
                .render(&ctx, Duration::ZERO)
                .get_coord(canonical_coord("a").unwrap()),
            Color::new(0, 0, 20)
        );
        runtime.advance_input(0.0, &[(0x04, 1.0)]);
        assert_eq!(
            runtime
                .render(&ctx, Duration::ZERO)
                .get_coord(canonical_coord("a").unwrap()),
            Color::new(255, 255, 0)
        );
        let doc = document(vec![layer(
            "focus",
            Renderer::Focus {
                focus_minutes: 1,
                break_minutes: 1,
                cycles: 2,
                start_paused: false,
                meeting_safe: false,
                dim: true,
            },
            Target::Whole {},
        )]);
        for seconds in [0, 30, 60, 90, 120, 240] {
            let config = FocusConfig {
                focus_minutes: 1,
                break_minutes: 1,
                cycles: 2,
                dim: true,
                ..FocusConfig::default()
            };
            assert_eq!(
                render(&doc, seconds as f64),
                focus::render_focus(
                    &ctx,
                    focus::state_after(&config, Duration::from_secs(seconds)),
                    true
                )
            );
        }
    }

    #[test]
    fn condition_leases_events_transitions_and_resume_share_automation_semantics() {
        let mut state = layer(
            "state",
            Renderer::Solid { color: [0, 0, 255] },
            Target::Whole {},
        );
        state.activation = Activation::WhileState {
            source: "pi".into(),
            instance: Some("a".into()),
            state: Some("working".into()),
        };
        let mut event = layer(
            "event",
            Renderer::Solid { color: [0, 255, 0] },
            Target::Whole {},
        );
        event.activation = Activation::OnEvent {
            source: "pi".into(),
            instance: None,
            event: "done".into(),
            duration_ms: 200,
        };
        let mut transition = layer(
            "transition",
            Renderer::Solid {
                color: [255, 255, 0],
            },
            Target::Whole {},
        );
        transition.activation = Activation::OnTransition {
            source: "pi".into(),
            instance: None,
            from_state: Some("working".into()),
            state: "idle".into(),
            duration_ms: 100,
        };
        let base = layer(
            "base",
            Renderer::Solid { color: [77, 0, 0] },
            Target::Whole {},
        );
        let doc = document(vec![base, state, event, transition]);
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let ctx = context(&info, &layout);
        let color = |runtime: &CompiledSetup| {
            runtime
                .render(&ctx, Duration::ZERO)
                .get_coord(layout.keys()[0].coord)
        };
        let mut registry = Registry::default();
        runtime.baseline(&registry.snapshot(), Duration::ZERO);
        assert_eq!(color(&runtime), Color::new(77, 0, 0));
        publish(
            &mut registry,
            1,
            Payload::State {
                state: "working".into(),
                ttl_ms: 1000,
            },
            10,
        );
        observe(&mut runtime, &mut registry, 10);
        assert_eq!(color(&runtime), Color::new(0, 0, 255));
        publish(
            &mut registry,
            2,
            Payload::Event {
                event: "done".into(),
                ttl_ms: 1000,
            },
            20,
        );
        observe(&mut runtime, &mut registry, 20);
        assert_eq!(color(&runtime), Color::new(0, 255, 0));
        publish(
            &mut registry,
            3,
            Payload::State {
                state: "idle".into(),
                ttl_ms: 1000,
            },
            30,
        );
        observe(&mut runtime, &mut registry, 30);
        assert_eq!(color(&runtime), Color::new(255, 255, 0));
        observe(&mut runtime, &mut registry, 130); // transition deadline exact
        assert_eq!(color(&runtime), Color::new(0, 255, 0));
        runtime.baseline(&registry.snapshot(), Duration::from_millis(140));
        observe(&mut runtime, &mut registry, 140); // old event never replayed
        assert_eq!(color(&runtime), Color::new(77, 0, 0));
        publish(
            &mut registry,
            4,
            Payload::State {
                state: "working".into(),
                ttl_ms: 100,
            },
            150,
        );
        observe(&mut runtime, &mut registry, 150);
        assert_eq!(color(&runtime), Color::new(0, 0, 255));
        observe(&mut runtime, &mut registry, 250);
        assert_eq!(color(&runtime), Color::new(77, 0, 0));
        runtime.clear_conditions(Duration::from_millis(260));
        assert_eq!(color(&runtime), Color::new(77, 0, 0));
    }
}

#[cfg(test)]
#[path = "layer_event_duration_tests.rs"]
mod event_duration_tests;
#[cfg(test)]
#[path = "sweep_background_tests.rs"]
mod sweep_background_tests;
