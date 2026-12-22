//! Live adapter for the same pure setup runtime used by previews.
//! Construction and preview never initialize SDKs or publish synthetic facts.
use super::{ProgramResult, SignalProgram};
use crate::ingress::SharedSources;
use crate::render::{Frame, RenderContext};
use crate::sdk::analog::AnalogSdk;
use crate::sdk::rgb::DeviceInfo;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use underglow::layer_runtime::CompiledSetup;
use underglow::setup::SetupDocument;

pub struct SetupProgram {
    runtime: CompiledSetup,
    sources: SharedSources,
    analog: Option<AnalogSdk>,
    started: Option<Instant>,
    previous: Option<Instant>,
    elapsed: Duration,
    sources_available: bool,
    preview_fps: u32,
}

impl SetupProgram {
    pub(crate) fn new(
        document: &SetupDocument,
        sources: Option<SharedSources>,
        preview_fps: u32,
    ) -> Result<Self, String> {
        Ok(Self::from_runtime(
            CompiledSetup::compile(document)?,
            sources.unwrap_or_default(),
            preview_fps,
        ))
    }

    pub(crate) fn from_runtime(
        runtime: CompiledSetup,
        sources: SharedSources,
        preview_fps: u32,
    ) -> Self {
        Self {
            runtime,
            sources,
            analog: None,
            started: None,
            previous: None,
            elapsed: Duration::ZERO,
            sources_available: false,
            preview_fps: preview_fps.max(1),
        }
    }

    fn observe(&mut self, baseline: bool) {
        match self.sources.observe(self.runtime.event_cursor()) {
            Ok(observation) => {
                if baseline || !self.sources_available {
                    self.runtime
                        .baseline(&observation.snapshot, observation.now);
                } else {
                    self.runtime.observe(
                        &observation.snapshot,
                        &observation.events,
                        observation.now,
                    );
                }
                self.sources_available = true;
            }
            Err(error) => {
                // Fail only conditional contributions, not unrelated renderers.
                self.runtime.clear_conditions(Duration::ZERO);
                self.sources_available = false;
                eprintln!("warning: setup sources unavailable: {error}");
            }
        }
    }
}

impl SignalProgram for SetupProgram {
    fn setup_runtime(&mut self) -> Option<&mut CompiledSetup> {
        Some(&mut self.runtime)
    }

    fn initialize(&mut self) -> ProgramResult {
        if self.started.is_some() {
            return Err("setup is already initialized".into());
        }
        self.runtime.reset_input();
        self.elapsed = Duration::ZERO;
        self.observe(true);
        if self.runtime.requirements().analog_input {
            match AnalogSdk::open(None) {
                Ok(analog) => self.analog = Some(analog),
                Err(error) => {
                    self.runtime.input_unavailable();
                    eprintln!("warning: setup input layer unavailable: {error}");
                }
            }
        }
        let now = Instant::now();
        self.started = Some(now);
        self.previous = Some(now);
        Ok(())
    }

    fn validate_device(&self, info: &DeviceInfo) -> ProgramResult {
        self.runtime.validate_device(info)?;
        Ok(())
    }

    fn requires_light_bar(&self) -> bool {
        self.runtime.requirements().light_bar
    }

    fn tick(&mut self, interrupted: &AtomicBool) -> ProgramResult {
        if interrupted.load(Ordering::SeqCst) {
            return Ok(());
        }
        let started = self.started.ok_or("setup has not been initialized")?;
        let now = Instant::now();
        self.elapsed = now.duration_since(started);
        let dt = self
            .previous
            .map_or(0.0, |previous| now.duration_since(previous).as_secs_f32());
        self.previous = Some(now);
        if let Some(analog) = &self.analog {
            match analog.read() {
                Ok(keys) => {
                    let keys: Vec<_> = keys
                        .iter()
                        .map(|key| (key.key_code, key.pressure))
                        .collect();
                    self.runtime.advance_input(dt, &keys);
                }
                Err(error) => {
                    self.runtime.input_unavailable();
                    if let Some(mut analog) = self.analog.take() {
                        let _ = analog.close();
                    }
                    eprintln!("warning: setup input layer unavailable until resume: {error}");
                }
            }
        }
        self.observe(false);
        let metrics = self.sources.metrics(self.runtime.requirements().metrics);
        self.sources.apply_readings(&mut self.runtime, metrics);
        Ok(())
    }

    fn preview_tick(&mut self, tick: u32) {
        // Unlike the engine's live-source preview, ordinary config previews have
        // no live facts. Only this private simulation receives demo input.
        self.runtime
            .preview_tick_at(tick, 1.0 / self.preview_fps as f32);
        self.elapsed = Duration::from_secs_f64(f64::from(tick) / f64::from(self.preview_fps));
        self.runtime.observe(
            &underglow::external::Snapshot {
                revision: 0,
                event_cursor: 0,
                states: vec![],
            },
            &underglow::external::EventBatch {
                cursor: 0,
                gap: false,
                events: vec![],
            },
            self.elapsed,
        );
    }

    fn prepare_render(&mut self, ctx: &RenderContext<'_>) {
        self.runtime.prepare_render(ctx, self.elapsed);
    }

    fn render(&self, ctx: &RenderContext<'_>) -> Frame {
        // Session's legacy animation clock is already globally speed-adjusted.
        // The canonical runtime needs unscaled elapsed for per-layer speeds.
        self.runtime.render(ctx, self.elapsed)
    }

    fn composition(&self, ctx: &RenderContext<'_>) -> (Frame, Vec<underglow::compositor::Layer>) {
        // Canonical arbitration owns the whole frame; the config host rejects
        // legacy notification/automation overlays rather than hiding them here.
        (self.render(ctx), Vec::new())
    }

    fn automation_diagnostics(
        &self,
        ctx: &RenderContext<'_>,
    ) -> Vec<underglow::automation::RuleDiagnostic> {
        self.runtime.diagnostics(ctx)
    }

    fn finished(&self) -> bool {
        false
    }

    fn shutdown(&mut self, _interrupted: bool) -> ProgramResult {
        self.started = None;
        self.previous = None;
        self.elapsed = Duration::ZERO;
        self.runtime.reset_input();
        self.runtime.clear_conditions(Duration::ZERO);
        self.runtime.set_metric_snapshot(Default::default());
        if let Some(mut analog) = self.analog.take() {
            analog.close()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::KeyboardLayout;
    use crate::render::{Color, PaletteName};
    use underglow::external::{Message, Payload};

    fn document() -> SetupDocument {
        SetupDocument::from_toml(include_str!("../../examples/layer-setup.toml")).unwrap()
    }

    #[test]
    fn signal_condition_live_battery_uses_one_worker_and_no_keyboard() {
        use underglow::meter::Health;
        use underglow::signal_condition::{
            Comparison, Condition, ConditionGroup, MatchMode, Verdict,
        };

        use underglow::setup::{Metric, SignalDefinition};

        let mut doc: SetupDocument =
            serde_json::from_str(include_str!("../../examples/battery-pulse.json")).unwrap();
        doc.signals.push(SignalDefinition {
            id: "charging".into(),
            name: "Charging".into(),
            metric: Metric::BatteryCharging,
            ..doc.signals[0].clone()
        });
        let mut other = doc.layers[0].clone();
        other.id = "not-charging".into();
        doc.layers.push(other);
        for (layer, comparison) in doc
            .layers
            .iter_mut()
            .zip([Comparison::IsOn, Comparison::IsOff])
        {
            layer.show_when = Some(ConditionGroup {
                mode: MatchMode::All,
                conditions: vec![Condition {
                    signal_id: "charging".into(),
                    comparison,
                }],
            });
        }
        doc.schema_version = doc.minimum_schema_version();
        let runtime = CompiledSetup::compile(&doc).unwrap();
        assert!(!runtime.requirements().analog_input);
        let sources = SharedSources::default();
        let mut program = SetupProgram::from_runtime(runtime, sources.clone(), 30);
        program.initialize().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let level = loop {
            program.tick(&AtomicBool::new(false)).unwrap();
            let level = program
                .runtime
                .signal_reading("battery-arrows")
                .unwrap()
                .sample;
            if level.health() != Health::Warming {
                break level;
            }
            assert!(Instant::now() < deadline, "battery worker did not publish");
            std::thread::sleep(Duration::from_millis(20));
        };
        let [on, off] = ["battery-arrows", "not-charging"]
            .map(|id| program.runtime.signal_condition(id).unwrap().result);
        println!(
            "Live battery {:?}, charging on {on:?}, off {off:?}",
            level.value_milli()
        );
        assert!(matches!(
            (on, off),
            (Verdict::Pass, Verdict::Fail)
                | (Verdict::Fail, Verdict::Pass)
                | (Verdict::Unknown, Verdict::Unknown)
        ));

        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let ctx = RenderContext {
            info: &info,
            layout: &layout,
            brightness: 255,
            palette: PaletteName::Heat,
            tick: 0,
            animation_seconds: 0.,
        };
        program.prepare_render(&ctx);
        let visible = level.health() == Health::Ready && on != Verdict::Unknown;
        assert_eq!(program.render(&ctx).get(4, 15) != Color::BLACK, visible);
        let layers = program.runtime.visualizations();
        assert_eq!(
            layers["battery-arrows"].active,
            visible && on == Verdict::Pass
        );
        assert_eq!(
            layers["not-charging"].active,
            visible && off == Verdict::Pass
        );
        assert!(sources.battery.started());
        assert!(!sources.cpu.started() && !sources.memory.started());
        program.shutdown(false).unwrap();
    }

    #[test]
    fn explicit_prepare_matches_scenario_transition_without_sdk_and_shutdown_clears_history() {
        use underglow::scenarios::Scenario;
        let doc: SetupDocument = serde_json::from_value(serde_json::json!({"schema_version":1,"id":"fade","name":"Fade","layers":[
            {"id":"status","name":"Status","target":{"kind":"whole"},"transition":{"duration_ms":100},
             "renderer":{"kind":"solid","color":[0,0,200]},
             "variants":[{"id":"working","name":"Working","activation":{"kind":"while-state","source":"pi","state":"working"},"renderer":{"kind":"solid","color":[200,0,0]}}]}
        ]})).unwrap();
        let mut program = SetupProgram::new(&doc, None, 30).unwrap();
        let mut pure = CompiledSetup::compile(&doc).unwrap();
        let mut scenario = Scenario::default();
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let ctx = RenderContext {
            info: &info,
            layout: &layout,
            brightness: 255,
            palette: PaletteName::Heat,
            tick: 0,
            animation_seconds: 999.0,
        };
        program
            .runtime
            .baseline(&scenario.snapshot(), scenario.now());
        pure.baseline(&scenario.snapshot(), scenario.now());
        program.prepare_render(&ctx);
        pure.prepare_render(&ctx, Duration::ZERO);
        scenario.advance_to(Duration::from_millis(100)).unwrap();
        scenario.publish_state("pi", "a", "working", 1000).unwrap();
        for (now, expected) in [
            (100, Color::new(0, 0, 200)),
            (150, Color::new(100, 0, 100)),
            (200, Color::new(200, 0, 0)),
        ] {
            scenario.advance_to(Duration::from_millis(now)).unwrap();
            let snapshot = scenario.snapshot();
            let events = scenario.events_since(0);
            program.runtime.observe(&snapshot, &events, scenario.now());
            pure.observe(&snapshot, &events, scenario.now());
            program.elapsed = scenario.now();
            program.prepare_render(&ctx);
            pure.prepare_render(&ctx, scenario.now());
            assert_eq!(program.render(&ctx), pure.render(&ctx, scenario.now()));
            assert_eq!(
                program.render(&ctx).get_coord(layout.keys()[0].coord),
                expected
            );
            assert!(program.analog.is_none());
            assert!(program.started.is_none());
        }
        program.shutdown(false).unwrap();
        assert!(program.runtime.transition("status").is_none());
        assert_eq!(
            program.render(&ctx).get_coord(layout.keys()[0].coord),
            Color::new(0, 0, 200)
        );
    }

    #[test]
    fn constructor_and_preview_match_shared_runtime_without_sdk_or_live_facts() {
        let mut doc = document();
        doc.layers[1].activation = underglow::setup::Activation::Always {};
        doc.layers[1].renderer = underglow::setup::Renderer::Reactive {
            effect: underglow::reactive::ReactiveKind::Afterimage,
            palette: Some(PaletteName::Ocean),
        };
        let sources = SharedSources::default();
        let before = sources.observe(0).unwrap().snapshot;
        let mut program = SetupProgram::new(&doc, Some(sources.clone()), 40).unwrap();
        let mut pure = CompiledSetup::compile(&doc).unwrap();
        assert!(program.analog.is_none());
        assert!(program.started.is_none());
        assert!(program.tick(&AtomicBool::new(false)).is_err());
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let ctx = RenderContext {
            info: &info,
            layout: &layout,
            brightness: 90,
            palette: PaletteName::Heat,
            tick: 0,
            animation_seconds: 999.0,
        };
        for tick in 0..20 {
            program.preview_tick(tick);
            pure.preview_tick_at(tick, 1.0 / 40.0);
            let elapsed = Duration::from_secs_f64(f64::from(tick) / 40.0);
            assert_eq!(program.render(&ctx), pure.render(&ctx, elapsed));
        }
        assert!(program.analog.is_none());
        assert!(program.started.is_none());
        assert_eq!(before, sources.observe(0).unwrap().snapshot);
        assert!(program.notification_snapshot().is_none());
        program.shutdown(false).unwrap();
        program.shutdown(true).unwrap();
        assert!(program.analog.is_none());
        assert!(program.started.is_none());
    }

    #[test]
    fn live_noninput_adapter_baselines_sources_and_shutdown_discards_transients() {
        let mut doc = document();
        doc.layers[1].renderer = underglow::setup::Renderer::Solid { color: [255, 0, 0] };
        doc.layers[1].brightness = 255;
        doc.layers[1].target = underglow::setup::Target::Whole {};
        doc.layers[1].activation = underglow::setup::Activation::OnEvent {
            source: "pi".into(),
            instance: None,
            event: "done".into(),
            duration_ms: 1000,
        };
        let sources = SharedSources::default();
        let publish = |sequence| {
            sources
                .apply(Message {
                    schema_version: 1,
                    source: "pi".into(),
                    instance: "a".into(),
                    sequence,
                    payload: Payload::Event {
                        event: "done".into(),
                        ttl_ms: 1000,
                    },
                })
                .unwrap()
        };
        publish(1);
        let mut program = SetupProgram::new(&doc, Some(sources.clone()), 30).unwrap();
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let ctx = RenderContext {
            info: &info,
            layout: &layout,
            brightness: 255,
            palette: PaletteName::Heat,
            tick: 0,
            animation_seconds: 0.0,
        };
        // Purely noninput layers: initialize/tick never call either SDK.
        program.initialize().unwrap();
        assert_ne!(
            program.render(&ctx).get_coord(layout.keys()[0].coord),
            Color::new(255, 0, 0)
        );
        assert!(program.initialize().is_err());
        publish(2);
        program.tick(&AtomicBool::new(false)).unwrap();
        assert_eq!(
            program.render(&ctx).get_coord(layout.keys()[0].coord),
            Color::new(255, 0, 0)
        );
        program.shutdown(true).unwrap();
        assert!(program.started.is_none());
        program.initialize().unwrap();
        program.tick(&AtomicBool::new(false)).unwrap();
        assert_ne!(
            program.render(&ctx).get_coord(layout.keys()[0].coord),
            Color::new(255, 0, 0)
        );
        program.shutdown(false).unwrap();
    }

    #[test]
    fn build_config_signal_uses_canonical_setup_not_legacy_effect() {
        let mut config: crate::config::AppConfig =
            toml::from_str(include_str!("../../examples/layers-profile.toml")).unwrap();
        config.sdk_path = Some("/not/a/real/rgb-sdk".into());
        config.speed = 400; // must not multiply canonical effect speeds again
        config.validate().unwrap();
        let mut mounted = crate::build_config_signal(&config).unwrap();
        let mut expected = CompiledSetup::compile(config.setup.as_ref().unwrap()).unwrap();
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        for tick in 0..6 {
            mounted.preview_tick(tick);
            expected.preview_tick_at(tick, 1.0 / config.fps as f32);
            let ctx = RenderContext {
                info: &info,
                layout: &layout,
                brightness: config.brightness,
                palette: config.palette,
                tick,
                animation_seconds: f64::from(tick) / f64::from(config.fps) * 4.0,
            };
            assert_eq!(
                mounted.render(&ctx),
                expected.render(
                    &ctx,
                    Duration::from_secs_f64(f64::from(tick) / f64::from(config.fps))
                )
            );
        }
        mounted.shutdown(false).unwrap();
    }
}
