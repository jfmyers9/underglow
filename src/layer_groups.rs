//! Layer groups organize a contiguous part of the existing render stack.
//! The children own every render value, including linked condition operands.
pub mod edit;
pub mod thresholds;
use crate::{
    setup::{
        Activation, BlendMode, Layer, MAX_LAYERS, Metric, Renderer, SetupDocument, label, token,
    },
    signal_condition::{Condition, MatchMode, Operator},
};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeSet;

pub const MAX_LAYER_GROUPS: usize = MAX_LAYERS / 2;
pub const MAX_PARAMETERS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum LayerGroup {
    BatteryStatus {
        id: String,
        name: String,
        members: BatteryMembers,
    },
    Custom {
        id: String,
        name: String,
        members: Vec<String>,
        #[serde(
            default,
            skip_serializing_if = "Vec::is_empty",
            deserialize_with = "nonempty"
        )]
        parameters: Vec<LinkedParameter>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BatteryMembers {
    pub low: String,
    pub critical: String,
    pub charging: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkedParameter {
    pub id: String,
    pub name: String,
    pub signal_id: String,
    pub comparisons: Vec<ComparisonRef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComparisonRef {
    pub layer_id: String,
    pub op: Operator,
}

// Absent metadata preserves the exact legacy encoding. An explicit empty
// list must not disappear on reserialization or bypass the version check.
pub(crate) fn nonempty<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    de: D,
) -> Result<Vec<T>, D::Error> {
    let items = Vec::deserialize(de)?;
    if items.is_empty() {
        return Err(serde::de::Error::custom("omit empty layer group metadata"));
    }
    Ok(items)
}

impl LayerGroup {
    pub fn id(&self) -> &str {
        match self {
            Self::BatteryStatus { id, .. } | Self::Custom { id, .. } => id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::BatteryStatus { name, .. } | Self::Custom { name, .. } => name,
        }
    }

    /// Bottom to top. A role is identified by its ID even if renamed.
    pub fn member_ids(&self) -> Vec<&str> {
        match self {
            Self::BatteryStatus { members: m, .. } => vec![&m.low, &m.critical, &m.charging],
            Self::Custom { members, .. } => members.iter().map(String::as_str).collect(),
        }
    }
}

/// Called after ordinary layer validation, including unique IDs and valid
/// renderer/condition bindings. A forward-only scan enforces disjoint blocks.
pub(crate) fn validate(doc: &SetupDocument) -> Result<(), String> {
    if doc.layer_groups.len() > MAX_LAYER_GROUPS {
        return Err(format!("at most {MAX_LAYER_GROUPS} layer groups"));
    }
    let mut ids = BTreeSet::new();
    let mut remaining = doc.layers.as_slice();
    for group in &doc.layer_groups {
        if !token(group.id()) || !label(group.name()) || !ids.insert(group.id()) {
            return Err("layer groups require unique bounded IDs and display names".into());
        }
        let members = group.member_ids();
        if !(2..=MAX_LAYERS).contains(&members.len()) {
            return Err(format!(
                "layer group {} requires 2 to {MAX_LAYERS} members",
                group.id()
            ));
        }
        let block = remaining
            .iter()
            .position(|layer| layer.id == members[0])
            .map(|start| &remaining[start..])
            .ok_or_else(|| {
                format!(
                    "layer group {}: unknown, overlapping or out-of-order member",
                    group.id()
                )
            })?;
        let Some(layers) = block.get(..members.len()) else {
            return Err(format!(
                "layer group {} extends beyond the stack",
                group.id()
            ));
        };
        if layers
            .iter()
            .zip(&members)
            .any(|(layer, id)| layer.id != *id || layer.renderer.signal_id().is_none())
        {
            return Err(format!(
                "layer group {} requires adjacent signal layers in stack order",
                group.id()
            ));
        }
        match group {
            LayerGroup::Custom { parameters, .. } => {
                validate_parameters(layers, parameters).map_err(String::from)
            }
            LayerGroup::BatteryStatus { .. } => validate_battery(doc, layers),
        }
        .map_err(|reason| format!("layer group {}: {reason}", group.id()))?;
        remaining = &block[layers.len()..];
    }
    Ok(())
}

fn rows(layer: &Layer) -> &[Condition] {
    layer
        .show_when
        .as_ref()
        .map_or(&[], |rule| &rule.conditions)
}

/// Row order is editable. A link must resolve to exactly one numeric row.
fn operand(layer: &Layer, signal: &str, op: Operator) -> Result<i64, &'static str> {
    resolve(rows(layer), signal, op).map(|(_, value)| value)
}

fn resolve(rows: &[Condition], signal: &str, op: Operator) -> Result<(usize, i64), &'static str> {
    let mut matching = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.signal_id == signal && r.comparison.parts().0 == op);
    let value = matching
        .next()
        .and_then(|(index, r)| r.comparison.parts().1.map(|n| (index, n)))
        .ok_or("missing numeric comparison")?;
    if matching.next().is_some() {
        return Err("ambiguous numeric comparison");
    }
    Ok(value)
}

fn validate_parameters(
    layers: &[Layer],
    parameters: &[LinkedParameter],
) -> Result<(), &'static str> {
    if parameters.len() > MAX_PARAMETERS {
        return Err("at most eight shared parameters per group");
    }
    let mut ids = BTreeSet::new();
    let mut linked = BTreeSet::new();
    for parameter in parameters {
        if !token(&parameter.id) || !label(&parameter.name) || !ids.insert(&parameter.id) {
            return Err("parameters require unique bounded IDs and display names");
        }
        if !(2..=64).contains(&parameter.comparisons.len()) {
            return Err("parameters require two to 64 comparisons");
        }
        let mut common = None;
        for link in &parameter.comparisons {
            let layer = layers
                .iter()
                .find(|l| l.id == link.layer_id)
                .ok_or("comparison must refer to a group member")?;
            if !linked.insert((&link.layer_id, &parameter.signal_id, link.op)) {
                return Err("comparison already linked");
            }
            let value = operand(layer, &parameter.signal_id, link.op)?;
            if common
                .replace(value)
                .is_some_and(|previous| previous != value)
            {
                return Err("linked comparisons must have equal values");
            }
        }
    }
    Ok(())
}

fn warning_signal(layer: &Layer) -> Result<&str, &'static str> {
    if let Renderer::ColorScale { signal_id, stops } = &layer.renderer
        && let [first, last] = stops.stops()
        && first.value_milli == 0
        && last.value_milli == 100_000
        && first.color == last.color
    {
        return Ok(signal_id);
    }
    Err("battery warnings require a constant two-stop scale spanning 0 to 100%")
}

fn validate_battery(doc: &SetupDocument, layers: &[Layer]) -> Result<(), String> {
    let [low, critical, charging] = layers else {
        return Err("expected three Battery status members".into());
    };
    for layer in layers {
        if layer.target != low.target
            || layer.activation != Activation::default()
            || layer.blend != BlendMode::Normal
            || layer.opacity != 255
            || layer.brightness != 255
        {
            return Err(
                "Battery status requires a shared target, always activation and full normal output"
                    .into(),
            );
        }
        if !layer
            .show_when
            .as_ref()
            .is_some_and(|g| g.mode == MatchMode::All)
        {
            return Err("Battery status requires All conditions".into());
        }
    }
    let Renderer::SignalPulse {
        signal_id: level, ..
    } = &charging.renderer
    else {
        return Err("charging requires a signal pulse".into());
    };
    if warning_signal(low)? != level || warning_signal(critical)? != level {
        return Err("all Battery status renderers must use the same level".into());
    }
    let [on] = rows(charging) else {
        return Err("expected a single charging condition".into());
    };
    let full_range = |id: &str, metric| {
        doc.signals
            .iter()
            .any(|s| s.id == id && s.metric == metric && s.min_bp == 0 && s.max_bp == 10_000)
    };
    if !full_range(level, Metric::BatteryLevel)
        || !full_range(&on.signal_id, Metric::BatteryCharging)
    {
        return Err("Battery status requires full-range battery level and charging signals".into());
    }
    let off = |layer: &Layer| {
        rows(layer)
            .iter()
            .any(|row| row.signal_id == on.signal_id && row.comparison.parts().0 == Operator::IsOff)
    };
    if on.comparison.parts().0 != Operator::IsOn
        || !off(low)
        || !off(critical)
        || rows(low).len() != 3
        || rows(critical).len() != 2
    {
        return Err("expected charging on for the pulse and off for both warnings".into());
    }
    let boundary = operand(critical, level, Operator::Lt)?;
    let warning = operand(low, level, Operator::Lt)?;
    let lower = operand(low, level, Operator::Gte)?;
    if boundary != lower {
        return Err(format!(
            "{} ends at {}%, but {} starts at {}%. Make the two limits match first.",
            critical.name,
            boundary as f64 / 1000.,
            low.name,
            lower as f64 / 1000.
        ));
    }
    if boundary <= 0 || boundary >= warning {
        return Err("battery cutoffs must agree and satisfy 0 < critical < warning <= 100%".into());
    }
    Ok(())
}
