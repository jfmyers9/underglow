//! Studio edits are applied to a candidate document. The engine owns RGB math
//! and validates the complete candidate before it can enter the undo history.
use super::*;
use underglow::color_scale::{ColorStop, TemperatureUnit};

#[derive(Serialize, Deserialize, Clone)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum LayerTarget {
    Whole,
    Selection { keys: Vec<String> },
}

impl LayerTarget {
    pub(super) fn target(&self) -> Target {
        match self {
            Self::Whole => Target::Whole {},
            Self::Selection { keys } => Target::Selection {
                keys: keys.clone(),
                zones: vec![],
                groups: vec![],
            },
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    SignalPulse,
    ThresholdIndicator,
    GradientMeter,
    ColorScale,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub(super) enum Visualization {
    SignalPulse {
        signal: String,
        pulse: SignalPulse,
    },
    ThresholdIndicator {
        signal: String,
        threshold: Threshold,
    },
    GradientMeter {
        signal: String,
        colors: Stops,
    },
    ColorScale {
        signal: String,
        stops: ColorScale,
    },
}

// Only expose targets the editor can round-trip without dropping selectors.
pub(super) fn simple_solid(layer: &Layer) -> Option<[u8; 3]> {
    let Renderer::Solid { color } = layer.renderer else {
        return None;
    };
    if !layer.variants.is_empty()
        || layer.show_when.is_some()
        || !matches!(layer.activation, underglow::setup::Activation::Always {})
        || !matches!(&layer.target, Target::Selection { zones, groups, .. } if zones.is_empty() && groups.is_empty())
    {
        return None;
    }
    Some(color)
}

impl From<&Layer> for LayerView {
    fn from(layer: &Layer) -> Self {
        let visualization = match &layer.renderer {
            Renderer::SignalPulse { signal_id, pulse } => Some(Visualization::SignalPulse {
                signal: signal_id.clone(),
                pulse: *pulse,
            }),
            Renderer::ThresholdIndicator {
                signal_id,
                threshold,
            } => Some(Visualization::ThresholdIndicator {
                signal: signal_id.clone(),
                threshold: threshold.clone(),
            }),
            Renderer::GradientMeter { signal_id, colors } => Some(Visualization::GradientMeter {
                signal: signal_id.clone(),
                colors: *colors,
            }),
            Renderer::ColorScale { signal_id, stops } => Some(Visualization::ColorScale {
                signal: signal_id.clone(),
                stops: stops.clone(),
            }),
            _ => None,
        };
        let solid = simple_solid(layer);
        let target = (solid.is_some() || visualization.is_some()).then(|| match &layer.target {
            Target::Whole {} => LayerTarget::Whole,
            Target::Selection { keys, .. } => LayerTarget::Selection { keys: keys.clone() },
        });
        Self {
            show_when: layer.show_when.clone(),
            external_activation: (visualization.is_some()
                && !matches!(layer.activation, underglow::setup::Activation::Always {}))
            .then(|| layer.activation.clone()),
            id: layer.id.clone(),
            name: layer.name.clone(),
            enabled: layer.enabled,
            brightness: layer.brightness,
            opaque: layer.opacity == 255 && layer.blend == underglow::compositor::BlendMode::Normal,
            solid,
            visualization,
            target,
        }
    }
}

/// Convert the signal domain to displayed thousandths exactly once.
fn domain<'a>(doc: &'a SetupDocument, id: &str) -> Result<(&'a str, i64, i64), String> {
    if let Some(s) = doc.signals.iter().find(|s| s.id == id) {
        return Ok((&s.name, i64::from(s.min_bp) * 10, i64::from(s.max_bp) * 10));
    }
    let s = doc
        .field_signals
        .iter()
        .find(|s| s.id == id)
        .ok_or("Signal no longer exists.")?;
    Ok((&s.name, s.range.min().get(), s.range.max().get()))
}

pub(super) fn unit<'a>(doc: &'a SetupDocument, id: &str) -> &'a str {
    if let Some(s) = doc.signals.iter().find(|s| s.id == id) {
        return if s.metric == Metric::BatteryCharging {
            "charging"
        } else {
            "%"
        };
    }
    doc.field_signals
        .iter()
        .find(|s| s.id == id)
        .map_or("", |s| &s.unit)
}

fn ramp(min: i64, max: i64, colors: Stops, keep_middle: bool) -> Result<ColorScale, String> {
    let mut stops = vec![ColorStop {
        value_milli: min,
        color: colors[0],
    }];
    if keep_middle && max - min > 1 {
        stops.push(ColorStop {
            value_milli: min + (max - min) / 2,
            color: colors[1],
        });
    }
    stops.push(ColorStop {
        value_milli: max,
        color: colors[2],
    });
    Ok(ColorScale::new(&stops)?)
}

fn defaults(min: i64, max: i64) -> Result<ColorScale, String> {
    ramp(
        min,
        max,
        [[45, 212, 191], [250, 189, 62], [246, 79, 97]],
        false,
    )
}

/// Use the same rounding as the rendered frame, even across zero or an odd interval.
pub(super) fn insert_stop(layer: &mut Layer, after: usize) -> Result<(), String> {
    let Renderer::ColorScale { stops, .. } = &mut layer.renderer else {
        return Err("Choose a color scale.".into());
    };
    let mut values = stops.stops().to_vec();
    let pair = values
        .windows(2)
        .nth(after)
        .ok_or("Select an interval between stops.")?;
    let gap = pair[1].value_milli - pair[0].value_milli;
    if gap < 2 {
        return Err("There is no room between those stops.".into());
    }
    let value_milli = pair[0].value_milli + gap / 2;
    let rgb = stops.resolve(Milli::new(value_milli)?);
    values.insert(
        after + 1,
        ColorStop {
            value_milli,
            color: [rgb.red, rgb.green, rgb.blue],
        },
    );
    *stops = ColorScale::new(&values)?;
    Ok(())
}

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum StopPolicy {
    Keep,
    Reset,
}

pub(super) fn review_units(
    doc: &mut SetupDocument,
    id: &str,
    previous: &str,
    policy: Option<StopPolicy>,
) -> Result<(), String> {
    if unit(doc, id) == previous {
        return Ok(());
    }
    let (_, min, max) = domain(doc, id)?;
    for layer in &mut doc.layers {
        if policy.is_none()
            && layer
                .show_when
                .as_ref()
                .is_some_and(|group| group.conditions.iter().any(|row| row.signal_id == id))
        {
            return Err("Review linked conditions before changing units.".into());
        }
        if let Renderer::ThresholdIndicator {
            signal_id,
            threshold,
        } = &mut layer.renderer
            && signal_id == id
        {
            match policy {
                None => return Err("Review linked thresholds before changing units.".into()),
                Some(StopPolicy::Keep) => (),
                Some(StopPolicy::Reset) => *threshold = threshold_defaults(min, max),
            }
        }
        if let Renderer::ColorScale { signal_id, stops } = &mut layer.renderer
            && signal_id == id
        {
            match policy {
                None => {
                    return Err("Confirm the new unit for all linked color scales first.".into());
                }
                Some(StopPolicy::Keep) => (),
                Some(StopPolicy::Reset) => *stops = defaults(min, max)?,
            }
        }
    }
    Ok(())
}

fn threshold_defaults(min: i64, max: i64) -> Threshold {
    let span = max - min;
    let warning = min + span * 8 / 10;
    let critical = (min + span * 9 / 10).max(warning + 1);
    Threshold {
        bands: vec![
            ColorStop {
                value_milli: warning,
                color: [255, 170, 0],
            },
            ColorStop {
                value_milli: critical,
                color: [255, 35, 35],
            },
        ],
        idle_color: None,
        deadband_milli: 0,
    }
}

pub(super) fn add_threshold(
    doc: &mut SetupDocument,
    signal: &str,
    target: &LayerTarget,
) -> Result<(), String> {
    let (_, min, max) = domain(doc, signal)?;
    add_overlay(
        doc,
        signal,
        target,
        "threshold",
        "Threshold",
        Renderer::ThresholdIndicator {
            signal_id: signal.into(),
            threshold: threshold_defaults(min, max),
        },
    )
}

pub(super) fn add_pulse(
    doc: &mut SetupDocument,
    signal: &str,
    target: &LayerTarget,
) -> Result<(), String> {
    add_overlay(
        doc,
        signal,
        target,
        "pulse",
        "Signal pulse",
        Renderer::SignalPulse {
            signal_id: signal.into(),
            pulse: SignalPulse::default(),
        },
    )
}

fn add_overlay(
    doc: &mut SetupDocument,
    signal: &str,
    target: &LayerTarget,
    prefix: &str,
    label: &str,
    renderer: Renderer,
) -> Result<(), String> {
    let (name, _, _) = domain(doc, signal)?;
    let (id, index) = fresh(prefix, |id| doc.layers.iter().any(|l| l.id == id));
    let name = if doc.layers.iter().any(|l| l.name == name) {
        format!("{label} {index}")
    } else {
        name.to_owned()
    };
    doc.layers.push(Layer {
        id,
        name,
        enabled: true,
        brightness: 255,
        opacity: 255,
        blend: Default::default(),
        activation: Default::default(),
        transition: Default::default(),
        show_when: None,
        variants: vec![],
        target: target.target(),
        renderer,
    });
    Ok(())
}

pub(super) fn add_scale(
    doc: &mut SetupDocument,
    signal: &str,
    target: &LayerTarget,
    stops: Option<ColorScale>,
    temperature: bool,
) -> Result<(), String> {
    let (name, min, max) = domain(doc, signal)?;
    let (id, index) = fresh("scale", |id| doc.layers.iter().any(|l| l.id == id));
    let name = if doc.layers.iter().any(|l| l.name == name) {
        format!("Color scale {index}")
    } else {
        name.into()
    };
    let stops = match (stops, temperature) {
        (Some(stops), false) => stops,
        (None, false) => defaults(min, max)?,
        (None, true)
            if doc
                .field_signals
                .iter()
                .any(|s| s.id == signal && s.provider == FieldProvider::Api) =>
        {
            temperature_stops(unit(doc, signal))?
        }
        _ => return Err("Choose a temperature field or custom stops.".into()),
    };
    // Layers are composited bottom first. Leave existing meters on top.
    doc.layers.insert(
        0,
        Layer {
            id,
            name,
            enabled: true,
            brightness: 255,
            opacity: 255,
            blend: Default::default(),
            activation: Default::default(),
            transition: Default::default(),
            show_when: None,
            variants: vec![],
            target: target.target(),
            renderer: Renderer::ColorScale {
                signal_id: signal.into(),
                stops,
            },
        },
    );
    Ok(())
}

fn temperature_stops(unit: &str) -> Result<ColorScale, String> {
    Ok(ColorScale::temperature(match unit {
        "°C" => TemperatureUnit::Celsius,
        "°F" => TemperatureUnit::Fahrenheit,
        _ => return Err("Choose a temperature field in °C or °F.".into()),
    }))
}

pub(super) fn temperature_wash(
    connection: &str,
    field: &WeatherField,
) -> Result<SetupDocument, String> {
    let stops = temperature_stops(&field.unit)?;
    if let Some(value) = field.example {
        Milli::new(value)?;
    }
    let values = stops.stops();
    let mut doc = blank();
    doc.name = "Temperature wash".into();
    doc.field_signals.push(FieldSignal {
        id: "temperature".into(),
        name: "Temperature".into(),
        provider: FieldProvider::Api,
        field_id: field.field_id.clone(),
        connection_id: connection.into(),
        unit: field.unit.clone(),
        range: NumericRange::new(
            Milli::new(values[0].value_milli)?,
            Milli::new(values[values.len() - 1].value_milli)?,
        )?,
    });
    add_scale(
        &mut doc,
        "temperature",
        &LayerTarget::Whole,
        Some(stops),
        false,
    )?;
    doc.schema_version = doc.minimum_schema_version();
    Ok(doc)
}

pub(super) fn convert(
    doc: &mut SetupDocument,
    i: usize,
    kind: &Kind,
    target: Option<&LayerTarget>,
) -> Result<(), String> {
    let layer = &doc.layers[i];
    let signal_id = layer
        .renderer
        .signal_id()
        .ok_or("This layer is read-only.")?
        .to_owned();
    let (_, min, max) = domain(doc, &signal_id)?;
    let next_target = target.map_or_else(|| layer.target.clone(), LayerTarget::target);
    let renderer = match (&layer.renderer, kind) {
        (
            Renderer::GradientMeter { .. }
            | Renderer::ColorScale { .. }
            | Renderer::ThresholdIndicator { .. },
            Kind::SignalPulse,
        ) => Renderer::SignalPulse {
            signal_id,
            pulse: SignalPulse::default(),
        },
        (
            Renderer::GradientMeter { .. }
            | Renderer::ColorScale { .. }
            | Renderer::SignalPulse { .. },
            Kind::ThresholdIndicator,
        ) => Renderer::ThresholdIndicator {
            signal_id,
            threshold: threshold_defaults(min, max),
        },
        (Renderer::ThresholdIndicator { .. } | Renderer::SignalPulse { .. }, Kind::ColorScale) => {
            Renderer::ColorScale {
                signal_id,
                stops: defaults(min, max)?,
            }
        }
        (
            Renderer::ThresholdIndicator { .. } | Renderer::SignalPulse { .. },
            Kind::GradientMeter,
        ) => Renderer::GradientMeter {
            signal_id,
            colors: [[45, 212, 191], [250, 189, 62], [246, 79, 97]],
        },
        (Renderer::GradientMeter { colors, .. }, Kind::ColorScale) => Renderer::ColorScale {
            signal_id,
            stops: ramp(min, max, *colors, true)?,
        },
        (Renderer::ColorScale { stops, .. }, Kind::GradientMeter) => {
            if matches!(next_target, Target::Whole {}) {
                return Err(
                    "Choose named keys before converting the whole keyboard to a meter.".into(),
                );
            }
            let colors = [min, min + (max - min) / 2, max].map(|n| {
                let c = stops.resolve(Milli::new(n).expect("validated signal range"));
                [c.red, c.green, c.blue]
            });
            Renderer::GradientMeter { signal_id, colors }
        }
        _ => return Err("Choose a different visualization.".into()),
    };
    doc.layers[i].target = next_target;
    doc.layers[i].renderer = renderer;
    Ok(())
}

pub(super) fn bind(
    doc: &mut SetupDocument,
    i: usize,
    signal: &str,
    policy: Option<StopPolicy>,
) -> Result<(), String> {
    let (_, min, max) = domain(doc, signal)?;
    if let Renderer::ColorScale { signal_id, .. } | Renderer::ThresholdIndicator { signal_id, .. } =
        &doc.layers[i].renderer
        && unit(doc, signal_id) != unit(doc, signal)
        && policy.is_none()
    {
        return Err(
            "The signal unit changed. Confirm keeping the numeric stops or thresholds before relinking.".into(),
        );
    }
    if policy == Some(StopPolicy::Reset)
        && let Renderer::ColorScale { stops, .. } = &mut doc.layers[i].renderer
    {
        *stops = defaults(min, max)?;
    }
    if policy == Some(StopPolicy::Reset)
        && let Renderer::ThresholdIndicator { threshold, .. } = &mut doc.layers[i].renderer
    {
        *threshold = threshold_defaults(min, max);
    }
    match &mut doc.layers[i].renderer {
        Renderer::SignalPulse { signal_id, .. }
        | Renderer::ThresholdIndicator { signal_id, .. }
        | Renderer::ColorScale { signal_id, .. }
        | Renderer::GradientMeter { signal_id, .. } => *signal_id = signal.into(),
        _ => return Err("This layer is read-only.".into()),
    }
    Ok(())
}
