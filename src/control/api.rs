//! Public-only source operations. No method, headers, credentials, arbitrary
//! file paths, producer commands or caller-provided response data cross IPC.
use super::{Action, ControlError, Health, Metric, MetricSet, SampleBatch};
use serde::{Deserialize, Serialize};

pub const ACTIVATION: &str = "studio-api-activation-v1";
pub const READINGS: &str = "studio-readings-v1";

pub const FEATURE: &str = "api-sources-v1";
pub const FIXTURES: &str = "api-source-fixtures-v1";
pub const PAGE: usize = 100;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Form {
    pub name: String,
    pub endpoint: String,
    pub query: Vec<(String, String)>,
    pub interval_seconds: u64,
    pub weather: bool,
}
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Segment {
    Key { key: String },
    Index { index: usize },
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Session {
    pub editor: String,
    pub revision: u32,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ticket {
    pub session: Session,
    pub job: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Guard {
    pub id: String,
    pub revision: String,
    pub library_revision: String,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Command {
    List,
    Details {
        id: String,
    },
    TestStart {
        session: Session,
        form: Form,
        host: String,
    },
    TestResult {
        ticket: Ticket,
        page: usize,
    },
    TestCancel {
        ticket: Ticket,
    },
    Save {
        ticket: Ticket,
        store_revision: String,
        selected: Vec<usize>,
    },
    Enable {
        guard: Guard,
        host: String,
    },
    Configure {
        guard: Guard,
        name: String,
        interval_seconds: u64,
    },
    Disable {
        guard: Guard,
    },
    Delete {
        guard: Guard,
        store_revision: String,
    },
}

#[derive(Serialize, Deserialize)]
pub struct Summary {
    #[serde(default)]
    pub used_by_active: bool,
    pub id: String,
    pub name: String,
    pub host: String,
    pub revision: String,
    pub interval_seconds: u64,
    pub enabled: bool,
    pub field_count: usize,
    #[serde(default)]
    pub field_ids: Vec<String>,
    pub weather: bool,
    pub references: Vec<String>,
}
#[derive(Serialize, Deserialize)]
pub struct SavedField {
    pub id: String,
    pub path: Vec<Segment>,
    pub unit: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Node {
    pub path: Vec<Segment>,
    pub kind: String,
    pub milli: Option<i64>,
    pub rounded: bool,
    pub selectable: bool,
    pub unit: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Reply {
    List {
        sources: Vec<Summary>,
        store_revision: String,
        library_revision: String,
        saved: Option<String>,
    },
    Details {
        form: Form,
        fields: Vec<SavedField>,
        revision: String,
    },
    Started {
        ticket: Ticket,
    },
    Pending,
    Cancelled,
    Page {
        nodes: Vec<Node>,
        more: bool,
        truncated: bool,
        elapsed_ms: u64,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct FieldKey {
    pub connection_id: String,
    pub field_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FieldReading {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub weather: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<crate::meter::FieldProvider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_run_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hardware: bool,
    pub key: FieldKey,
    pub revision: String,
    pub sequence: String,
    pub age_ms: Option<u64>,
    pub max_age_ms: u64,
    pub health: Health,
    pub value_milli: Option<i64>,
    pub reason: Option<String>,
}

pub fn validate_keys(metrics: &[Metric], fields: &[FieldKey]) -> Result<MetricSet, &'static str> {
    let mut unique = std::collections::BTreeSet::new();
    if fields.is_empty()
        || fields.len() + metrics.len() > 16
        || fields.iter().any(|f| {
            [&f.connection_id, &f.field_id]
                .iter()
                .any(|id| id.is_empty() || id.len() > 128)
                || !unique.insert(f)
        })
    {
        return Err("Request up to 16 unique reading keys");
    }
    if metrics.is_empty() {
        Ok(MetricSet::default())
    } else {
        super::requested_metrics(metrics)
    }
}

pub fn readings(
    dir: &std::path::Path,
    generation: &str,
    metrics: &[Metric],
    fields: &[FieldKey],
) -> Result<SampleBatch, ControlError> {
    validate_keys(metrics, fields).map_err(|_| ControlError::Invalid)?;
    let reply = super::request(
        dir,
        Action::StudioReadings {
            generation: generation.into(),
            metrics: metrics.to_vec(),
            fields: fields.to_vec(),
        },
    )?;
    let batch = parse_readings(reply, generation, metrics)?;
    if batch.fields.len() != fields.len()
        || batch
            .fields
            .iter()
            .zip(fields)
            .any(|(r, k)| r.provider.is_some() || r.key != *k)
    {
        return Err(ControlError::Invalid);
    }
    Ok(batch)
}

pub(super) fn parse_readings(
    reply: serde_json::Value,
    generation: &str,
    metrics: &[Metric],
) -> Result<SampleBatch, ControlError> {
    if reply["ok"] != true || reply["status"]["schema_version"] != super::SCHEMA_VERSION {
        return Err(ControlError::Rejected);
    }
    let batch: SampleBatch = serde_json::from_value(reply)?;
    batch.validate(metrics)?;
    if batch.generation != generation {
        return Err(ControlError::Invalid);
    }
    for reading in &batch.fields {
        if reading.sequence.parse::<u64>().is_err()
            || reading.revision.parse::<u64>().is_err()
            || (reading.health == Health::Ready) != reading.value_milli.is_some()
            || reading.value_milli.is_some_and(|n| {
                crate::meter::Milli::new(n).is_err()
                    || reading.age_ms.is_none_or(|age| age >= reading.max_age_ms)
            })
        {
            return Err(ControlError::Invalid);
        }
    }
    Ok(batch)
}
