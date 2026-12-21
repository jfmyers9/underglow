//! In-memory bindings for signal layers. Field identities and units never
//! enter the v1–v3 setup format or the system sample protocol.
use serde::{Deserialize, Serialize};

/// Provider identity is explicit even when two stores issue identical IDs.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldProvider {
    Api,
    Command,
}

use super::{
    Health, MetricSample, MetricSet, MetricSnapshot, Milli, NumericRange, UnavailableReason,
};
use crate::setup::{Metric, SetupDocument};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadingKey<'a> {
    System(Metric),
    Field {
        provider: FieldProvider,
        connection_id: &'a str,
        field_id: &'a str,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FieldSignal {
    pub provider: FieldProvider,
    pub id: String,
    pub name: String,
    pub connection_id: String,
    pub field_id: String,
    /// Display metadata only, up to 32 UTF-8 bytes. Empty means unitless.
    pub unit: String,
    pub range: NumericRange,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FieldSample {
    Ready(Milli),
    Warming,
    Stale,
    Unavailable(UnavailableReason),
}

/// One immutable publication. The provider supplies age at capture time.
/// The runtime extracts only requested fields and never retains the map.
#[derive(Clone, Debug)]
pub struct FieldBatch {
    pub sequence: u64,
    pub age: Duration,
    pub max_age: Duration,
    pub fields: Arc<BTreeMap<String, FieldSample>>,
}

#[derive(Clone, Copy, Debug)]
pub enum ReadingSample {
    System(MetricSample),
    Field(FieldSample),
}

impl ReadingSample {
    pub fn health(self) -> Health {
        match self {
            Self::System(sample) => sample.health(),
            Self::Field(FieldSample::Ready(_)) => Health::Ready,
            Self::Field(FieldSample::Warming) => Health::Warming,
            Self::Field(FieldSample::Stale) => Health::Stale,
            Self::Field(FieldSample::Unavailable(_)) => Health::Unavailable,
        }
    }

    /// Raw thousandths of the displayed unit, independent of any meter range.
    pub fn value_milli(self) -> Option<Milli> {
        match self {
            Self::System(sample) => sample.value_bp().map(Milli::from_basis_points),
            Self::Field(FieldSample::Ready(value)) => Some(value),
            Self::Field(_) => None,
        }
    }
}

#[derive(Clone, Copy)]
enum Slot {
    System(Metric),
    Field { connection: usize, field: usize },
    Disabled,
}

#[derive(Clone, Copy)]
pub(crate) struct SignalSlot(usize);

pub(super) struct Binding {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) provider: Option<FieldProvider>,
    pub(super) unit: Option<String>,
    pub(super) min: i64,
    pub(super) max: i64,
    slot: Slot,
    preview: Option<ReadingSample>,
}

impl Binding {
    fn set_preview(&mut self, sample: Option<ReadingSample>) {
        self.preview = match (self.slot, sample) {
            (Slot::Field { .. }, Some(ReadingSample::Field(_)))
            | (Slot::System(_), Some(ReadingSample::System(_))) => sample,
            _ => None,
        };
    }

    pub(super) fn sample(&self, readings: &Readings) -> ReadingSample {
        self.preview.unwrap_or_else(|| self.live_sample(readings))
    }

    fn live_sample(&self, readings: &Readings) -> ReadingSample {
        match self.slot {
            Slot::System(metric) => ReadingSample::System(readings.system.get(metric).sample),
            Slot::Field { connection, field } => {
                let group = &readings.connections[connection];
                let sample = group.fields[field].sample;
                ReadingSample::Field(
                    if group.age >= group.max_age && matches!(sample, FieldSample::Ready(_)) {
                        FieldSample::Stale
                    } else {
                        sample
                    },
                )
            }
            Slot::Disabled => ReadingSample::Field(MISSING),
        }
    }
}

#[derive(Default)]
pub(crate) struct Readings {
    system: MetricSnapshot,
    bindings: Vec<Binding>,
    connections: Vec<Connection>,
}

struct Connection {
    provider: FieldProvider,
    id: String,
    sequence: Option<u64>,
    age: Duration,
    max_age: Duration,
    fields: Vec<Field>,
}

struct Field {
    id: String,
    sample: FieldSample,
}

const MISSING: FieldSample = FieldSample::Unavailable(UnavailableReason::MissingField);

impl Readings {
    /// The document validator bounds the combined signal count. Resolve names
    /// only during compilation. Layers subsequently index the slots directly.
    pub fn bind(
        &mut self,
        id: &str,
        metrics: &mut MetricSet,
        document: &SetupDocument,
        fields: &[FieldSignal],
    ) -> SignalSlot {
        if let Some(i) = self.bindings.iter().position(|b| b.id == id) {
            return SignalSlot(i);
        }
        // A disabled layer may appear before another consumer of this signal.
        let enabled = document.requires_signal(id);
        let (key, name, unit, min, max) =
            if let Some(s) = document.signals.iter().find(|s| s.id == id) {
                (
                    ReadingKey::System(s.metric),
                    &s.name,
                    None,
                    i64::from(s.min_bp),
                    i64::from(s.max_bp),
                )
            } else {
                let s = document
                    .field_signals
                    .iter()
                    .chain(fields)
                    .find(|s| s.id == id)
                    .expect("validated field signal");
                (
                    ReadingKey::Field {
                        provider: s.provider,
                        connection_id: &s.connection_id,
                        field_id: &s.field_id,
                    },
                    &s.name,
                    Some(s.unit.clone()),
                    s.range.min.get(),
                    s.range.max.get(),
                )
            };
        let slot = match key {
            ReadingKey::System(metric) => {
                if enabled {
                    metrics.insert(metric);
                }
                Slot::System(metric)
            }
            ReadingKey::Field {
                provider,
                connection_id,
                field_id,
            } if enabled => self.field_slot(provider, connection_id, field_id),
            ReadingKey::Field { .. } => Slot::Disabled,
        };
        self.bindings.push(Binding {
            provider: match key {
                ReadingKey::Field { provider, .. } => Some(provider),
                ReadingKey::System(_) => None,
            },
            id: id.into(),
            name: name.clone(),
            unit,
            min,
            max,
            slot,
            preview: None,
        });
        SignalSlot(self.bindings.len() - 1)
    }

    pub fn set_preview(&mut self, mut lookup: impl FnMut(&str) -> Option<ReadingSample>) {
        for binding in &mut self.bindings {
            binding.set_preview(lookup(&binding.id));
        }
    }

    pub fn samples(&self, slot: SignalSlot) -> (ReadingSample, Option<ReadingSample>) {
        let binding = &self.bindings[slot.0];
        (binding.live_sample(self), binding.preview)
    }

    pub fn is_ready(&self, slot: SignalSlot) -> bool {
        self.bindings[slot.0].sample(self).health() == Health::Ready
    }

    pub fn reading(&self, slot: SignalSlot) -> super::SignalReading<'_> {
        let binding = &self.bindings[slot.0];
        super::SignalReading::new(binding, binding.sample(self))
    }

    pub fn publication(&self, provider: FieldProvider, id: &str) -> Option<(u64, Duration)> {
        let group = self
            .connections
            .iter()
            .find(|g| g.provider == provider && g.id == id)?;
        Some((group.sequence?, group.age))
    }

    fn field_slot(&mut self, provider: FieldProvider, connection_id: &str, field_id: &str) -> Slot {
        let connection = self
            .connections
            .iter()
            .position(|c| c.provider == provider && c.id == connection_id)
            .unwrap_or_else(|| {
                self.connections.push(Connection {
                    id: connection_id.into(),
                    provider,
                    sequence: None,
                    age: Duration::ZERO,
                    max_age: Duration::ZERO,
                    fields: vec![],
                });
                self.connections.len() - 1
            });
        let fields = &mut self.connections[connection].fields;
        let field = fields
            .iter()
            .position(|f| f.id == field_id)
            .unwrap_or_else(|| {
                fields.push(Field {
                    id: field_id.into(),
                    sample: MISSING,
                });
                fields.len() - 1
            });
        Slot::Field { connection, field }
    }

    pub fn capture(
        &mut self,
        system: MetricSnapshot,
        mut read: impl FnMut(FieldProvider, &str) -> Option<FieldBatch>,
    ) {
        self.system = system;
        for group in &mut self.connections {
            let batch = read(group.provider, &group.id);
            group.sequence = batch.as_ref().map(|b| b.sequence);
            group.age = batch.as_ref().map_or(Duration::ZERO, |b| b.age);
            group.max_age = batch.as_ref().map_or(Duration::ZERO, |b| b.max_age);
            for field in &mut group.fields {
                field.sample = batch
                    .as_ref()
                    .and_then(|b| b.fields.get(&field.id))
                    .copied()
                    .unwrap_or(MISSING);
            }
        }
    }

    pub fn advance(&mut self, elapsed: Duration) {
        self.system.advance(elapsed);
        for group in &mut self.connections {
            group.age = group.age.saturating_add(elapsed);
        }
    }

    pub fn retain_from(&mut self, previous: &Self, old: MetricSet, new: MetricSet) {
        self.system = previous.system.retained(old, new);
        for group in &mut self.connections {
            if let Some(prior) = previous
                .connections
                .iter()
                .find(|c| c.provider == group.provider && c.id == group.id)
            {
                group.sequence = prior.sequence;
                group.age = prior.age;
                group.max_age = prior.max_age;
                for field in &mut group.fields {
                    field.sample = prior
                        .fields
                        .iter()
                        .find(|f| f.id == field.id)
                        .map_or(MISSING, |f| f.sample);
                }
            }
        }
    }
}
