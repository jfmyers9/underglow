//! Portable group copies. Only typed inputs cross setup boundaries.
use crate::{
    layer_groups::{LayerGroup, edit::reidentify},
    meter::{FieldProvider, FieldSignal, Milli, NumericRange},
    setup::{
        Activation, LAYER_GROUPS_SCHEMA_VERSION, Layer, MAX_DOCUMENT_BYTES, MAX_LAYERS,
        MAX_SIGNALS, Metric, Renderer, SetupDocument, SignalDefinition, SignalSource, Target,
        label, token,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_ITEMS: usize = 64;
pub const MAX_BYTES: usize = 768 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub group: LayerGroup,
    pub layers: Vec<Layer>,
    pub slots: Vec<Slot>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    pub id: String,
    pub name: String,
    pub input: Input,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Input {
    System {
        metric: Metric,
        min_bp: u16,
        max_bp: u16,
    },
    Field {
        provider: FieldProvider,
        unit: String,
        min_milli: i64,
        max_milli: i64,
    },
}

impl From<&SignalDefinition> for Input {
    fn from(s: &SignalDefinition) -> Self {
        Self::System {
            metric: s.metric,
            min_bp: s.min_bp,
            max_bp: s.max_bp,
        }
    }
}
impl From<&FieldSignal> for Input {
    fn from(s: &FieldSignal) -> Self {
        Self::Field {
            provider: s.provider,
            unit: s.unit.clone(),
            min_milli: s.range.min().get(),
            max_milli: s.range.max().get(),
        }
    }
}

impl Slot {
    pub fn candidates(&self, doc: &SetupDocument) -> Vec<String> {
        doc.signals
            .iter()
            .filter(|s| Input::from(*s) == self.input)
            .map(|s| s.id.clone())
            .chain(
                doc.field_signals
                    .iter()
                    .filter(|s| Input::from(*s) == self.input)
                    .map(|s| s.id.clone()),
            )
            .collect()
    }

    fn define(&self, doc: &mut SetupDocument, id: String, name: String) -> Result<(), String> {
        match &self.input {
            Input::System {
                metric,
                min_bp,
                max_bp,
            } => doc.signals.push(SignalDefinition {
                id,
                name,
                metric: *metric,
                min_bp: *min_bp,
                max_bp: *max_bp,
                source: SignalSource::System,
            }),
            // Placeholders exist only in the isolated validation document.
            Input::Field {
                provider,
                unit,
                min_milli,
                max_milli,
            } => doc.field_signals.push(FieldSignal {
                provider: *provider,
                connection_id: "validation".into(),
                field_id: id.clone(),
                id,
                name,
                unit: unit.clone(),
                range: NumericRange::new(Milli::new(*min_milli)?, Milli::new(*max_milli)?)?,
            }),
        }
        Ok(())
    }

    /// The built-in starter uses the same matching and allocation rules as saved copies.
    pub fn resolve_system(
        doc: &mut SetupDocument,
        signal: SignalDefinition,
        choice: Option<&str>,
    ) -> Result<String, String> {
        let input = Input::from(&signal);
        let slot = Self {
            id: signal.id,
            name: signal.name,
            input,
        };
        let candidates = slot.candidates(doc);
        slot.resolve(doc, &candidates, choice)
    }

    fn resolve(
        &self,
        doc: &mut SetupDocument,
        candidates: &[String],
        choice: Option<&str>,
    ) -> Result<String, String> {
        if let Some(id) = choice {
            return candidates
                .iter()
                .find(|s| s.as_str() == id)
                .cloned()
                .ok_or_else(|| format!("Choose a compatible signal for {}.", self.name));
        }
        if matches!(self.input, Input::Field { .. }) || candidates.len() > 1 {
            return Err(format!("Choose which signal to use for {}.", self.name));
        }
        if let Some(id) = candidates.first() {
            return Ok(id.clone());
        }
        if doc.signals.len() + doc.field_signals.len() >= MAX_SIGNALS {
            return Err("This would exceed the 16-signal limit.".into());
        }
        let id = (1..)
            .map(|i| format!("signal-{i}"))
            .find(|id| {
                !doc.signals.iter().any(|s| s.id == *id)
                    && !doc.field_signals.iter().any(|s| s.id == *id)
            })
            .unwrap();
        let mut name = self.name.clone();
        let mut n = 2;
        while doc.signals.iter().any(|s| s.name == name)
            || doc.field_signals.iter().any(|s| s.name == name)
        {
            let suffix = format!(" {n}");
            name = self.name.clone();
            while name.len() + suffix.len() > 128 {
                name.pop();
            }
            name.push_str(&suffix);
            n += 1;
        }
        self.define(doc, id.clone(), name)?;
        Ok(id)
    }
}

fn empty() -> SetupDocument {
    SetupDocument {
        schema_version: LAYER_GROUPS_SCHEMA_VERSION,
        revision: 0,
        id: "preset".into(),
        name: "Visualization".into(),
        signals: vec![],
        field_signals: vec![],
        layers: vec![],
        layer_groups: vec![],
        groups: Default::default(),
    }
}

fn remap(
    group: &mut LayerGroup,
    layers: &mut [Layer],
    bindings: &BTreeMap<String, String>,
) -> Result<(), String> {
    let bind = |id: &mut String| -> Result<(), String> {
        *id = bindings
            .get(id)
            .ok_or("Missing visualization input.")?
            .clone();
        Ok(())
    };
    for layer in layers {
        match &mut layer.renderer {
            Renderer::GradientMeter { signal_id, .. }
            | Renderer::ColorScale { signal_id, .. }
            | Renderer::ThresholdIndicator { signal_id, .. }
            | Renderer::SignalPulse { signal_id, .. } => bind(signal_id)?,
            _ => return Err("Only signal layers can be saved.".into()),
        }
        if let Some(rule) = &mut layer.show_when {
            for row in &mut rule.conditions {
                bind(&mut row.signal_id)?;
            }
        }
    }
    if let LayerGroup::Custom { parameters, .. } = group {
        for p in parameters {
            bind(&mut p.signal_id)?;
        }
    }
    Ok(())
}

impl Item {
    pub fn fresh_id() -> Result<String, String> {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).map_err(|_| "Could not allocate a visualization ID.")?;
        Ok(format!("visualization-{:032x}", u128::from_be_bytes(bytes)))
    }

    pub fn capture(
        doc: &SetupDocument,
        group_id: &str,
        id: String,
        name: String,
    ) -> Result<Self, String> {
        doc.validate()?;
        let mut group = doc
            .layer_groups
            .iter()
            .find(|g| g.id() == group_id)
            .ok_or("Select a group to save.")?
            .clone();
        let members = group.member_ids();
        let mut layers: Vec<_> = doc
            .layers
            .iter()
            .filter(|l| members.contains(&l.id.as_str()))
            .cloned()
            .collect();
        let mut slots = vec![];
        let mut bindings = BTreeMap::new();
        for key in layers.iter().flat_map(Layer::signal_ids) {
            if bindings.contains_key(key) {
                continue;
            }
            let (name, input) = if let Some(s) = doc.signals.iter().find(|s| s.id == key) {
                (s.name.clone(), Input::from(s))
            } else {
                let s = doc
                    .field_signals
                    .iter()
                    .find(|s| s.id == key)
                    .ok_or("Unknown field.")?;
                (s.name.clone(), Input::from(s))
            };
            let local = format!("input-{}", slots.len() + 1);
            bindings.insert(key.to_owned(), local.clone());
            slots.push(Slot {
                id: local,
                name,
                input,
            });
        }
        let title = group.name().to_owned();
        reidentify(&empty(), &mut group, &mut layers, title);
        remap(&mut group, &mut layers, &bindings)?;
        let item = Self {
            id,
            name,
            group,
            layers,
            slots,
        };
        item.validate()?;
        Ok(item)
    }

    pub fn validate(&self) -> Result<(), String> {
        if !token(&self.id) || !label(&self.name) || self.name.trim() != self.name {
            return Err(
                "Enter a visualization name up to 128 bytes without control characters.".into(),
            );
        }
        if self.layers.len() > MAX_LAYERS
            || self.slots.len() > MAX_SIGNALS
            || serde_json::to_vec(self).map_err(|e| e.to_string())?.len() > MAX_DOCUMENT_BYTES
        {
            return Err("Visualization exceeds the size limit.".into());
        }
        if let Some(layer) = self
            .layers
            .iter()
            .find(|l| !matches!(l.activation, Activation::Always {}))
        {
            return Err(format!(
                "{} uses external activation. Only always-active layers can be saved as a visualization.",
                layer.name
            ));
        }
        let mut doc = empty();
        let used: BTreeSet<_> = self.layers.iter().flat_map(Layer::signal_ids).collect();
        for slot in &self.slots {
            if !used.contains(slot.id.as_str()) {
                return Err("Unused visualization input.".into());
            }
            slot.define(&mut doc, slot.id.clone(), slot.name.clone())?;
        }
        if self.group.member_ids().len() != self.layers.len() {
            return Err("Save exactly one group and its members.".into());
        }
        doc.layers = self.layers.clone();
        doc.layer_groups.push(self.group.clone());
        doc.validate()
    }

    /// Return a complete candidate or leave the caller's draft unchanged.
    pub fn insert(
        &self,
        original: &SetupDocument,
        choices: &BTreeMap<String, String>,
        target: Option<&Target>,
    ) -> Result<SetupDocument, String> {
        self.validate()?;
        if original.layers.len() + self.layers.len() > MAX_LAYERS {
            return Err("This would exceed 64 layers.".into());
        }
        if choices
            .keys()
            .any(|key| !self.slots.iter().any(|s| s.id == *key))
        {
            return Err("Unknown visualization input.".into());
        }
        let mut doc = original.clone();
        let mut bindings = BTreeMap::new();
        // Resolve against the original, never a signal just created for another slot.
        for slot in &self.slots {
            let id = slot.resolve(
                &mut doc,
                &slot.candidates(original),
                choices.get(&slot.id).map(String::as_str),
            )?;
            bindings.insert(slot.id.clone(), id);
        }
        let mut group = self.group.clone();
        let mut layers = self.layers.clone();
        reidentify(&doc, &mut group, &mut layers, self.name.clone());
        remap(&mut group, &mut layers, &bindings)?;
        if let Some(target) = target {
            for layer in &mut layers {
                layer.target = target.clone();
            }
        }
        doc.layers.extend(layers);
        doc.layer_groups.push(group);
        doc.schema_version = doc.minimum_schema_version();
        doc.validate()?;
        Ok(doc)
    }
}
