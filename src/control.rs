//! Schema-1 control protocol shared by the CLI, engine and desktop host.
use crate::connection_registry::ConnectionRegistry;
use crate::meter::{Health, MetricSet, MetricSnapshot, UnavailableReason};
use crate::setup::{Metric, SetupDocument};
use crate::setup_edits::LayerEdit;
use crate::setup_library::LibraryMutation;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub mod api;
pub mod command;
pub mod visualizations;
pub const SCHEMA_VERSION: u32 = 1;
pub const MAX_FRAME_BYTES: u64 = 1024 * 1024;

pub fn state_dir() -> Result<PathBuf, Box<dyn std::error::Error>> {
    // Compatibility identity, not product branding: changing this also changes
    // the hardware lease namespace and could allow an older engine to coexist.
    if let Some(path) = std::env::var_os("WOOTING_STATE_DIR") {
        return Ok(path.into());
    }
    let home = std::env::var_os("HOME").ok_or("HOME is not set; set WOOTING_STATE_DIR")?;
    if cfg!(target_os = "macos") {
        Ok(PathBuf::from(home).join("Library/Application Support/wooting-signals/runtime"))
    } else {
        Ok(std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(home).join(".local/state"))
            .join("wooting-signals"))
    }
}

#[derive(Serialize, Deserialize)]
pub struct Request {
    pub schema_version: u32,
    #[serde(flatten)]
    pub action: Action,
}
/// The legacy single-sample response is always a CpuObservation.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, clap::ValueEnum)]
pub enum StudioSampleMetric {
    #[value(name = "cpu.usage")]
    #[serde(rename = "cpu.usage")]
    CpuUsage,
}

pub const LAYER_GROUPS_FEATURE: &str = "studio-layer-groups-v1";
pub const SIGNAL_CONDITIONS_FEATURE: &str = "studio-signal-conditions-v1";
pub const SIGNAL_PULSE_FEATURE: &str = "studio-signal-pulse-v1";
pub const THRESHOLD_FEATURE: &str = "studio-threshold-indicator-v1";
pub const COLOR_SCALE_FEATURE: &str = "studio-color-scale-v1";
pub const SAMPLES_FEATURE: &str = "studio-samples-v1";
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub const LIVE_METRICS: &[Metric] = Metric::ALL;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub const LIVE_METRICS: &[Metric] = &[Metric::CpuUsage, Metric::MemoryUsage];

/// Validate the entire request before renewing demand for any provider.
pub fn requested_metrics(metrics: &[Metric]) -> Result<MetricSet, &'static str> {
    if metrics.is_empty() || metrics.len() > Metric::ALL.len() {
        return Err("request one to four metrics");
    }
    let mut required = MetricSet::default();
    for &metric in metrics {
        if required.contains(metric) {
            return Err("duplicate metric");
        }
        if !LIVE_METRICS.contains(&metric) {
            return Err("unsupported live metric");
        }
        required.insert(metric);
    }
    Ok(required)
}

fn parse_metrics<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Vec<Metric>, D::Error> {
    let metrics = Vec::<Metric>::deserialize(input)?;
    requested_metrics(&metrics).map_err(serde::de::Error::custom)?;
    Ok(metrics)
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Action {
    Visualizations {
        generation: String,
        command: visualizations::Operation,
    },
    CommandSources {
        generation: String,
        command: command::Operation,
    },
    StudioReadingsV2 {
        generation: String,
        metrics: Vec<Metric>,
        fields: Vec<command::Key>,
        /// The editor can display a cached command value without renewing its lease.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        observe_commands: bool,
    },
    Api {
        generation: String,
        command: Box<api::Command>,
    },
    Status,
    StudioInfo,
    StudioSave {
        expected: StudioBase,
        mode: SaveMode,
        document: SetupDocument,
    },
    StudioPause {
        expected: StudioBase,
    },
    StudioResume {
        expected: StudioBase,
    },
    StudioSample {
        metric: StudioSampleMetric,
    },
    StudioSamples {
        #[serde(deserialize_with = "parse_metrics")]
        metrics: Vec<Metric>,
    },
    StudioReadings {
        generation: String,
        metrics: Vec<Metric>,
        fields: Vec<api::FieldKey>,
    },
    LibraryList,
    LibraryGet {
        id: String,
    },
    LibraryUpdate {
        expected_revision: u64,
        mutation: LibraryMutation,
    },
    ConnectionsShow,
    ConnectionsReplace {
        expected_revision: u64,
        registry: ConnectionRegistry,
    },
    SetupShow,
    SetupEdit {
        expected_revision: u64,
        edits: Vec<LayerEdit>,
    },
    SetupReplace {
        expected_revision: u64,
        document: SetupDocument,
    },
    Diagnostics,
    Preview,
    Connectors,
    ConnectorEnable {
        id: String,
    },
    ConnectorDisable {
        id: String,
    },
    Pause,
    Resume,
    Stop,
    Select {
        config: String,
    },
    Settings {
        brightness: Option<u8>,
        palette: Option<String>,
        fps: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        speed: Option<u32>,
        ripple_base_color: Option<[u8; 3]>,
        ripple_color: Option<[u8; 3]>,
        #[serde(default)]
        ripple_palette: bool,
    },
}

/// The complete identity inspected by the editor, checked again by the engine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, clap::Args)]
#[serde(deny_unknown_fields)]
pub struct StudioBase {
    #[arg(long)]
    pub generation: String,
    #[arg(long)]
    pub id: String,
    #[arg(long)]
    pub revision: u64,
    #[arg(long)]
    pub library_revision: u64,
    /// Review snapshot of the separate API source store. Omitted for legacy setups.
    #[arg(long)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_revision: Option<u64>,
    /// Independent CAS guard for command metadata, never a live grant.
    #[arg(long)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_revision: Option<u64>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum SaveMode {
    Active,
    Create,
    Library,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudioReason {
    Conflict,
    InvalidDocument,
    PauseRequired,
    Incompatible,
    PersistenceFailed,
    HardwareDisabled,
    ActivationFailed,
    ReleaseFailed,
    SourceChanged,
    SourceUnavailable,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ActiveSetup {
    pub id: String,
    pub name: String,
    pub revision: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct WeatherWait {
    pub next_run_ms: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StudioInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weather_wait: Option<WeatherWait>,
    pub generation: String,
    pub setup_versions: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_revision: Option<u64>,
    #[serde(default)]
    pub supported_metrics: Vec<Metric>,
    pub features: Vec<String>,
    pub active_setup: Option<ActiveSetup>,
    pub library_revision: u64,
}

impl StudioInfo {
    pub fn supports_layer_groups(&self) -> bool {
        self.setup_versions
            .contains(&crate::setup::LAYER_GROUPS_SCHEMA_VERSION)
            && self.features.iter().any(|f| f == LAYER_GROUPS_FEATURE)
    }

    pub fn supports_signal_conditions(&self) -> bool {
        self.setup_versions
            .contains(&crate::setup::SIGNAL_CONDITIONS_SCHEMA_VERSION)
            && self.features.iter().any(|f| f == SIGNAL_CONDITIONS_FEATURE)
    }

    pub fn supports_signal_pulse(&self) -> bool {
        self.setup_versions
            .contains(&crate::setup::SIGNAL_PULSE_SCHEMA_VERSION)
            && self.features.iter().any(|f| f == SIGNAL_PULSE_FEATURE)
    }

    pub fn supports_threshold(&self) -> bool {
        self.setup_versions
            .contains(&crate::setup::THRESHOLD_SCHEMA_VERSION)
            && self.features.iter().any(|f| f == THRESHOLD_FEATURE)
    }

    pub fn supports_color_scale(&self) -> bool {
        self.setup_versions
            .contains(&crate::setup::COLOR_SCALE_SCHEMA_VERSION)
            && self.features.iter().any(|f| f == COLOR_SCALE_FEATURE)
    }

    /// Older engines understand the scalar CPU action only. A supported setup
    /// schema alone does not mean the engine can produce a given reading.
    pub fn live_metrics(&self) -> Vec<Metric> {
        if self.features.iter().any(|f| f == SAMPLES_FEATURE) {
            self.supported_metrics
                .iter()
                .copied()
                .filter(|metric| LIVE_METRICS.contains(metric))
                .collect()
        } else if self.features.iter().any(|f| f == "studio-sample") {
            vec![Metric::CpuUsage]
        } else {
            Vec::new()
        }
    }
}

/// A single observation of whole-machine CPU usage. The sequence is a
/// decimal string so it survives a WebView round trip without truncation.
#[derive(Debug, Serialize, Deserialize)]
pub struct CpuObservation {
    pub generation: String,
    pub sequence: String,
    pub age_ms: Option<u64>,
    pub health: Health,
    pub value_bp: Option<u16>,
}

impl CpuObservation {
    /// Charge the entire request time to the observation, including IPC.
    pub fn advance(&mut self, elapsed: Duration) {
        if let Some(age) = &mut self.age_ms {
            *age = age.saturating_add(elapsed.as_millis() as u64);
            if self.health == Health::Ready
                && Duration::from_millis(*age) >= Metric::CpuUsage.max_age()
            {
                self.health = Health::Stale;
                self.value_bp = None;
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<UnavailableReason>,
    pub sequence: String,
    pub age_ms: Option<u64>,
    pub health: Health,
    pub value_bp: Option<u16>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SampleBatch {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<api::FieldReading>,
    pub generation: String,
    pub samples: BTreeMap<Metric, Observation>,
}

impl SampleBatch {
    pub fn from_snapshot(generation: &str, required: MetricSet, snapshot: &MetricSnapshot) -> Self {
        let samples = Metric::ALL
            .iter()
            .copied()
            .filter(|&metric| required.contains(metric))
            .map(|metric| {
                let reading = snapshot.get(metric);
                (
                    metric,
                    Observation {
                        reason: reading.sample.reason(),
                        sequence: reading.sequence.to_string(),
                        age_ms: reading.age.map(|age| age.as_millis() as u64),
                        health: reading.sample.health(),
                        value_bp: reading.sample.value_bp(),
                    },
                )
            })
            .collect();
        Self {
            generation: generation.to_owned(),
            fields: vec![],
            samples,
        }
    }

    pub fn from_cpu(cpu: CpuObservation) -> Self {
        Self {
            generation: cpu.generation,
            fields: vec![],
            samples: BTreeMap::from([(
                Metric::CpuUsage,
                Observation {
                    reason: None,
                    sequence: cpu.sequence,
                    age_ms: cpu.age_ms,
                    health: cpu.health,
                    value_bp: cpu.value_bp,
                },
            )]),
        }
    }

    fn validate(&self, requested: &[Metric]) -> Result<(), ControlError> {
        if self.generation.is_empty() || self.samples.len() != requested.len() {
            return Err(ControlError::Invalid);
        }
        if let (Some(level), Some(charging)) = (
            self.samples.get(&Metric::BatteryLevel),
            self.samples.get(&Metric::BatteryCharging),
        ) && (level.sequence != charging.sequence || level.age_ms != charging.age_ms)
        {
            return Err(ControlError::Invalid);
        }
        for metric in requested {
            let sample = self.samples.get(metric).ok_or(ControlError::Invalid)?;
            if sample.sequence.parse::<u64>().is_err()
                || (sample.reason.is_some() && sample.health != Health::Unavailable)
                || (*metric == Metric::BatteryCharging
                    && sample.value_bp.is_some_and(|v| !matches!(v, 0 | 10000)))
                || match sample.health {
                    Health::Ready => {
                        sample.age_ms.is_none() || !matches!(sample.value_bp, Some(0..=10_000))
                    }
                    _ => sample.value_bp.is_some(),
                }
            {
                return Err(ControlError::Invalid);
            }
        }
        Ok(())
    }

    pub fn advance(&mut self, elapsed: Duration) {
        for field in &mut self.fields {
            if let Some(next) = &mut field.next_run_ms {
                *next = next.saturating_sub(elapsed.as_millis() as u64);
            }
            if let Some(age) = &mut field.age_ms {
                *age = age.saturating_add(elapsed.as_millis() as u64);
                if *age >= field.max_age_ms && field.health == Health::Ready {
                    field.value_milli = None;
                    field.health = Health::Stale;
                }
            }
        }
        for (metric, sample) in &mut self.samples {
            if let Some(age) = &mut sample.age_ms {
                *age = age.saturating_add(elapsed.as_millis() as u64);
                if sample.health == Health::Ready && Duration::from_millis(*age) >= metric.max_age()
                {
                    sample.health = Health::Stale;
                    sample.value_bp = None;
                }
            }
        }
    }
}

/// Only the status fields needed by Studio. Never forward raw connector health,
/// migration details, error text or configuration to the WebView.
#[derive(Debug, Deserialize)]
pub struct LightingStatus {
    pub schema_version: u32,
    pub state: String,
    pub brightness: u8,
    pub mode: String,
    pub last_error: Option<String>,
}

#[derive(Debug)]
pub struct Discovery {
    pub status: LightingStatus,
    /// A pre-Studio engine still returns status when it rejects an unknown action.
    pub studio: Option<StudioInfo>,
}

#[derive(Debug, thiserror::Error)]
pub enum ControlError {
    #[error("engine unavailable; start it with 'engine': {0}")]
    Unavailable(io::Error),
    #[error("unsupported protocol version")]
    Incompatible,
    #[error("engine rejected discovery")]
    Rejected,
    #[error("control frame exceeds size limit")]
    TooLarge,
    #[error("invalid engine response")]
    Invalid,
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Preserve the full response (including rejected operations) for CLI output.
pub fn request(dir: &Path, action: Action) -> Result<serde_json::Value, ControlError> {
    let timeout = if matches!(
        action,
        Action::StudioInfo
            | Action::StudioSample { .. }
            | Action::StudioSamples { .. }
            | Action::StudioReadings { .. }
            | Action::StudioReadingsV2 { .. }
    ) {
        2
    } else {
        30
    };
    let mut frame = serde_json::to_vec(&Request {
        schema_version: SCHEMA_VERSION,
        action,
    })?;
    frame.push(b'\n');
    if frame.len() as u64 > MAX_FRAME_BYTES {
        return Err(ControlError::TooLarge);
    }
    let mut stream = UnixStream::connect(dir.join("control.sock")).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => ControlError::Unavailable(e),
        _ => ControlError::Io(e),
    })?;
    stream.set_read_timeout(Some(Duration::from_secs(timeout)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(&frame)?;
    read_reply(stream)
}

fn read_reply(stream: impl Read) -> Result<serde_json::Value, ControlError> {
    let mut bytes = Vec::new();
    BufReader::new(stream.take(MAX_FRAME_BYTES + 1)).read_until(b'\n', &mut bytes)?;
    if bytes.len() as u64 > MAX_FRAME_BYTES {
        return Err(ControlError::TooLarge);
    }
    if !bytes.ends_with(b"\n") {
        return Err(ControlError::Invalid);
    }
    Ok(serde_json::from_slice(&bytes)?)
}

pub fn studio_samples(dir: &Path, metrics: &[Metric]) -> Result<SampleBatch, ControlError> {
    requested_metrics(metrics).map_err(|_| ControlError::Invalid)?;
    let reply = request(
        dir,
        Action::StudioSamples {
            metrics: metrics.to_vec(),
        },
    )?;
    if reply["status"]["schema_version"] != SCHEMA_VERSION {
        return Err(ControlError::Incompatible);
    }
    if reply["ok"] != true {
        return Err(ControlError::Rejected);
    }
    let batch: SampleBatch = serde_json::from_value(reply)?;
    batch.validate(metrics)?;
    Ok(batch)
}

pub fn cpu_sample(dir: &Path) -> Result<CpuObservation, ControlError> {
    let mut reply = request(
        dir,
        Action::StudioSample {
            metric: StudioSampleMetric::CpuUsage,
        },
    )?;
    if reply["status"]["schema_version"] != SCHEMA_VERSION {
        return Err(ControlError::Incompatible);
    }
    if reply["ok"] != true {
        return Err(ControlError::Rejected);
    }
    let sample: CpuObservation = serde_json::from_value(reply["sample"].take())?;
    if sample.generation.is_empty()
        || sample.sequence.parse::<u64>().is_err()
        || match sample.health {
            Health::Ready => {
                sample.age_ms.is_none() || !matches!(sample.value_bp, Some(0..=10_000))
            }
            _ => sample.value_bp.is_some(),
        }
    {
        return Err(ControlError::Invalid);
    }
    Ok(sample)
}

pub fn discover(dir: &Path) -> Result<Discovery, ControlError> {
    parse_discovery(request(dir, Action::StudioInfo)?)
}

fn parse_discovery(mut reply: serde_json::Value) -> Result<Discovery, ControlError> {
    let error = reply["error"].as_str().unwrap_or_default();
    if error == "unsupported protocol version"
        || reply["status"]["schema_version"]
            .as_u64()
            .is_some_and(|v| v != u64::from(SCHEMA_VERSION))
    {
        return Err(ControlError::Incompatible);
    }
    let studio = match reply["ok"].as_bool() {
        Some(true) => Some(serde_json::from_value(reply["studio"].take())?),
        Some(false) if error.starts_with("unknown variant `studio-info`") => None,
        Some(false) => return Err(ControlError::Rejected),
        None => return Err(ControlError::Invalid),
    };
    let status = serde_json::from_value(reply["status"].take())?;
    Ok(Discovery { status, studio })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn batch_is_read_only_and_expires_each_metric_independently() {
        for request in [
            json!({"schema_version":1,"action":"studio-samples","metrics":["cpu.usage"],"value_bp":0}),
            json!({"schema_version":1,"action":"studio-samples","metrics":["unknown"]}),
            json!({"schema_version":1,"action":"studio-samples","metrics":[]}),
            json!({"schema_version":1,"action":"studio-samples","metrics":["memory.usage","memory.usage"]}),
            json!({"schema_version":1,"action":"studio-samples","metrics":["cpu.usage"],"samples":{}}),
        ] {
            assert!(serde_json::from_value::<Request>(request).is_err());
        }
        let mut batch: SampleBatch = serde_json::from_value(json!({
            "generation":"g", "samples":{
                "cpu.usage":{"sequence":"9","age_ms":2900,"health":"ready","value_bp":0},
                "memory.usage":{"sequence":"2","age_ms":2900,"health":"ready","value_bp":5555}
            }
        }))
        .unwrap();
        assert!(
            batch
                .validate(&[Metric::CpuUsage, Metric::MemoryUsage])
                .is_ok()
        );
        assert!(batch.validate(&[Metric::CpuUsage]).is_err());
        batch.advance(Duration::from_millis(100));
        assert_eq!(batch.samples[&Metric::CpuUsage].health, Health::Stale);
        assert_eq!(batch.samples[&Metric::MemoryUsage].value_bp, Some(5555));
        batch.advance(Duration::from_secs(3));
        assert_eq!(batch.samples[&Metric::MemoryUsage].health, Health::Stale);
        assert_eq!(batch.samples[&Metric::MemoryUsage].value_bp, None);
        batch
            .samples
            .get_mut(&Metric::MemoryUsage)
            .unwrap()
            .value_bp = Some(1);
        assert!(
            batch
                .validate(&[Metric::CpuUsage, Metric::MemoryUsage])
                .is_err()
        );
    }

    #[test]
    fn battery_pair_requires_shared_epoch_and_boolean_charging() {
        let requested = [Metric::BatteryLevel, Metric::BatteryCharging];
        let mut batch: SampleBatch = serde_json::from_value(json!({
            "generation":"g","samples":{
                "battery.level":{"sequence":"5","age_ms":14999,"health":"ready","value_bp":0},
                "battery.charging":{"sequence":"5","age_ms":14999,"health":"unavailable","value_bp":null,"reason":"missing_field"}
            }
        })).unwrap();
        assert!(batch.validate(&requested).is_ok());
        batch.advance(Duration::from_millis(1));
        assert_eq!(batch.samples[&Metric::BatteryLevel].health, Health::Stale);
        let charging = batch.samples.get_mut(&Metric::BatteryCharging).unwrap();
        charging.health = Health::Ready;
        charging.reason = None;
        charging.value_bp = Some(5000);
        assert!(batch.validate(&requested).is_err());
        let charging = batch.samples.get_mut(&Metric::BatteryCharging).unwrap();
        charging.value_bp = Some(10000);
        charging.sequence = "6".into();
        assert!(batch.validate(&requested).is_err());
    }

    #[test]
    fn slow_ipc_expires_ready_data_and_samples_cannot_carry_injected_values() {
        let mut sample = CpuObservation {
            generation: "test".into(),
            sequence: u64::MAX.to_string(),
            health: Health::Ready,
            value_bp: Some(0),
            age_ms: Some(2900),
        };
        sample.advance(Duration::from_millis(99));
        assert_eq!(sample.value_bp, Some(0));
        sample.advance(Duration::from_millis(1));
        assert_eq!(sample.health, Health::Stale);
        assert!(sample.value_bp.is_none());
        for request in [
            json!({"schema_version":1,"action":"studio-sample","metric":"cpu.usage","value_bp":2500}),
            json!({"schema_version":1,"action":"studio-sample","metric":"cpu.other"}),
            json!({"schema_version":1,"action":"studio-sample","metric":"memory.usage"}),
            json!({"schema_version":1,"action":"studio-sample","metric":"battery.level"}),
            json!({"schema_version":1,"action":"studio-sample","metric":"battery.charging"}),
        ] {
            assert!(serde_json::from_value::<Request>(request).is_err());
        }
    }

    #[test]
    fn only_an_unknown_studio_action_allows_basic_status() {
        let mut reply = json!({
            "ok": false,
            "error": "unknown variant `studio-info`, expected one of `status`, `preview`",
            "status": {"schema_version": 1, "state": "paused", "brightness": 137, "mode": "setup"}
        });
        let old = parse_discovery(reply.clone()).unwrap();
        assert!(old.studio.is_none());
        assert_eq!(old.status.brightness, 137);
        reply["error"] = json!("setup library not initialized");
        assert!(matches!(
            parse_discovery(reply.clone()),
            Err(ControlError::Rejected)
        ));
        reply["error"] = json!("unsupported protocol version");
        assert!(matches!(
            parse_discovery(reply.clone()),
            Err(ControlError::Incompatible)
        ));
        reply["ok"] = json!(true);
        reply["error"] = json!(null);
        assert!(
            parse_discovery(reply.clone()).is_err(),
            "missing discovery payload"
        );
        reply["status"]["schema_version"] = json!(2);
        assert!(matches!(
            parse_discovery(reply),
            Err(ControlError::Incompatible)
        ));
    }

    #[test]
    fn read_one_bounded_complete_reply() {
        assert_eq!(read_reply(&b"{}\ntrailing"[..]).unwrap(), json!({}));
        assert!(matches!(read_reply(&b"{}"[..]), Err(ControlError::Invalid)));
        assert!(matches!(
            read_reply(&b"invalid\n"[..]),
            Err(ControlError::Json(_))
        ));
        assert!(matches!(
            read_reply(io::repeat(b' ')),
            Err(ControlError::TooLarge)
        ));
    }

    #[test]
    fn request_checks_encoded_size_before_connecting() {
        let action = Action::Select {
            config: "\"".repeat(MAX_FRAME_BYTES as usize / 2),
        };
        assert!(matches!(
            request(Path::new("/unused"), action),
            Err(ControlError::TooLarge)
        ));
    }
}
