//! Generation-scoped, typed operations. The client can name a stored
//! definition, never supply an invocation or an observation.
use super::{Action, ControlError, SampleBatch, api::FieldKey};
use crate::{
    meter::{FieldProvider, MetricSet},
    setup::Metric,
};
use serde::{Deserialize, Serialize};

pub const FEATURE: &str = "command-sources-v1";
pub const READINGS: &str = "studio-readings-v2";
pub const FIXTURES: &str = "command-fixtures-v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Purpose {
    Test,
    Live,
}

#[derive(Debug, Serialize, Deserialize, clap::Subcommand)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Operation {
    /// Inspect safe metadata without starting a job.
    List,
    /// Inspect exactly what a single-use confirmation will authorize.
    Review {
        connection_id: String,
        purpose: Purpose,
    },
    /// Run one test or allow scheduled runs for this engine session.
    Confirm {
        ticket: String,
    },
    /// Inspect a one-shot result without renewing live demand.
    Result {
        job: String,
    },
    Cancel {
        job: String,
    },
    /// Request all fields and renew five seconds of preview demand.
    Read {
        connection_id: String,
    },
    /// Revoke one or all approvals and cancel outstanding work.
    Stop {
        connection_id: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub provider: FieldProvider,
    pub connection_id: String,
    pub field_id: String,
}
impl Key {
    pub fn field(&self) -> FieldKey {
        FieldKey {
            connection_id: self.connection_id.clone(),
            field_id: self.field_id.clone(),
        }
    }
}

pub fn validate_keys(metrics: &[Metric], fields: &[Key]) -> Result<MetricSet, &'static str> {
    let mut unique = std::collections::BTreeSet::new();
    if fields.len() + metrics.len() > 16
        || (fields.is_empty() && metrics.is_empty())
        || fields.iter().any(|k| {
            [&k.connection_id, &k.field_id]
                .iter()
                .any(|id| id.is_empty() || id.len() > 128 || id.chars().any(char::is_control))
                || !unique.insert(k)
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
    fields: &[Key],
) -> Result<SampleBatch, ControlError> {
    validate_keys(metrics, fields).map_err(|_| ControlError::Invalid)?;
    let reply = super::request(
        dir,
        Action::StudioReadingsV2 {
            generation: generation.into(),
            metrics: metrics.to_vec(),
            fields: fields.to_vec(),
        },
    )?;
    let batch = super::api::parse_readings(reply, generation, metrics)?;
    if fields.len() != batch.fields.len()
        || batch
            .fields
            .iter()
            .zip(fields)
            .any(|(r, k)| r.provider != Some(k.provider) || r.key != k.field())
    {
        return Err(ControlError::Invalid);
    }
    Ok(batch)
}
