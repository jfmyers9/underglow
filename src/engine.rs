//! User-local engine. No TCP listener; one bounded JSON request per connection.
use crate::command_sources::{self, store::Store as CommandStore};
use crate::config::AppConfig;
use crate::ownership::{self, Error, Lease};
use crate::render::PaletteName;
use crate::runner::Session;
use crate::signals::{ProgramResult, SignalProgram};
use clap::{Args, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use underglow::connection_registry::ConnectionRegistry;
use underglow::control::{
    self, Action, ActiveSetup, Request, SaveMode, StudioBase, StudioInfo, StudioReason,
};
use underglow::layer_runtime::CompiledSetup;
use underglow::meter::{FieldProvider, MetricSnapshot};
use underglow::setup::{
    Metric, SCHEMA_VERSION, SIGNAL_SCHEMA_VERSION, SYSTEM_METRICS_SCHEMA_VERSION, SetupDocument,
};
use underglow::setup_edits;
use underglow::setup_library::{self, LibraryMutation, SetupLibrary};

const LIMIT: u64 = 1024 * 1024;
const RETRIES: u32 = 5;
#[derive(Debug, Args)]
pub struct EngineOptions {
    /// Only used to initialize a new state directory; saved state wins on restart.
    #[arg(long)]
    config: Option<PathBuf>,
    #[arg(long)]
    state_dir: Option<PathBuf>,
    /// Start paused even when saved lighting was enabled (useful for development).
    #[arg(long)]
    paused: bool,
}
#[derive(Debug, Args)]
pub struct ControlOptions {
    #[arg(long)]
    state_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: ControlCommand,
}

impl ControlOptions {
    pub(crate) fn action_for_tool(
        self,
        dir: &Path,
        input: impl Read,
        read_only: bool,
    ) -> Result<Action, Error> {
        if self.state_dir.is_some() {
            return Err("Use the state directory configured for this Underglow session.".into());
        }
        if read_only && !self.command.read_only() {
            return Err("This command needs the engine mutation tool.".into());
        }
        self.command.action(dir, input)
    }
}
#[derive(Debug, Subcommand)]
enum ControlCommand {
    /// Review, test, approve, inspect or stop a saved command source.
    Command {
        #[command(subcommand)]
        command: control::command::Operation,
    },
    Status,
    /// Read Studio compatibility, active setup identity and lighting status.
    StudioInfo,
    /// Save a setup from bounded JSON stdin while paused. Requires studio-info identity.
    StudioSave {
        #[command(flatten)]
        expected: StudioBase,
        #[arg(long, value_enum)]
        mode: SaveMode,
    },
    /// Resume only the inspected, saved setup.
    StudioResume {
        #[command(flatten)]
        expected: StudioBase,
    },
    /// Pause only if the inspected setup is still selected.
    StudioPause {
        #[command(flatten)]
        expected: StudioBase,
    },
    /// Read the latest CPU sample and renew five seconds of preview demand.
    StudioSample {
        #[arg(value_enum, default_value = "cpu.usage")]
        metric: control::StudioSampleMetric,
    },
    /// Read a batch of live system metrics (cpu.usage, memory.usage, battery.level, battery.charging).
    StudioSamples {
        #[arg(required = true, num_args = 1..=4, value_parser = parse_metric)]
        metrics: Vec<Metric>,
    },
    /// Saved declarative compositions, independent of machine connections.
    Library {
        #[command(subcommand)]
        command: LibraryCommand,
    },
    /// Read or explicitly replace local connections (may authorize executables).
    Connections {
        #[command(subcommand)]
        command: ConnectionCommand,
    },
    /// Read or atomically edit canonical layers without restarting providers.
    Setup {
        #[command(subcommand)]
        command: SetupCommand,
    },
    /// Read-only source freshness and actual/potential rule visibility. Never resumes lighting.
    Diagnostics,
    /// Hardware-free animation with live external overlays; never resumes lighting.
    Preview,
    /// Manage explicitly trusted connector executables, independently of lighting.
    Connectors {
        #[command(subcommand)]
        command: ConnectorCommand,
    },
    Pause,
    Resume,
    Stop,
    /// Reviewed profiles can run enabled/trusted connectors even while lighting is paused.
    Select {
        #[arg(long, required_unless_present = "preset", conflicts_with = "preset")]
        config: Option<PathBuf>,
        #[arg(long, value_parser = preset_values())]
        preset: Option<String>,
    },
    Settings {
        #[arg(long)]
        brightness: Option<u8>,
        #[arg(long, value_enum)]
        palette: Option<PaletteName>,
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=120))]
        fps: Option<u32>,
        /// Static-effect speed in percent, independent of rendering FPS.
        #[arg(long, value_parser = clap::value_parser!(u32).range(10..=400))]
        speed: Option<u32>,
        /// Background RGB color, six hexadecimal digits (optional #).
        #[arg(long, value_parser = parse_hex_color, conflicts_with = "ripple_palette")]
        ripple_base_color: Option<[u8; 3]>,
        /// Wave RGB color, six hexadecimal digits (optional #).
        #[arg(long, value_parser = parse_hex_color, conflicts_with = "ripple_palette")]
        ripple_color: Option<[u8; 3]>,
        /// Restore black background and palette-driven ripples.
        #[arg(long)]
        ripple_palette: bool,
    },
}
#[derive(Debug, Subcommand)]
enum ConnectorCommand {
    Status,
    /// Enable an already trusted connector; does not resume lighting.
    Enable {
        id: String,
    },
    Disable {
        id: String,
    },
}
#[derive(Debug, Subcommand)]
enum ConnectionCommand {
    Show,
    /// Read local machine configuration JSON from stdin (256 KiB); not a setup import.
    Replace {
        #[arg(long)]
        expected_revision: u64,
    },
}
#[derive(Debug, Subcommand)]
enum SetupCommand {
    Show,
    /// Read a JSON array of layer operations from stdin (256 KiB maximum).
    Edit {
        #[arg(long)]
        expected_revision: u64,
    },
    /// Read a complete declarative setup JSON document from stdin.
    Replace {
        #[arg(long)]
        expected_revision: u64,
    },
}
#[derive(Debug, Subcommand)]
enum LibraryCommand {
    List,
    Get {
        id: String,
    },
    /// Read a typed library mutation JSON from bounded stdin (256 KiB).
    Update {
        #[arg(long)]
        expected_revision: u64,
    },
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    schema_version: u32,
    enabled: bool,
    // Only an explicit reviewed Resume can set these revision pins.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    api_activation: std::collections::BTreeMap<String, u64>,
    config: String,
    // Accept the retired development marker in existing state files.
    #[serde(default, rename = "dev_starter_migrated", skip_serializing)]
    _dev_starter_migrated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    migration_warning: Option<String>,
    /// None is the one-time migration marker, distinct from an empty library.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    setup_library: Option<SetupLibrary>,
}

fn initialize_library(saved: &mut Saved) -> ProgramResult {
    if saved.setup_library.is_none() {
        let config: AppConfig = toml::from_str(&saved.config)?;
        saved.setup_library = Some(SetupLibrary {
            schema_version: 1,
            revision: 0,
            documents: config.setup.into_iter().collect(),
        });
    }
    saved
        .setup_library
        .as_ref()
        .expect("initialized library")
        .validate()?;
    Ok(())
}

/// Only private snapshots migrate. Source paths and TOML files are never written.
fn migrate_saved(saved: &mut Saved) -> ProgramResult {
    let before: AppConfig = toml::from_str(&saved.config)?;
    let outcome = crate::migration::migrate(&saved.config)?;
    saved.config = outcome.config;
    saved.migration_warning = outcome.warning;
    let after: AppConfig = toml::from_str(&saved.config)?;
    if before.setup.is_none() && after.setup.is_some() {
        saved.enabled = false;
    }
    if let Some(warning) = &saved.migration_warning {
        eprintln!("warning: {warning}");
    }
    Ok(())
}
#[derive(Serialize)]
struct Status {
    schema_version: u32,
    state: &'static str,
    enabled: bool,
    mode: String,
    brightness: u8,
    palette: String,
    fps: u32,
    speed: u32,
    ripple_base_color: Option<[u8; 3]>,
    ripple_color: Option<[u8; 3]>,
    last_error: Option<String>,
    retry_attempt: u32,
    migration_warning: Option<String>,
}
#[derive(Serialize)]
struct Response {
    #[serde(skip_serializing_if = "Option::is_none")]
    visualizations: Option<control::visualizations::Reply>,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    api: Option<control::api::Reply>,
    #[serde(skip_serializing_if = "Option::is_none")]
    command: Option<serde_json::Value>,
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<StudioReason>,
    status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    studio: Option<StudioInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sample: Option<control::CpuObservation>,
    #[serde(flatten)]
    batch: Option<control::SampleBatch>,
    connectors: Vec<crate::managed_connectors::Health>,
    #[serde(skip_serializing_if = "Option::is_none")]
    diagnostics: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    setup: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    connections: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    library: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<&'static str>,
}

fn parse_hex_color(value: &str) -> Result<[u8; 3], String> {
    let hex = value.strip_prefix('#').unwrap_or(value);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("expected six hexadecimal digits, optionally prefixed with #".into());
    }
    Ok(std::array::from_fn(|i| {
        u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).expect("validated hex")
    }))
}

/// Edit only the selected ripple table, retaining paths, notifications and scenes.
fn update_ripple_config(
    value: &mut toml::Value,
    config: &AppConfig,
    base: Option<[u8; 3]>,
    ripple: Option<[u8; 3]>,
    reset: bool,
) -> ProgramResult {
    if reset && (base.is_some() || ripple.is_some()) {
        return Err("ripple-palette conflicts with explicit ripple colors".into());
    }
    if config.signal_config().kind != crate::signals::SignalKind::Ripples
        || (config.signal.is_none() && config.sources.len() != 1)
    {
        return Err("ripple colors require a single ripple mode".into());
    }
    let root = value
        .as_table_mut()
        .ok_or("configuration must be a table")?;
    let selected = if config.signal.is_some() {
        let name = if root.contains_key("signal") {
            "signal"
        } else {
            "extension"
        };
        root.get_mut(name).and_then(toml::Value::as_table_mut)
    } else {
        root.get_mut("sources")
            .and_then(toml::Value::as_array_mut)
            .and_then(|sources| sources.first_mut())
            .and_then(toml::Value::as_table_mut)
    }
    .ok_or("missing ripple configuration")?;
    let colors = selected
        .entry("ripples")
        .or_insert_with(|| toml::Value::Table(Default::default()))
        .as_table_mut()
        .ok_or("ripples must be a table")?;
    for (key, color) in [("base_color", base), ("ripple_color", ripple)] {
        if reset {
            colors.remove(key);
        } else if let Some(color) = color {
            colors.insert(
                key.into(),
                toml::Value::Array(
                    color
                        .into_iter()
                        .map(|v| toml::Value::Integer(v.into()))
                        .collect(),
                ),
            );
        }
    }
    Ok(())
}

fn read_limited(path: &Path) -> Result<String, Error> {
    let mut text = String::new();
    File::open(path)?
        .take(LIMIT + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > LIMIT {
        return Err("configuration exceeds 1 MiB".into());
    }
    Ok(text)
}
fn read_setup_json<T: serde::de::DeserializeOwned>(input: impl Read) -> Result<T, Error> {
    let limit = underglow::setup::MAX_DOCUMENT_BYTES;
    let mut bytes = Vec::new();
    input.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err("setup input exceeds 256 KiB".into());
    }
    Ok(serde_json::from_slice(&bytes)?)
}
fn validate(text: &str) -> Result<AppConfig, Error> {
    if text.len() as u64 > LIMIT / 4 {
        return Err("configuration exceeds 256 KiB".into());
    }
    let config: AppConfig = toml::from_str(text)?;
    config.validate()?;
    let _ = crate::build_config_signal(&config)?;
    Ok(config)
}
fn parse_metric(value: &str) -> Result<Metric, String> {
    serde_json::from_value(serde_json::Value::String(value.into())).map_err(|e| e.to_string())
}

fn preset_values() -> clap::builder::PossibleValuesParser {
    clap::builder::PossibleValuesParser::new(underglow::catalog::presets().map(|v| v.id))
}

fn preset(name: &str) -> Result<String, Error> {
    underglow::catalog::find(name)
        .map(|visualization| visualization.preset_config())
        .ok_or_else(|| format!("unknown visualization preset: {name}").into())
}
// The active setup can be absent from the library. Even an inactive entry
// must be readable before the old engine can open state.json.
fn required_setup_version(state: &Saved) -> Result<u32, Error> {
    let active = toml::from_str::<AppConfig>(&state.config)?.setup;
    Ok(active
        .iter()
        .chain(state.setup_library.iter().flat_map(|lib| &lib.documents))
        .map(|doc| doc.schema_version)
        .max()
        .unwrap_or(SCHEMA_VERSION))
}

fn backup_before_upgrade(dir: &Path, candidate: &Saved) -> ProgramResult {
    let required = required_setup_version(candidate)?;
    let path = dir.join("state.json");
    if required == SCHEMA_VERSION || !path.try_exists()? {
        return Ok(());
    }
    let bytes = read_limited(&path)?;
    let previous: Saved = serde_json::from_str(&bytes)?;
    let current = required_setup_version(&previous)?;
    if current >= required {
        return Ok(());
    }
    if previous.enabled || candidate.enabled {
        return Err("Pause lighting before upgrading the setup format".into());
    }
    for (version, name) in [
        (SIGNAL_SCHEMA_VERSION, "before-signals"),
        (SYSTEM_METRICS_SCHEMA_VERSION, "before-system-metrics"),
        (underglow::setup::API_SCHEMA_VERSION, "before-api-signals"),
        (
            underglow::setup::COMMAND_SCHEMA_VERSION,
            "before-command-signals",
        ),
        (
            underglow::setup::COLOR_SCALE_SCHEMA_VERSION,
            "before-color-scales",
        ),
        (
            underglow::setup::THRESHOLD_SCHEMA_VERSION,
            "before-thresholds",
        ),
        (
            underglow::setup::SIGNAL_PULSE_SCHEMA_VERSION,
            "before-signal-pulses",
        ),
        (
            underglow::setup::SIGNAL_CONDITIONS_SCHEMA_VERSION,
            "before-signal-conditions",
        ),
        (
            underglow::setup::LAYER_GROUPS_SCHEMA_VERSION,
            "before-layer-groups",
        ),
    ] {
        if current < version && version <= required {
            publish_backup(dir, name, &bytes)?;
        }
    }
    Ok(())
}

fn publish_backup(dir: &Path, name: &str, bytes: &str) -> ProgramResult {
    let mut backup = dir.join(format!("state.{name}.json"));
    let directory = File::open(dir)?;
    if let Ok(meta) = fs::symlink_metadata(&backup) {
        // A retry after a failed state commit may find an identical backup.
        if !meta.is_file()
            || meta.nlink() != 1
            || meta.uid() != directory.metadata()?.uid()
            || meta.permissions().mode() & 0o7777 != 0o600
        {
            return Err(format!("cannot replace existing state.{name}.json backup").into());
        }
        if read_limited(&backup)? == bytes {
            directory.sync_all()?;
            return Ok(());
        }
        // A rollback or removal of the last newer setup can lead to a new
        // upgrade later. Preserve both snapshots, never overwrite the first.
        let epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        backup = dir.join(format!("state.{name}.{epoch}.json"));
    }
    let temp = dir.join(format!(".{name}-{}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temp)?;
    let result = (|| -> ProgramResult {
        file.write_all(bytes.as_bytes())?;
        file.sync_all()?;
        fs::hard_link(&temp, backup)?;
        directory.sync_all()?;
        Ok(())
    })();
    let _ = fs::remove_file(temp);
    result
}

fn needs_api(config: &AppConfig) -> bool {
    config
        .setup
        .as_ref()
        .is_some_and(|doc| !crate::api_sources::required(doc).is_empty())
}

fn needs_command(config: &AppConfig) -> bool {
    config.setup.as_ref().is_some_and(command_sources::required)
}

fn authorized(dir: &Path, config: &AppConfig, state: &Saved) -> bool {
    if needs_command(config) {
        return false;
    }
    !needs_api(config)
        || config
            .setup
            .as_ref()
            .and_then(|doc| crate::api_sources::authorization(dir, doc))
            .is_some_and(|pins| pins == state.api_activation)
}

fn save(dir: &Path, state: &Saved) -> ProgramResult {
    if state.enabled {
        let config = toml::from_str(&state.config)?;
        if needs_command(&config) {
            return Err(command_sources::UNAVAILABLE.into());
        }
        if !authorized(dir, &config, state) {
            return Err(
                "Review and enable the required API sources in Studio before resuming.".into(),
            );
        }
    }
    if let Some(library) = &state.setup_library {
        library.validate()?;
    }
    let bytes = serde_json::to_vec(state)?;
    if bytes.len() as u64 + 1 > LIMIT {
        return Err("saved state exceeds 1 MiB; remove saved setups before saving".into());
    }
    // Even a simulated engine persists a real, potentially shared state file.
    backup_before_upgrade(dir, state)?;
    // Create a new private file, sync contents, atomically rename, then sync the directory.
    // Never truncate the last valid snapshot on a failed edit or process crash.
    let temp = dir.join(format!(".state-{}.tmp", std::process::id()));
    let result = (|| -> ProgramResult {
        let directory = File::open(dir)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        file.write_all(&bytes)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        fs::rename(&temp, dir.join("state.json"))?;
        // Rename is the commit point. Reporting a rejection after it would leave
        // saved/running state inconsistent. A directory-sync failure affects
        // crash durability, not whether this edit has already been committed.
        if let Err(error) = directory.sync_all() {
            eprintln!("warning: state committed, directory sync failed: {error}");
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

struct Active {
    session: Session,
    signal: Box<dyn SignalProgram>,
    _lease: Lease,
}

fn editable_runtime<'a>(
    signal: &'a mut dyn SignalProgram,
    candidate: &CompiledSetup,
) -> Result<&'a mut CompiledSetup, Error> {
    let runtime = signal.setup_runtime().ok_or(
        "live legacy program cannot adopt a setup safely; Pause first, replace, then explicitly Resume",
    )?;
    if runtime.requirements().analog_input != candidate.requirements().analog_input {
        return Err("changing live analog-input requirements requires Pause first; explicitly Resume after editing".into());
    }
    Ok(runtime)
}
impl Active {
    fn open(
        config: &AppConfig,
        path: Option<&Path>,
        sources: crate::ingress::SharedSources,
    ) -> Result<Self, Error> {
        let lease = Lease::acquire("hardware")?;
        let mut signal = crate::build_config_signal_with_sources(config, Some(sources))?;
        let session = Session::open(
            path.or(config.sdk_path.as_deref()),
            &config.signal_run_options(),
            &mut *signal,
        )?;
        Ok(Self {
            session,
            signal,
            _lease: lease,
        })
    }
    fn close(&mut self) -> ProgramResult {
        self.session.close(&mut *self.signal, true)
    }
}
impl Drop for Active {
    fn drop(&mut self) {
        if let Err(error) = self.close() {
            eprintln!("warning: {error}");
        }
    }
}
/// Independent of the hardware session and configured providers. Preview requests
/// must not initialize a command, audio capture, network provider, or RGB SDK.
struct LivePreview {
    automation: underglow::automation::AutomationRuntime,
    animation: underglow::animation::AnimationClock,
    setup: Option<underglow::layer_runtime::CompiledSetup>,
    started: Duration,
    previous_preview: Duration,
    tick: u32,
}
impl LivePreview {
    fn new(config: &AppConfig, observation: &crate::ingress::Observation) -> Result<Self, Error> {
        let mut automation =
            underglow::automation::AutomationRuntime::new(config.automation.clone())?;
        automation.baseline(&observation.snapshot, observation.now);
        let mut animation = underglow::animation::AnimationClock::default();
        animation.set_speed(observation.now, config.speed);
        let mut setup = config
            .setup
            .as_ref()
            .map(underglow::layer_runtime::CompiledSetup::compile)
            .transpose()?;
        if let Some(setup) = &mut setup {
            setup.baseline(&observation.snapshot, observation.now);
        }
        Ok(Self {
            automation,
            animation,
            setup,
            started: observation.now,
            previous_preview: observation.now,
            tick: 0,
        })
    }

    fn observe(&mut self, observation: &crate::ingress::Observation) {
        if let Some(setup) = &mut self.setup {
            setup.observe(&observation.snapshot, &observation.events, observation.now);
        }
        self.automation
            .observe(&observation.snapshot, &observation.events, observation.now);
    }

    fn frame(&mut self, config: &AppConfig, now: Duration) -> serde_json::Value {
        let info = underglow::device::DeviceInfo::synthetic_80he();
        let layout = underglow::layout::KeyboardLayout::for_device(&info);
        let seconds = self.animation.set_speed(now, config.speed);
        let ctx = underglow::render::RenderContext {
            info: &info,
            layout: &layout,
            brightness: config.brightness,
            palette: config.palette,
            tick: self.tick,
            animation_seconds: seconds,
        };
        let selected = config.signal_config();
        let effect = if selected.kind == crate::signals::SignalKind::StaticEffect {
            selected.effect.unwrap_or(config.effect)
        } else {
            // Provider-driven backgrounds are deliberately not evaluated here.
            config.effect
        };
        let layers = if self.setup.is_none() {
            self.automation.layers(&ctx)
        } else {
            Vec::new()
        };
        let overlay_keys: Vec<_> = layout
            .keys()
            .iter()
            .filter_map(|key| {
                underglow::compositor::winning_layer(&layers, key, now)
                    .map(|_| [key.coord.row, key.coord.column])
            })
            .collect();
        let mut conditional_keys = overlay_keys.clone();
        let base = if let Some(setup) = &mut self.setup {
            setup.preview_tick_at(
                self.tick,
                now.saturating_sub(self.previous_preview).as_secs_f32(),
            );
            setup.prepare_render(&ctx, now.saturating_sub(self.started));
            let contributions = setup.composition(&ctx, now.saturating_sub(self.started));
            conditional_keys = layout
                .keys()
                .iter()
                .filter(|key| {
                    contributions.iter().any(|layer| {
                        config
                            .setup
                            .as_ref()
                            .and_then(|document| document.layers.get(layer.priority as usize))
                            .is_some_and(|definition| {
                                setup.selected_appearance(&definition.id).is_some_and(
                                    |appearance| {
                                        !matches!(
                                            appearance.activation,
                                            underglow::setup::Activation::Always {}
                                        )
                                    },
                                )
                            })
                            && layer.opacity_at(key) != 0
                    })
                })
                .map(|key| [key.coord.row, key.coord.column])
                .collect();
            underglow::compositor::compose_capped(
                underglow::render::Frame::black(),
                &layout,
                &contributions,
                now,
                config.brightness,
            )
        } else {
            effect.render(&ctx)
        };
        self.tick = self.tick.wrapping_add(1);
        self.previous_preview = now;
        let frame = underglow::compositor::compose(base, &layout, &layers, now);
        // A canonical stack owns the entire frame, including uncovered black.
        // Keep conditional targets separate for lifecycle/debugging consumers.
        let overlay_keys = if self.setup.is_some() {
            layout
                .keys()
                .iter()
                .map(|key| [key.coord.row, key.coord.column])
                .collect()
        } else {
            overlay_keys
        };
        let mut preview = serde_json::json!({
            "schema_version": 1,
            "kind": "simulated-live-sources",
            "layout": layout.name,
            "rgb": frame.as_bytes(),
            "overlay_keys": overlay_keys,
            "conditional_keys": conditional_keys,
            "base_effect": if self.setup.is_some() { "setup".to_string() } else { effect.to_string() },
        });
        if let Some(colors) = frame.light_bar_colors() {
            preview["light_bar_leds"] = serde_json::json!(colors);
        }
        if let Some(color) = frame.light_bar() {
            preview["light_bar_rgb"] = serde_json::json!([color.red, color.green, color.blue]);
        }
        if let (Some(setup), Some(document)) = (&self.setup, &config.setup) {
            let meters: std::collections::BTreeMap<_, _> = document
                .layers
                .iter()
                .filter_map(|layer| {
                    setup
                        .meter_reading(&layer.id)
                        .map(|reading| (&layer.id, reading))
                })
                .collect();
            let visualizations = setup.visualizations();
            if !visualizations.is_empty() {
                preview["visualizations"] = serde_json::json!(visualizations);
            }
            if !meters.is_empty() || !document.signals.is_empty() {
                preview["meters"] = serde_json::json!(meters);
            }
        }
        preview
    }
}

struct Runtime {
    commands: command_sources::Studio,
    sources: crate::ingress::SharedSources,
    preview: LivePreview,
    next_preview: Instant,
    connectors: Option<crate::managed_connectors::Supervisor>,
    connections: ConnectionRegistry,
    dir: PathBuf,
    saved: Saved,
    config: AppConfig,
    sdk: Option<PathBuf>,
    active: Option<Active>,
    last_error: Option<String>,
    release_failed: bool,
    retry_attempt: u32,
    retry_at: Option<Instant>,
    next_frame: Instant,
    healthy_since: Instant,
}
impl Runtime {
    fn studio_info(
        &self,
        generation: &str,
        live_api: &crate::api_sources::Live,
    ) -> Result<StudioInfo, Error> {
        let mut features = vec![
            "gradient-meter".into(),
            control::COLOR_SCALE_FEATURE.into(),
            control::THRESHOLD_FEATURE.into(),
            control::SIGNAL_PULSE_FEATURE.into(),
            control::SIGNAL_CONDITIONS_FEATURE.into(),
            control::LAYER_GROUPS_FEATURE.into(),
            control::visualizations::FEATURE.into(),
            "studio-sample".into(),
            control::SAMPLES_FEATURE.into(),
            control::api::FEATURE.into(),
            control::command::FEATURE.into(),
            control::command::BUILDER.into(),
            control::command::ACTIVATION.into(),
            control::command::READINGS.into(),
            control::api::READINGS.into(),
            control::api::ACTIVATION.into(),
            "setup-show".into(),
            "library-list".into(),
            "preview".into(),
            "studio-save".into(),
            "studio-pause".into(),
        ];
        if crate::api_sources::simulation() {
            features.push(control::api::FIXTURES.into());
            features.push(control::command::FIXTURES.into());
        }
        if !crate::sdk::hardware_disabled() {
            features.push("studio-resume".into());
        }
        Ok(StudioInfo {
            weather_wait: self
                .active
                .as_ref()
                .and(self.config.setup.as_ref())
                .and_then(|doc| live_api.weather_wait(doc)),
            generation: generation.into(),
            setup_versions: underglow::setup::SUPPORTED_VERSIONS.to_vec(),
            command_revision: CommandStore::load(&self.dir)
                .ok()
                .map(|store| store.revision),
            supported_metrics: control::LIVE_METRICS.to_vec(),
            features,
            active_setup: self.config.setup.as_ref().map(|setup| ActiveSetup {
                id: setup.id.clone(),
                name: setup.name.clone(),
                revision: setup.revision,
            }),
            library_revision: self.library()?.revision,
        })
    }

    // The socket loop is the sole writer. Check AND commit in this turn, with
    // no intervening client request between identity validation and SDK open.
    fn studio_action(
        &mut self,
        generation: &str,
        action: Action,
    ) -> Result<(), (StudioReason, Error)> {
        use StudioReason::*;
        let expected = match &action {
            Action::StudioInfo => return Ok(()),
            Action::StudioPause { expected }
            | Action::StudioResume { expected }
            | Action::StudioSave { expected, .. } => expected,
            _ => return Err((Incompatible, "unsupported Studio operation".into())),
        };
        let current = self.config.setup.as_ref().ok_or_else(|| {
            (
                Incompatible,
                Error::from("Adopt a canonical setup in the companion app first"),
            )
        })?;
        let library = self.library().map_err(|e| (Incompatible, e))?;
        if expected.generation != generation
            || expected.id != current.id
            || expected.revision != current.revision
            || expected.library_revision != library.revision
        {
            return Err((
                Conflict,
                "The engine or setup changed. Reload or save a new copy.".into(),
            ));
        }
        let (api, command) = match &action {
            Action::StudioSave { document, .. } => (
                document.has_fields(FieldProvider::Api),
                document.has_fields(FieldProvider::Command),
            ),
            Action::StudioResume { .. } => (needs_api(&self.config), needs_command(&self.config)),
            _ => (false, false),
        };
        let changed = || {
            (
                SourceChanged,
                Error::from("Source settings changed. Review them again."),
            )
        };
        // One lock spans both independent revision checks and the setup commit.
        // A standalone pause without review guards never needs either store.
        let _review = if api
            || command
            || expected.source_revision.is_some()
            || expected.command_revision.is_some()
        {
            let lock = crate::source_store::lock(&self.dir).map_err(|_| changed())?;
            if (api && expected.source_revision.is_none())
                || expected
                    .source_revision
                    .is_some_and(|rev| crate::api_sources::revision(&self.dir) != Some(rev))
                || (command && expected.command_revision.is_none())
                || expected.command_revision.is_some_and(|rev| {
                    !CommandStore::load(&self.dir).is_ok_and(|store| store.revision == rev)
                })
            {
                return Err(changed());
            }
            Some(lock)
        } else {
            None
        };
        if matches!(action, Action::StudioPause { .. }) {
            return self.pause().map_err(|e| {
                (
                    if self.release_failed {
                        ReleaseFailed
                    } else {
                        PersistenceFailed
                    },
                    e,
                )
            });
        }
        if self.release_failed {
            return Err((
                ReleaseFailed,
                "Keyboard release was not acknowledged".into(),
            ));
        }
        if self.saved.enabled
            || self.active.is_some()
            || self.retry_at.is_some()
            || self.last_error.is_some()
        {
            return Err((PauseRequired, "Pause lighting successfully first".into()));
        }
        match action {
            Action::StudioResume { .. } => {
                let pins =
                    crate::api_sources::authorization(&self.dir, current).ok_or_else(|| {
                        (
                            SourceUnavailable,
                            Error::from("Repair or enable the required API sources."),
                        )
                    })?;
                if command {
                    self.commands
                        .arm(&self.dir, current)
                        .map_err(|e| (SourceUnavailable, e))?;
                }
                if crate::sdk::hardware_disabled() {
                    self.commands.disarm();
                    return Err((HardwareDisabled, crate::sdk::SIMULATION_NOTICE.into()));
                }
                self.resume(pins).map_err(|e| {
                    self.commands.disarm();
                    (
                        if self.saved.enabled {
                            ActivationFailed
                        } else {
                            PersistenceFailed
                        },
                        e,
                    )
                })
            }
            Action::StudioSave {
                ref document, mode, ..
            } => {
                let exists = library.get(&document.id).is_ok();
                let same = document.id == current.id;
                if !match mode {
                    SaveMode::Active => same,
                    SaveMode::Create => !same && !exists,
                    SaveMode::Library => !same && exists,
                } {
                    return Err((Conflict, "Setup identity or library entry changed".into()));
                }
                let next = setup_edits::replace_setup(Some(current), expected.revision, document)
                    .map_err(|e| (InvalidDocument, e.into()))?;
                CompiledSetup::compile(&next).map_err(|e| (InvalidDocument, e.into()))?;
                let mut candidate = library.clone();
                if !same {
                    match library.get(&current.id) {
                        Ok(stored) if !setup_library::same_content(current, stored) => {
                            return Err((
                                Conflict,
                                "Save the active composition before switching".into(),
                            ));
                        }
                        Err(_) => candidate.documents.push(current.clone()),
                        _ => {}
                    }
                }
                let library = candidate
                    .update(
                        expected.library_revision,
                        &LibraryMutation::Store {
                            document: next.clone(),
                        },
                    )
                    .map_err(|e| (InvalidDocument, e.into()))?;
                self.install_setup_with_library(next, library)
                    .map_err(|e| (PersistenceFailed, e))
            }
            _ => unreachable!(),
        }
    }

    fn connection_report(&self) -> serde_json::Value {
        let health = self
            .connectors
            .as_ref()
            .map(|c| c.status())
            .unwrap_or_default();
        let runtime_index: std::collections::BTreeMap<_, _> = self
            .connections
            .connections
            .iter()
            .map(|c| {
                let producer = health.iter().find(|h| h.source() == c.descriptor.source);
                (
                    c.descriptor.source.clone(),
                    serde_json::json!({
                        "kind": if c.producer.is_some() { "managed" } else { "external" },
                        "producer": producer,
                    }),
                )
            })
            .collect();
        serde_json::json!({
            "registry": self.connections,
            "runtime_index": runtime_index,
            "missing_sources": self.config.setup.as_ref().map(|s| self.connections.missing_sources(s)).unwrap_or_default(),
        })
    }

    fn replace_connections(
        &mut self,
        expected_revision: u64,
        registry: ConnectionRegistry,
    ) -> ProgramResult {
        let candidate = self.connections.replace(expected_revision, &registry)?;
        crate::connection_store::save(&self.dir, &candidate)?;
        if let Some(supervisor) = &self.connectors {
            supervisor.replace(candidate.managed_configs());
        }
        self.connections = candidate;
        Ok(())
    }

    fn setup_document(&self) -> serde_json::Value {
        serde_json::json!({
            "revision": self.config.setup.as_ref().map_or(0, |doc| doc.revision),
            "document": self.config.setup,
        })
    }

    fn install_setup(&mut self, document: SetupDocument) -> ProgramResult {
        let mut saved = self.saved.clone();
        initialize_library(&mut saved)?;
        let library = saved.setup_library.expect("initialized library");
        let library = library.update(
            library.revision,
            &LibraryMutation::Store {
                document: document.clone(),
            },
        )?;
        self.install_setup_with_library(document, library)
    }

    fn library(&self) -> Result<&SetupLibrary, Error> {
        self.saved
            .setup_library
            .as_ref()
            .ok_or_else(|| "setup library not initialized".into())
    }

    fn library_report(&self, id: Option<&str>) -> Result<serde_json::Value, Error> {
        let library = self.library()?;
        Ok(serde_json::json!({
            "schema_version": 1,
            "revision": library.revision,
            "current_id": self.config.setup.as_ref().map(|document| &document.id),
            "setups": library.summaries(),
            "document": id.map(|id| library.get(id)).transpose()?,
        }))
    }

    fn update_library(
        &mut self,
        expected_revision: u64,
        mutation: LibraryMutation,
    ) -> ProgramResult {
        let library = self.library()?.update(expected_revision, &mutation)?;
        let current = self.config.setup.as_ref();
        match &mutation {
            LibraryMutation::Delete { id }
                if current.is_some_and(|document| &document.id == id) =>
            {
                return Err(
                    "cannot delete the current setup; switch to another saved setup first".into(),
                );
            }
            LibraryMutation::Store { document }
                if current.is_some_and(|current| {
                    current.id == document.id && !setup_library::same_content(current, document)
                }) =>
            {
                return Err("cannot overwrite current setup via library store; use setup replace with its revision".into());
            }
            LibraryMutation::Switch {
                id,
                expected_setup_revision,
            } => {
                if self.saved.enabled || self.active.is_some() {
                    return Err(
                        "Pause lighting before switching setups; Resume explicitly afterwards"
                            .into(),
                    );
                }
                if let Some(current) = current {
                    let stored = self.library()?.get(&current.id)?;
                    if !setup_library::same_content(current, stored) {
                        return Err("save the current composition before switching setups".into());
                    }
                }
                let document = setup_edits::replace_setup(
                    current,
                    *expected_setup_revision,
                    library.get(id)?,
                )?;
                return self.install_setup_with_library(document, library);
            }
            LibraryMutation::Rename { id, .. }
                if current.is_some_and(|document| &document.id == id) =>
            {
                if self.saved.enabled || self.active.is_some() {
                    return Err("Pause lighting before renaming the current setup".into());
                }
                let document = setup_edits::replace_setup(
                    current,
                    current.map_or(0, |document| document.revision),
                    library.get(id)?,
                )?;
                return self.install_setup_with_library(document, library);
            }
            _ => {}
        }
        let candidate = Saved {
            setup_library: Some(library),
            ..self.saved.clone()
        };
        self.persist(&candidate)?;
        self.saved = candidate;
        Ok(())
    }

    fn install_setup_with_library(
        &mut self,
        document: SetupDocument,
        library: SetupLibrary,
    ) -> ProgramResult {
        let adopting = self.config.setup.is_none();
        if adopting && (self.saved.enabled || self.active.is_some()) {
            return Err(
                "Pause lighting before replacing legacy behavior with a canonical setup".into(),
            );
        }
        // An explicit first adoption replaces the entire legacy visual stack,
        // not just its background. Automatic migration remains all-or-nothing.
        // Connections, trust, source files, and dormant source definitions stay
        // unchanged; canonical execution does not evaluate legacy providers.
        let mut value: toml::Value = toml::from_str(&self.saved.config)?;
        let table = value
            .as_table_mut()
            .ok_or("configuration must be a table")?;
        if adopting {
            table.remove("notifications");
            if let Some(automation) = table
                .get_mut("automation")
                .and_then(toml::Value::as_table_mut)
            {
                automation.remove("rules");
            }
        }
        table.insert("setup".into(), toml::Value::try_from(&document)?);
        let config = toml::to_string(&value)?;
        let parsed = validate(&config)?;
        if self.saved.enabled && (needs_command(&parsed) || needs_command(&self.config)) {
            return Err(command_sources::UNAVAILABLE.into());
        }
        if self.saved.enabled && (needs_api(&parsed) || needs_api(&self.config)) {
            return Err("Pause lighting before changing a setup with live API signals.".into());
        }
        let preview_candidate = CompiledSetup::compile(&document)?;
        let live_candidate = self
            .active
            .as_ref()
            .map(|_| CompiledSetup::compile(&document))
            .transpose()?;
        let live = if let Some(active) = &mut self.active {
            let candidate = live_candidate.as_ref().expect("compiled live candidate");
            active.session.validate_setup(candidate)?;
            Some(editable_runtime(&mut *active.signal, candidate)?)
        } else {
            None
        };
        // Capture all fallible source work before persistence. Pending old events
        // belong to unchanged rules only; newly added conditions baseline state.
        let cursor = live.as_ref().map_or(0, |runtime| runtime.event_cursor());
        let observation = self.sources.observe(cursor)?;
        let preview_observation = self
            .sources
            .observe(self.preview.automation.event_cursor())?;
        let preview_automation = if adopting {
            let mut automation =
                underglow::automation::AutomationRuntime::new(parsed.automation.clone())?;
            automation.baseline(&preview_observation.snapshot, preview_observation.now);
            Some(automation)
        } else {
            None
        };
        let candidate = Saved {
            config,
            migration_warning: None,
            setup_library: Some(library),
            ..self.saved.clone()
        };
        save(&self.dir, &candidate)?;
        // All remaining work is infallible. Never release/reopen hardware, call
        // initialize, replace a connector supervisor, or alter enabled intent.
        if let Some(runtime) = live {
            runtime.reconfigure(
                live_candidate.expect("compiled live candidate"),
                &observation.snapshot,
                &observation.events,
                observation.now,
            );
        }
        if let Some(automation) = preview_automation {
            self.preview.automation = automation;
        }
        if let Some(runtime) = &mut self.preview.setup {
            runtime.reconfigure(
                preview_candidate,
                &preview_observation.snapshot,
                &preview_observation.events,
                preview_observation.now,
            );
        } else {
            let mut runtime = preview_candidate;
            runtime.baseline(&preview_observation.snapshot, preview_observation.now);
            self.preview.setup = Some(runtime);
        }
        self.saved = candidate;
        self.config = parsed;
        Ok(())
    }

    fn preview(&mut self, metrics: MetricSnapshot) -> Result<serde_json::Value, Error> {
        let observation = self
            .sources
            .observe(self.preview.automation.event_cursor())?;
        self.preview.observe(&observation);
        if let Some(setup) = &mut self.preview.setup {
            self.sources.apply_readings(setup, metrics);
        }
        Ok(self.preview.frame(&self.config, observation.now))
    }

    fn diagnostics(&self) -> Result<serde_json::Value, Error> {
        let observation = self.sources.observe(0)?;
        if let Some(active) = &self.active {
            let (rules, layout) = active.session.automation_diagnostics(&*active.signal);
            return Ok(crate::diagnostics::report(
                &observation,
                rules,
                "live",
                true,
                layout,
            ));
        }
        // Paused/retrying/error: explain persistent matches without reviving events.
        let mut runtime =
            underglow::automation::AutomationRuntime::new(self.config.automation.clone())?;
        runtime.baseline(&observation.snapshot, observation.now);
        let info = underglow::device::DeviceInfo::synthetic_80he();
        let layout = underglow::layout::KeyboardLayout::for_device(&info);
        let ctx = underglow::render::RenderContext {
            info: &info,
            layout: &layout,
            brightness: self.config.brightness,
            palette: self.config.palette,
            tick: 0,
            animation_seconds: 0.0,
        };
        let rules = if let Some(document) = &self.config.setup {
            let mut setup = CompiledSetup::compile(document)?;
            setup.baseline(&observation.snapshot, observation.now);
            setup.diagnostics(&ctx)
        } else {
            runtime.diagnostics(&ctx)
        };
        Ok(crate::diagnostics::report(
            &observation,
            rules,
            "potential",
            false,
            layout.name,
        ))
    }

    fn status(&self) -> Status {
        let selected = self.config.signal_config();
        let mode = if self.config.setup.is_some() {
            "setup".to_string()
        } else if selected.kind == crate::signals::SignalKind::StaticEffect {
            selected.effect.unwrap_or(self.config.effect).to_string()
        } else {
            selected
                .kind
                .to_possible_value()
                .expect("named mode")
                .get_name()
                .to_string()
        };
        Status {
            schema_version: control::SCHEMA_VERSION,
            state: if !self.saved.enabled {
                "paused"
            } else if self.active.is_some() {
                "active"
            } else if self.retry_at.is_some() {
                "retrying"
            } else {
                "error"
            },
            enabled: self.saved.enabled,
            mode,
            brightness: self.config.brightness,
            palette: self.config.palette.to_string(),
            fps: self.config.fps,
            speed: self.config.speed,
            ripple_base_color: selected.ripples.base_color,
            ripple_color: selected.ripples.ripple_color,
            last_error: self.last_error.clone(),
            retry_attempt: self.retry_attempt,
            migration_warning: self.saved.migration_warning.clone(),
        }
    }
    fn release(&mut self) -> ProgramResult {
        self.commands.disarm();
        if let Some(mut active) = self.active.take()
            && let Err(error) = active.close()
        {
            self.release_failed = true;
            return Err(error);
        }
        Ok(())
    }
    fn failed(&mut self, error: String) {
        let cleanup = self.release().err().map(|e| e.to_string());
        let cleanup_failed = cleanup.is_some();
        self.last_error = Some(match cleanup {
            Some(c) => format!("{error}; cleanup: {c}"),
            None => error,
        });
        self.retry_at = None;
        // Retrying a build/deploy command can repeat external side effects.
        if self.saved.enabled
            && !cleanup_failed
            && !self.config.runs_commands()
            && !needs_command(&self.config)
            && self.retry_attempt < RETRIES
        {
            self.retry_at = Some(Instant::now() + Duration::from_secs(1 << self.retry_attempt));
            self.retry_attempt += 1;
        }
    }
    fn start(&mut self) {
        let mut sources = self.sources.clone();
        self.commands.attach(&mut sources, true);
        match Active::open(&self.config, self.sdk.as_deref(), sources) {
            Ok(active) => {
                self.active = Some(active);
                self.retry_at = None;
                self.last_error = None;
                self.next_frame = Instant::now();
                self.healthy_since = Instant::now();
            }
            Err(error) => self.failed(error.to_string()),
        }
    }
    // Command output is session-only. Even an unrelated library/settings
    // write during playback must leave a paused snapshot for crash recovery.
    fn persist(&self, candidate: &Saved) -> ProgramResult {
        if candidate.enabled && needs_command(&self.config) {
            let mut paused = candidate.clone();
            paused.enabled = false;
            paused.api_activation.clear();
            save(&self.dir, &paused)
        } else {
            save(&self.dir, candidate)
        }
    }
    fn resume(&mut self, pins: std::collections::BTreeMap<String, u64>) -> ProgramResult {
        if self.active.is_none() {
            let mut candidate = self.saved.clone();
            candidate.enabled = true;
            candidate.api_activation = pins;
            self.persist(&candidate)?;
            self.saved = candidate;
            self.retry_attempt = 0;
            self.start();
            if self.active.is_none() {
                return Err(self.last_error.clone().unwrap_or_default().into());
            }
        }
        Ok(())
    }
    fn pause(&mut self) -> ProgramResult {
        self.saved.api_activation.clear();
        self.saved.enabled = false;
        self.retry_at = None;
        self.retry_attempt = 0;
        // Release even if persistence fails; never keep writing after a pause request.
        let persisted = save(&self.dir, &self.saved);
        let released = self.release();
        if let Err(error) = persisted {
            self.last_error = Some(format!(
                "paused, but pause could not be saved: {error}; disable login startup until fixed"
            ));
            return Err(self.last_error.clone().unwrap().into());
        }
        if let Err(error) = released {
            self.last_error = Some(error.to_string());
            return Err(error);
        }
        if self.release_failed {
            return Err(
                "Keyboard release was not acknowledged. Restart the engine before resuming.".into(),
            );
        }
        self.last_error = None;
        Ok(())
    }
    fn action(&mut self, action: Action) -> ProgramResult {
        match action {
            Action::CommandSources { .. } | Action::StudioReadingsV2 { .. } => {
                return Err("Command sources require an engine identity check".into());
            }
            Action::Api { .. } => return Err("API commands require a generation check".into()),
            Action::Visualizations { .. }
            | Action::StudioSave { .. }
            | Action::StudioPause { .. }
            | Action::StudioResume { .. } => {
                return Err("Studio mutations require an engine identity check".into());
            }
            Action::Status
            | Action::StudioInfo
            | Action::StudioSample { .. }
            | Action::StudioReadings { .. }
            | Action::StudioSamples { .. }
            | Action::Diagnostics
            | Action::Preview
            | Action::Connectors
            | Action::ConnectionsShow
            | Action::LibraryList
            | Action::LibraryGet { .. }
            | Action::SetupShow => {}
            Action::LibraryUpdate {
                expected_revision,
                mutation,
            } => {
                self.update_library(expected_revision, mutation)?;
            }
            Action::ConnectionsReplace {
                expected_revision,
                registry,
            } => {
                self.replace_connections(expected_revision, registry)?;
            }
            Action::SetupEdit {
                expected_revision,
                edits,
            } => {
                let current = self.config.setup.as_ref().ok_or("no canonical setup; use setup replace (legacy configuration is not migrated by show)")?;
                let document = setup_edits::apply_edits(current, expected_revision, &edits)?;
                self.install_setup(document)?;
            }
            Action::SetupReplace {
                expected_revision,
                document,
            } => {
                let document = setup_edits::replace_setup(
                    self.config.setup.as_ref(),
                    expected_revision,
                    &document,
                )?;
                self.install_setup(document)?;
            }
            Action::ConnectorEnable { ref id } | Action::ConnectorDisable { ref id } => {
                let enabled = matches!(action, Action::ConnectorEnable { .. });
                let mut candidate = self.connections.clone();
                let producer = candidate
                    .connections
                    .iter_mut()
                    .filter_map(|c| c.producer.as_mut())
                    .find(|c| c.id == *id)
                    .ok_or("unknown managed connector id")?;
                producer.enabled = enabled;
                self.replace_connections(self.connections.revision, candidate)?;
            }
            Action::Pause | Action::Stop => self.pause()?,
            Action::Resume => {
                if needs_command(&self.config) {
                    return Err(command_sources::UNAVAILABLE.into());
                }
                if crate::sdk::hardware_disabled() {
                    return Err(crate::sdk::SIMULATION_NOTICE.into());
                }
                if needs_api(&self.config) {
                    return Err("Use Studio to review API sources and resume this setup.".into());
                }
                self.resume(Default::default())?;
            }
            Action::Select { config } => {
                // Selecting visuals never installs/trusts/replaces local producers.
                let config = crate::connection_store::visual_config(&config)?;
                let mut candidate = Saved {
                    config,
                    ..self.saved.clone()
                };
                migrate_saved(&mut candidate)?;
                let parsed = validate(&candidate.config)?;
                if candidate.enabled && (needs_command(&parsed) || needs_command(&self.config)) {
                    return Err(command_sources::UNAVAILABLE.into());
                }
                if candidate.enabled && needs_api(&parsed) {
                    return Err("Pause lighting and review API sources in Studio first.".into());
                }
                candidate.api_activation.clear();
                let preview = LivePreview::new(&parsed, &self.sources.observe(0)?)?;
                // A selected config can reuse the very same setup ID and revision.
                // Invalidate outstanding Studio confirmations even in that case.
                if let Some(lib) = &mut candidate.setup_library {
                    lib.revision = lib
                        .revision
                        .checked_add(1)
                        .ok_or("setup library revision exhausted")?;
                }
                save(&self.dir, &candidate)?;
                let cleanup = self.release();
                self.saved = candidate;
                self.config = parsed;
                self.preview = preview;
                self.retry_attempt = 0;
                self.retry_at = None;
                if let Err(error) = cleanup {
                    self.last_error = Some(error.to_string());
                    // Do not immediately fight a device that failed handoff.
                    return Err(error);
                }
                self.last_error = None;
                if self.saved.enabled {
                    self.start();
                }
                if self.saved.enabled && self.active.is_none() {
                    return Err(self.last_error.clone().unwrap_or_default().into());
                }
            }
            Action::Settings {
                brightness,
                palette,
                fps,
                speed,
                ripple_base_color,
                ripple_color,
                ripple_palette,
            } => {
                let mut value: toml::Value = toml::from_str(&self.saved.config)?;
                let table = value
                    .as_table_mut()
                    .ok_or("configuration must be a table")?;
                if let Some(v) = brightness {
                    table.insert("brightness".into(), toml::Value::Integer(v.into()));
                }
                if let Some(v) = palette {
                    table.insert("palette".into(), toml::Value::String(v));
                }
                if let Some(v) = fps {
                    table.insert("fps".into(), toml::Value::Integer(v.into()));
                }
                if let Some(v) = speed {
                    table.insert("speed".into(), toml::Value::Integer(v.into()));
                }
                let colors_changed =
                    ripple_base_color.is_some() || ripple_color.is_some() || ripple_palette;
                if colors_changed {
                    update_ripple_config(
                        &mut value,
                        &self.config,
                        ripple_base_color,
                        ripple_color,
                        ripple_palette,
                    )?;
                }
                let config = toml::to_string(&value)?;
                let parsed = validate(&config)?;
                let candidate = Saved {
                    config,
                    ..self.saved.clone()
                };
                self.persist(&candidate)?;
                self.saved = candidate;
                self.config = parsed;
                if let Some(active) = &mut self.active {
                    if colors_changed {
                        let colors = self.config.signal_config().ripples;
                        active
                            .signal
                            .set_ripple_colors(colors.base_color, colors.ripple_color);
                    }
                    active
                        .session
                        .set_visuals(&self.config.signal_run_options());
                }
            }
        }
        Ok(())
    }
    fn advance(&mut self, interrupted: &AtomicBool) {
        if !self.saved.enabled || interrupted.load(Ordering::SeqCst) {
            return;
        }
        if self.retry_at.is_some_and(|t| Instant::now() >= t) {
            self.start();
        }
        if Instant::now() < self.next_frame {
            return;
        }
        if let Some(active) = &mut self.active {
            match active.session.step(&mut *active.signal, interrupted) {
                Ok(true) => {
                    let period = Duration::from_secs_f64(1.0 / f64::from(self.config.fps));
                    self.next_frame = frame_deadline(self.next_frame, Instant::now(), period);
                    if self.healthy_since.elapsed() >= Duration::from_secs(30) {
                        self.retry_attempt = 0;
                    }
                }
                Ok(false) => {
                    if !interrupted.load(Ordering::SeqCst)
                        && let Err(e) = self.pause()
                    {
                        self.last_error = Some(e.to_string());
                    }
                }
                Err(error) => self.failed(error.to_string()),
            }
        }
    }
}
// Keep the requested cadence independent of render time and the control poll.
// After a stall, skip missed frames instead of replaying them in a burst.
fn frame_deadline(previous: Instant, now: Instant, period: Duration) -> Instant {
    let next = previous + period;
    if next > now { next } else { now + period }
}

struct SocketFile(PathBuf);
impl Drop for SocketFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
pub fn run(
    options: EngineOptions,
    sdk: Option<PathBuf>,
    interrupted: &AtomicBool,
) -> ProgramResult {
    let _engine = Lease::acquire("engine")?;
    let dir = options.state_dir.unwrap_or(ownership::state_dir()?);
    ownership::private_dir(&dir)?;
    let state_path = dir.join("state.json");
    let mut saved: Saved = if state_path.exists() {
        serde_json::from_str(&read_limited(&state_path)?)?
    } else {
        Saved {
            schema_version: 1,
            enabled: false,
            api_activation: Default::default(),
            _dev_starter_migrated: false,
            migration_warning: None,
            setup_library: None,
            config: options
                .config
                .as_deref()
                .map(read_limited)
                .transpose()?
                .unwrap_or_else(|| underglow::catalog::default_preset().preset_config()),
        }
    };
    if saved.schema_version != 1 {
        return Err("unsupported saved state version".into());
    }
    migrate_saved(&mut saved)?;
    let legacy = validate(&saved.config)?;
    let connections = crate::connection_store::load_or_migrate(&dir, &legacy.connectors)?;
    saved.config = crate::connection_store::visual_config(&saved.config)?;
    let config = validate(&saved.config)?;
    initialize_library(&mut saved)?;
    // Never automatically rerun a command after service/process restart.
    if options.paused
        || crate::sdk::hardware_disabled()
        || config.runs_commands()
        || !authorized(&dir, &config, &saved)
    {
        saved.enabled = false;
    }
    if !saved.enabled {
        saved.api_activation.clear();
    }
    let path = dir.join("control.sock");
    if let Ok(metadata) = fs::symlink_metadata(&path) {
        if !metadata.file_type().is_socket() {
            return Err("control.sock exists and is not a socket".into());
        }
        // Engine lease proves our previous process is gone. Never unlink a live endpoint.
        if UnixStream::connect(&path).is_ok() {
            return Err("another engine is listening on control.sock".into());
        }
        fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path).map_err(|e| {
        format!(
            "cannot bind {} (use a shorter --state-dir if needed): {e}",
            path.display()
        )
    })?;
    let _socket = SocketFile(path.clone());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    let mut sources = crate::ingress::SharedSources::default();
    let mut live_api = crate::api_sources::Live::new(&dir);
    live_api.attach(&mut sources);
    let commands = command_sources::Studio::default();
    commands.attach(&mut sources, false);
    let mut ingress = crate::ingress::Server::bind(&dir, sources.clone())?;
    save(&dir, &saved)?;
    let connectors = Some(crate::managed_connectors::Supervisor::start(
        connections.managed_configs(),
        sources.clone(),
    )?);
    let mut runtime = Runtime {
        commands,
        preview: LivePreview::new(&config, &sources.observe(0)?)?,
        next_preview: Instant::now(),
        sources,
        connectors,
        connections,
        dir,
        saved,
        config,
        sdk,
        active: None,
        last_error: None,
        release_failed: false,
        retry_attempt: 0,
        retry_at: None,
        next_frame: Instant::now(),
        healthy_since: Instant::now(),
    };
    if runtime.saved.enabled {
        runtime.start();
    }
    eprintln!(
        "engine listening at {}; use control resume to enable paused lighting",
        path.display()
    );
    // One opaque identity for this process, independent of saved revisions.
    let generation = format!(
        "{:x}-{:x}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    );
    let mut next_api_demand = Instant::now();
    let mut api_builder = crate::api_sources::Builder::default();
    let mut stop = false;
    while !stop && !interrupted.load(Ordering::SeqCst) {
        // Expiry and ingress stay live while lighting is paused, without touching SDKs.
        api_builder.advance(Instant::now());
        // Renew hardware demand independently of the editor. Frame rendering
        // only reads cached publications and never opens files or sockets.
        if runtime.active.is_none() {
            next_api_demand = Instant::now();
        } else if Instant::now() >= next_api_demand {
            if let Some(doc) = &runtime.config.setup {
                let keys = crate::api_sources::required(doc);
                if !keys.is_empty() {
                    live_api.read(&runtime.dir, &keys);
                }
            }
            next_api_demand = Instant::now() + Duration::from_millis(500);
        }
        live_api.advance(Instant::now());
        runtime.commands.advance(&runtime.dir);
        runtime.sources.expire()?;
        ingress.poll()?;
        // Bounded work per loop prevents a flood of local requests starving frames.
        for _ in 0..8 {
            let (mut stream, _) = match listener.accept() {
                Ok(client) => client,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(error) => return Err(error.into()),
            };
            let mut visualizations = None;
            let mut command_reply = None;
            let mut source_request = false;
            let mut api = None;
            let mut studio = None;
            let mut reason = None;
            let mut sample = None;
            let mut batch = None;
            let mut diagnostics = None;
            let mut preview = None;
            let mut setup = None;
            let mut library = None;
            let mut connection_request = false;
            let mut warning = None;
            let result = (|| -> ProgramResult {
                // Darwin can inherit the listener's O_NONBLOCK on accepted sockets.
                stream.set_nonblocking(false)?;
                stream.set_read_timeout(Some(Duration::from_millis(500)))?;
                stream.set_write_timeout(Some(Duration::from_secs(2)))?;
                let mut bytes = Vec::new();
                BufReader::new((&stream).take(control::MAX_FRAME_BYTES + 1))
                    .read_until(b'\n', &mut bytes)?;
                if bytes.len() as u64 > control::MAX_FRAME_BYTES || !bytes.ends_with(b"\n") {
                    return Err("request too large or missing newline".into());
                }
                let request: Request = serde_json::from_slice(&bytes)?;
                if request.schema_version != control::SCHEMA_VERSION {
                    reason = Some(StudioReason::Incompatible);
                    return Err("unsupported protocol version".into());
                }
                if let Action::Visualizations {
                    generation: expected,
                    command,
                } = request.action
                {
                    source_request = true;
                    if expected != generation {
                        return Err("The engine restarted. Reopen My visualizations.".into());
                    }
                    visualizations =
                        Some(crate::visualization_store::handle(&runtime.dir, command)?);
                    return Ok(());
                }
                if let Action::CommandSources {
                    generation: expected,
                    command,
                } = request.action
                {
                    source_request = true;
                    if expected != generation
                        && !matches!(command, control::command::Operation::Stop { .. })
                    {
                        return Err("The engine restarted. Review again.".into());
                    }
                    command_reply = Some(runtime.commands.handle(
                        &runtime.dir,
                        runtime.config.setup.as_ref(),
                        runtime.saved.setup_library.as_ref(),
                        command,
                    )?);
                    return Ok(());
                }
                if let Action::StudioReadingsV2 {
                    observe_commands,
                    generation: expected,
                    metrics,
                    fields,
                } = &request.action
                {
                    source_request = true;
                    if *expected != generation {
                        return Err("The engine restarted. Refresh Studio.".into());
                    }
                    let required = control::command::validate_keys(metrics, fields)?;
                    let mut readings = control::SampleBatch::from_snapshot(
                        &generation,
                        required,
                        &runtime.sources.metrics(required),
                    );
                    let keys = |provider| {
                        fields
                            .iter()
                            .filter(|k| k.provider == provider)
                            .map(|k| k.field())
                            .collect::<Vec<_>>()
                    };
                    let api_keys = keys(FieldProvider::Api);
                    let command_keys = keys(FieldProvider::Command);
                    let mut api_values = if api_keys.is_empty() {
                        vec![]
                    } else {
                        live_api.read(&runtime.dir, &api_keys)
                    }
                    .into_iter();
                    let mut command_values = if command_keys.is_empty() {
                        vec![]
                    } else {
                        runtime
                            .commands
                            .read(&runtime.dir, &command_keys, *observe_commands)
                    }
                    .into_iter();
                    for key in fields {
                        let mut field = match key.provider {
                            FieldProvider::Api => api_values.next(),
                            FieldProvider::Command => command_values.next(),
                        }
                        .ok_or("Incomplete reading batch")?;
                        field.provider = Some(key.provider);
                        readings.fields.push(field);
                    }
                    batch = Some(readings);
                    return Ok(());
                }
                if let Action::StudioReadings {
                    generation: expected,
                    metrics,
                    fields,
                } = &request.action
                {
                    source_request = true;
                    if *expected != generation {
                        return Err("The engine restarted. Refresh Studio.".into());
                    }
                    let required = control::api::validate_keys(metrics, fields)?;
                    let mut readings = control::SampleBatch::from_snapshot(
                        &generation,
                        required,
                        &runtime.sources.metrics(required),
                    );
                    readings.fields = live_api.read(&runtime.dir, fields);
                    batch = Some(readings);
                    return Ok(());
                }
                if let Action::Api {
                    generation: expected,
                    command,
                } = request.action
                {
                    source_request = true;
                    if expected != generation {
                        return Err("The engine restarted. Reopen Sources.".into());
                    }
                    let change = matches!(
                        *command,
                        control::api::Command::Configure { .. }
                            | control::api::Command::Disable { .. }
                            | control::api::Command::Delete { .. }
                            | control::api::Command::Enable { .. }
                    );
                    api = Some(api_builder.handle(
                        &runtime.dir,
                        runtime.config.setup.as_ref(),
                        runtime.library()?,
                        *command,
                    )?);
                    if change {
                        live_api.refresh(&runtime.dir);
                    }
                    return Ok(());
                }
                connection_request = matches!(
                    request.action,
                    Action::ConnectionsShow
                        | Action::ConnectionsReplace { .. }
                        | Action::ConnectorEnable { .. }
                        | Action::ConnectorDisable { .. }
                );
                stop = matches!(request.action, Action::Stop);
                if let Action::Select { config } = &request.action {
                    warning = crate::connection_store::select_warning(config);
                }
                let studio_request = matches!(
                    request.action,
                    Action::StudioInfo
                        | Action::StudioSave { .. }
                        | Action::StudioResume { .. }
                        | Action::StudioPause { .. }
                );
                // The legacy scalar reply is CPU-only. Preview pixels and metadata
                // come from the same cache read, even if a worker publishes mid-frame.
                let cpu = match &request.action {
                    Action::Preview => {
                        let required = runtime
                            .preview
                            .setup
                            .as_ref()
                            .map(|setup| setup.requirements().metrics)
                            .unwrap_or_default();
                        let metrics = runtime.sources.metrics(required);
                        preview = Some(runtime.preview(metrics)?);
                        if required != Default::default() {
                            batch = Some(control::SampleBatch::from_snapshot(
                                &generation,
                                required,
                                &metrics,
                            ));
                        }
                        required
                            .contains(Metric::CpuUsage)
                            .then(|| metrics.get(Metric::CpuUsage))
                    }
                    Action::StudioSamples { metrics } => {
                        let required = control::requested_metrics(metrics)?;
                        let snapshot = runtime.sources.metrics(required);
                        batch = Some(control::SampleBatch::from_snapshot(
                            &generation,
                            required,
                            &snapshot,
                        ));
                        None
                    }
                    Action::StudioSample {
                        metric: control::StudioSampleMetric::CpuUsage,
                    } => Some(runtime.sources.cpu.read()),
                    _ => None,
                };
                if let Some(reading) = cpu {
                    sample = Some(control::CpuObservation {
                        generation: generation.clone(),
                        sequence: reading.sequence.to_string(),
                        age_ms: reading.age.map(|d| d.as_millis() as u64),
                        health: reading.sample.health(),
                        value_bp: reading.sample.value_bp(),
                    });
                }
                if matches!(request.action, Action::Diagnostics) {
                    diagnostics = Some(runtime.diagnostics()?);
                }
                let setup_request = matches!(
                    request.action,
                    Action::SetupShow
                        | Action::StudioSave { .. }
                        | Action::SetupEdit { .. }
                        | Action::SetupReplace { .. }
                        | Action::LibraryUpdate {
                            mutation: LibraryMutation::Switch { .. }
                                | LibraryMutation::Rename { .. },
                            ..
                        }
                );
                let library_request = matches!(
                    request.action,
                    Action::LibraryList
                        | Action::LibraryGet { .. }
                        | Action::LibraryUpdate { .. }
                        | Action::SetupReplace { .. }
                        | Action::SetupEdit { .. }
                );
                let selected_id = if let Action::LibraryGet { id } = &request.action {
                    Some(id.clone())
                } else {
                    None
                };
                if let Some(id) = &selected_id {
                    runtime.library()?.get(id)?;
                }
                if studio_request {
                    runtime.studio_action(&generation, request.action).map_err(
                        |(kind, error)| {
                            reason = Some(kind);
                            error
                        },
                    )?;
                    studio = Some(runtime.studio_info(&generation, &live_api)?);
                } else {
                    runtime.action(request.action)?;
                }
                if setup_request {
                    setup = Some(runtime.setup_document());
                }
                if library_request {
                    library = Some(runtime.library_report(selected_id.as_deref())?);
                }
                Ok(())
            })();
            let response = Response {
                visualizations,
                command: command_reply,
                api,
                ok: result.is_ok(),
                reason,
                error: result.err().map(|e| e.to_string()),
                status: runtime.status(),
                sample,
                connectors: if source_request
                    || studio.is_some()
                    || reason.is_some()
                    || (batch.is_some() && preview.is_none())
                {
                    vec![]
                } else {
                    runtime
                        .connectors
                        .as_ref()
                        .map(|c| c.status())
                        .unwrap_or_default()
                },
                studio,
                batch,
                diagnostics,
                preview,
                setup,
                library,
                connections: connection_request.then(|| runtime.connection_report()),
                warning,
            };
            // A disconnected UI cannot terminate the engine or undo an applied operation.
            let encoded = serde_json::to_vec(&response)?;
            if encoded.len() < control::MAX_FRAME_BYTES as usize {
                let _ = stream.write_all(&encoded);
            } else {
                let _ = stream.write_all(br#"{"ok":false,"error":"response exceeds 1 MiB","reason":"response_too_large"}"#);
            }
            let _ = stream.write_all(b"\n");
            if stop {
                break;
            }
        }
        // Keep event cursors/transition history current even with no GUI client.
        // Reconnecting does not replay past events, and pausing never stops sources.
        if Instant::now() >= runtime.next_preview {
            let observation = runtime
                .sources
                .observe(runtime.preview.automation.event_cursor())?;
            runtime.preview.observe(&observation);
            runtime.next_preview = Instant::now() + Duration::from_millis(50);
        }
        runtime.advance(interrupted);
        let poll = Duration::from_millis(5);
        let delay = if runtime.active.is_some() {
            poll.min(runtime.next_frame.saturating_duration_since(Instant::now()))
        } else {
            poll
        };
        std::thread::sleep(delay);
    }
    // Command setups already have a paused snapshot, even on abrupt exit.
    let released = runtime.release();
    drop(runtime.commands);
    let stopped = runtime
        .connectors
        .as_mut()
        .map(|c| c.shutdown())
        .unwrap_or(Ok(()));
    released?;
    stopped
}
impl ControlCommand {
    fn read_only(&self) -> bool {
        matches!(
            self,
            Self::Status
                | Self::StudioInfo
                | Self::StudioSample { .. }
                | Self::StudioSamples { .. }
                | Self::Library {
                    command: LibraryCommand::List | LibraryCommand::Get { .. },
                }
                | Self::Setup {
                    command: SetupCommand::Show,
                }
                | Self::Connections {
                    command: ConnectionCommand::Show,
                }
                | Self::Connectors {
                    command: ConnectorCommand::Status,
                }
                | Self::Diagnostics
                | Self::Preview
                | Self::Command {
                    command: control::command::Operation::List
                        | control::command::Operation::Review { .. }
                        | control::command::Operation::Result { .. },
                }
        )
    }

    fn action(self, dir: &Path, input: impl Read) -> Result<Action, Error> {
        Ok(match self {
            ControlCommand::Command { command } => {
                let generation = if matches!(command, control::command::Operation::Stop { .. }) {
                    String::new()
                } else {
                    control::discover(dir)?
                        .studio
                        .filter(|s| s.features.iter().any(|f| f == control::command::FEATURE))
                        .ok_or("Upgrade the engine for command sources")?
                        .generation
                };
                Action::CommandSources {
                    generation,
                    command,
                }
            }
            ControlCommand::Status => Action::Status,
            ControlCommand::StudioInfo => Action::StudioInfo,
            ControlCommand::StudioSave { expected, mode } => Action::StudioSave {
                expected,
                mode,
                document: read_setup_json(input)?,
            },
            ControlCommand::StudioResume { expected } => Action::StudioResume { expected },
            ControlCommand::StudioPause { expected } => Action::StudioPause { expected },
            ControlCommand::StudioSample { metric } => Action::StudioSample { metric },
            ControlCommand::StudioSamples { metrics } => Action::StudioSamples { metrics },
            ControlCommand::Library { command } => match command {
                LibraryCommand::List => Action::LibraryList,
                LibraryCommand::Get { id } => Action::LibraryGet { id },
                LibraryCommand::Update { expected_revision } => Action::LibraryUpdate {
                    expected_revision,
                    mutation: read_setup_json(input)?,
                },
            },
            ControlCommand::Connections { command } => match command {
                ConnectionCommand::Show => Action::ConnectionsShow,
                ConnectionCommand::Replace { expected_revision } => Action::ConnectionsReplace {
                    expected_revision,
                    registry: crate::connection_store::read_json(input)?,
                },
            },
            ControlCommand::Setup { command } => match command {
                SetupCommand::Show => Action::SetupShow,
                SetupCommand::Edit { expected_revision } => Action::SetupEdit {
                    expected_revision,
                    edits: read_setup_json(input)?,
                },
                SetupCommand::Replace { expected_revision } => Action::SetupReplace {
                    expected_revision,
                    document: read_setup_json(input)?,
                },
            },
            ControlCommand::Diagnostics => Action::Diagnostics,
            ControlCommand::Preview => Action::Preview,
            ControlCommand::Connectors { command } => match command {
                ConnectorCommand::Status => Action::Connectors,
                ConnectorCommand::Enable { id } => Action::ConnectorEnable { id },
                ConnectorCommand::Disable { id } => Action::ConnectorDisable { id },
            },
            ControlCommand::Pause => Action::Pause,
            ControlCommand::Resume => Action::Resume,
            ControlCommand::Stop => Action::Stop,
            ControlCommand::Select {
                config,
                preset: choice,
            } => {
                let config = match config {
                    Some(path) => read_limited(&path)?,
                    None => preset(choice.as_deref().ok_or("config or preset required")?)?,
                };
                validate(&config)?;
                Action::Select { config }
            }
            ControlCommand::Settings {
                brightness,
                palette,
                fps,
                speed,
                ripple_base_color,
                ripple_color,
                ripple_palette,
            } => Action::Settings {
                brightness,
                palette: palette.map(|v| v.to_string()),
                fps,
                speed,
                ripple_base_color,
                ripple_color,
                ripple_palette,
            },
        })
    }
}

pub fn control(options: ControlOptions) -> ProgramResult {
    let result = (|| -> Result<serde_json::Value, Error> {
        let dir = options.state_dir.unwrap_or(ownership::state_dir()?);
        let action = options.command.action(&dir, std::io::stdin().lock())?;
        Ok(control::request(&dir, action)?)
    })();
    match result {
        Ok(value) => {
            println!("{}", serde_json::to_string(&value)?);
            if value["ok"] == true {
                Ok(())
            } else {
                Err("engine rejected request; see JSON response".into())
            }
        }
        Err(error) => {
            println!(
                "{}",
                serde_json::json!({"ok":false,"error":error.to_string()})
            );
            Err(error)
        }
    }
}

#[cfg(test)]
#[path = "../tests/fixtures/dashboard.rs"]
mod dashboard;

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use underglow::setup_edits::LayerEdit;

    #[test]
    fn studio_weather_live_ticks_use_the_cache_and_release_readings_on_shutdown() {
        use crate::signals::{SignalProgram, setup::SetupProgram};
        use dashboard::weather;
        use std::sync::{Arc, atomic::AtomicBool};

        let (mut doc, fields) = weather::mixed();
        doc.layers.pop(); // Only the three field layers need a provider.
        doc.signals.clear();
        doc.schema_version = doc.minimum_schema_version();
        let mut sources = crate::ingress::SharedSources::default();
        let provider = Arc::new(weather::Provider::new([-3500, 50000, 500]));
        let cache = provider.clone();
        sources.api_reader = Some(Arc::new(move |id| cache.read(id)));
        let mut program = SetupProgram::from_runtime(
            CompiledSetup::compile_with_fields(&doc, &fields).unwrap(),
            sources,
            30,
        );
        program.initialize().unwrap();
        assert_eq!(provider.reads(), 0);
        for tick in 1..=2 {
            program.tick(&AtomicBool::new(false)).unwrap();
            let runtime = program.setup_runtime().unwrap();
            for (id, count) in weather::IDS.into_iter().zip([1, 5, 1]) {
                assert_eq!(runtime.meter_reading(id).unwrap().lit_count, count);
            }
            assert_eq!(provider.reads(), tick);
        }
        program.shutdown(false).unwrap();
        let runtime = program.setup_runtime().unwrap();
        assert_eq!(
            runtime.field_publication(underglow::meter::FieldProvider::Api, "berlin"),
            None
        );
        assert!(runtime.selected_appearance("temperature").is_none());
    }

    #[test]
    fn studio_weather_scale_control_reports_raw_color_and_final_pixels() {
        let mut doc: SetupDocument =
            serde_json::from_str(include_str!("../examples/temperature-wash.json")).unwrap();
        doc.field_signals[0].connection_id = "berlin".into();
        doc.field_signals[0].field_id = "temperature_2m".into();
        let mut engine = runtime(
            include_str!("../examples/layers-profile.toml").into(),
            PathBuf::from("/unused"),
        );
        engine.config.brightness = 180;
        engine.preview.setup = Some(CompiledSetup::compile(&doc).unwrap());
        engine.config.setup = Some(doc);
        let waiting = engine.preview(MetricSnapshot::default()).unwrap();
        let scale = &waiting["visualizations"]["weather-base"];
        assert_eq!(scale["active"], false);
        assert!(scale["resolved_rgb"].is_null());
        let weather = std::sync::Arc::new(dashboard::weather::Provider::new([4800, 95000, 0]));
        let cache = weather.clone();
        engine.sources.api_reader = Some(std::sync::Arc::new(move |id| cache.read(id)));
        let frame = engine.preview(MetricSnapshot::default()).unwrap();
        assert_eq!(weather.reads(), 1);
        assert_eq!(
            frame["visualizations"]["weather-base"],
            serde_json::json!({
                "kind":"color-scale","signal_id":"temperature","health":"ready","active":true,
                "value_milli":4800,"value_bp":null,"unit":"°C","resolved_rgb":[47,215,203],"clamped":false
            })
        );
        assert!(frame["meters"].get("weather-base").is_none());
        let mut expected = vec![0u8; 378];
        for row in expected.chunks_exact_mut(63) {
            for cell in row[..51].chunks_exact_mut(3) {
                cell.copy_from_slice(&[33, 151, 143]);
            }
        }
        assert_eq!(frame["rgb"], serde_json::json!(expected));
    }

    #[test]
    fn studio_weather_control_preview_matches_reference_frames() {
        use dashboard::weather;
        use underglow::meter::MetricSample;
        let (doc, fields) = weather::mixed();
        let mut engine = runtime(
            include_str!("../examples/layers-profile.toml").into(),
            PathBuf::from("/unused"),
        );
        engine.preview.setup = Some(CompiledSetup::compile_with_fields(&doc, &fields).unwrap());
        engine.config.setup = Some(doc);
        for case in weather::cases(engine.config.brightness) {
            let provider = std::sync::Arc::new(case.provider);
            let cache = provider.clone();
            engine.sources.api_reader = Some(std::sync::Arc::new(move |id| cache.read(id)));
            let cpu = MetricSnapshot::single(Metric::CpuUsage, MetricSample::ready(5000).unwrap());
            let preview = engine.preview(cpu).unwrap();
            assert_eq!(preview["rgb"], serde_json::json!(case.expected.as_bytes()));
            assert_eq!(provider.reads(), 1);
            for (id, count) in weather::IDS.into_iter().zip(case.counts) {
                assert_eq!(preview["meters"][id]["lit_count"], count);
                assert_eq!(preview["visualizations"][id]["kind"], "gradient-meter");
                assert_eq!(preview["visualizations"][id]["lit_count"], count);
            }
        }
        assert!(engine.active.is_none() && !engine.saved.enabled);
    }

    #[test]
    fn studio_dashboard_control_preview_matches_reference_frames() {
        let text = toml::to_string(&std::collections::BTreeMap::from([(
            "setup",
            dashboard::document(),
        )]))
        .unwrap();
        let mut engine = runtime(text, PathBuf::from("/unused"));
        for case in dashboard::cases(engine.config.brightness) {
            let preview = engine.preview(case.snapshot).unwrap();
            assert_eq!(preview["rgb"], serde_json::json!(case.expected.as_bytes()));
            for ((id, metric), count) in dashboard::ROWS.into_iter().zip(case.counts) {
                let meter = &preview["meters"][id];
                let sample = case.snapshot.get(metric).sample;
                assert_eq!(meter["health"], serde_json::json!(sample.health()));
                assert_eq!(meter["normalized_bp"], serde_json::json!(sample.value_bp()));
                assert_eq!(meter["lit_count"], count);
            }
        }
        assert!(engine.active.is_none() && !engine.saved.enabled);
    }

    #[test]
    fn frame_deadlines_absorb_render_time_and_skip_backlog() {
        let start = Instant::now();
        let period = Duration::from_millis(16);
        assert_eq!(
            frame_deadline(start, start + period / 3, period),
            start + period
        );
        assert_eq!(
            frame_deadline(start, start + period * 3, period),
            start + period * 4
        );
    }

    #[test]
    fn library_switch_requires_pause_and_atomic_persistence_without_sdk_or_sources() {
        let dir = std::env::temp_dir().join(format!("ug-library-atomic-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut runtime = runtime(
            include_str!("../examples/layers-profile.toml").into(),
            dir.clone(),
        );
        let original = runtime.config.setup.clone().unwrap();
        runtime
            .update_library(
                0,
                LibraryMutation::Create {
                    starter: setup_library::Starter::Blank,
                    id: "blank".into(),
                    name: "Mine".into(),
                },
            )
            .unwrap();
        let before_disk = fs::read(dir.join("state.json")).unwrap();
        let before_library = runtime.library().unwrap().clone();
        let before_sources = runtime.sources.observe(0).unwrap().snapshot;
        let switching = || LibraryMutation::Switch {
            id: "blank".into(),
            expected_setup_revision: original.revision,
        };
        runtime.saved.enabled = true;
        assert!(runtime.update_library(1, switching()).is_err());
        runtime.saved.enabled = false;
        let temp = dir.join(format!(".state-{}.tmp", std::process::id()));
        fs::write(&temp, b"occupied").unwrap();
        assert!(runtime.update_library(1, switching()).is_err());
        assert_eq!(runtime.config.setup.as_ref(), Some(&original));
        assert_eq!(runtime.library().unwrap(), &before_library);
        assert_eq!(fs::read(dir.join("state.json")).unwrap(), before_disk);
        assert_eq!(runtime.sources.observe(0).unwrap().snapshot, before_sources);
        runtime.update_library(1, switching()).unwrap();
        assert_eq!(runtime.config.setup.as_ref().unwrap().id, "blank");
        assert!(!runtime.saved.enabled);
        assert!(runtime.active.is_none() && runtime.connectors.is_none());
        assert_eq!(runtime.sources.observe(0).unwrap().snapshot, before_sources);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn studio_direct_v6_scale_and_meter_share_one_ingress_read_per_connection() {
        use std::sync::Arc;
        let (mut doc, fields) = dashboard::weather::mixed();
        let wash: SetupDocument =
            serde_json::from_str(include_str!("../examples/temperature-wash.json")).unwrap();
        doc.layers.insert(0, wash.layers[0].clone());
        doc.field_signals = fields;
        doc.schema_version = doc.minimum_schema_version();
        let api = Arc::new(dashboard::weather::Provider::new([4800, 95000, 0]));
        let cache = api.clone();
        let mut sources = crate::ingress::SharedSources::default();
        sources.api_reader = Some(Arc::new(move |id| cache.read(id)));
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        sources.apply_readings(&mut runtime, MetricSnapshot::default());
        assert_eq!(api.reads(), 1);
        assert_eq!(
            runtime.meter_reading("temperature").unwrap().value_milli,
            Some(4800)
        );
        assert_eq!(
            runtime
                .signal_reading("weather-base")
                .unwrap()
                .sample
                .value_milli()
                .unwrap()
                .get(),
            4800
        );
        doc.layers.truncate(1);
        assert_eq!(crate::api_sources::required(&doc).len(), 1);
        doc.field_signals[0].provider = FieldProvider::Command;
        assert!(crate::api_sources::required(&doc).is_empty());
        assert!(command_sources::required(&doc));
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        sources.apply_readings(&mut runtime, MetricSnapshot::default());
        assert_eq!(api.reads(), 1);
        assert!(runtime.selected_appearance("weather-base").is_none());
        doc.layers[0].enabled = false;
        assert!(!command_sources::required(&doc));
    }

    #[test]
    fn studio_direct_v5_ingress_never_falls_back_to_a_different_provider() {
        let (mut doc, mut fields) = dashboard::weather::mixed();
        fields[0].provider = FieldProvider::Command;
        doc.field_signals = fields;
        doc.schema_version = 5;
        assert!(
            crate::api_sources::required(&doc)
                .iter()
                .all(|key| key.field_id != "temperature_2m")
        );
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        let api = dashboard::weather::Provider::new([28000, 90000, 200]);
        let mut sources = crate::ingress::SharedSources::default();
        sources.api_reader = Some(std::sync::Arc::new(move |id| api.read(id)));
        sources.apply_readings(&mut runtime, MetricSnapshot::default());
        assert_eq!(
            runtime.meter_reading("temperature").unwrap().value_milli,
            None
        );
        let command = dashboard::weather::Provider::new([-1000, 12000, 0]);
        sources.command_reader = Some(std::sync::Arc::new(move |id| command.read(id)));
        sources.apply_readings(&mut runtime, MetricSnapshot::default());
        assert_eq!(
            runtime.meter_reading("temperature").unwrap().value_milli,
            Some(-1000)
        );
        assert_eq!(
            runtime.meter_reading("humidity").unwrap().value_milli,
            Some(90000)
        );
    }

    #[test]
    fn studio_direct_v5_inactive_command_entry_and_rollback() {
        let dir = std::env::temp_dir().join(crate::source_store::id("ug-v5").unwrap());
        fs::create_dir(&dir).unwrap();
        let mut prior = runtime(
            include_str!("../examples/layers-profile.toml").into(),
            dir.clone(),
        )
        .saved;
        save(&dir, &prior).unwrap();
        let bytes = fs::read(dir.join("state.json")).unwrap();
        let (mut doc, mut fields) = dashboard::weather::mixed();
        fields[0].provider = FieldProvider::Command;
        doc.field_signals = fields;
        doc.schema_version = doc.minimum_schema_version();
        let mut next = prior.clone();
        next.setup_library
            .as_mut()
            .unwrap()
            .documents
            .push(doc.clone());
        let backup = dir.join("state.before-command-signals.json");
        next.enabled = true;
        assert!(save(&dir, &next).is_err());
        assert!(!backup.exists());
        next.enabled = false;
        save(&dir, &next).unwrap();
        assert_eq!(fs::read(&backup).unwrap(), bytes);
        assert_eq!(required_setup_version(&next).unwrap(), 5);
        prior.setup_library.as_mut().unwrap().revision += 1;
        save(&dir, &prior).unwrap();
        let second = fs::read(dir.join("state.json")).unwrap();
        save(&dir, &next).unwrap();
        assert_eq!(fs::read(&backup).unwrap(), bytes);
        assert!(fs::read_dir(&dir).unwrap().flatten().any(|f| {
            f.file_name()
                .to_string_lossy()
                .starts_with("state.before-command-signals.")
                && fs::read(f.path()).unwrap() == second
        }));
        next.config =
            toml::to_string(&std::collections::BTreeMap::from([("setup", &doc)])).unwrap();
        next.enabled = true;
        let parsed = toml::from_str(&next.config).unwrap();
        assert!(!authorized(&dir, &parsed, &next));
        assert!(save(&dir, &next).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn studio_direct_v4_upgrade_includes_inactive_entries_and_fails_closed() {
        let dir = std::env::temp_dir().join(format!("ug-v4-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut old = runtime(
            include_str!("../examples/layers-profile.toml").into(),
            dir.clone(),
        )
        .saved;
        save(&dir, &old).unwrap();
        let prior = fs::read(dir.join("state.json")).unwrap();
        let (mut doc, fields) = dashboard::weather::mixed();
        doc.field_signals = fields;
        doc.schema_version = 4;
        let mut next = old.clone();
        next.setup_library
            .as_mut()
            .unwrap()
            .documents
            .push(doc.clone());
        let backup = dir.join("state.before-api-signals.json");
        fs::create_dir(&backup).unwrap();
        assert!(save(&dir, &next).is_err());
        assert_eq!(fs::read(dir.join("state.json")).unwrap(), prior);
        fs::remove_dir(&backup).unwrap();
        next.enabled = true;
        assert!(save(&dir, &next).is_err());
        next.enabled = false;
        save(&dir, &next).unwrap();
        for name in ["signals", "system-metrics", "api-signals"] {
            let path = dir.join(format!("state.before-{name}.json"));
            assert_eq!(fs::read(&path).unwrap(), prior);
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let reopened: Saved =
            serde_json::from_slice(&fs::read(dir.join("state.json")).unwrap()).unwrap();
        assert_eq!(reopened.setup_library.unwrap().get(&doc.id).unwrap(), &doc);
        old.enabled = true;
        old.config = toml::to_string(&std::collections::BTreeMap::from([("setup", &doc)])).unwrap();
        assert!(save(&dir, &old).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn studio_direct_v3_upgrade_checks_both_pause_states_and_preserves_each_backup() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ug-v3-active-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut old = runtime(
            include_str!("../examples/layers-profile.toml").into(),
            dir.clone(),
        )
        .saved;
        let state = dir.join("state.json");
        let signals = dir.join("state.before-signals.json");
        let system = dir.join("state.before-system-metrics.json");
        let doc: SetupDocument =
            serde_json::from_str(include_str!("../examples/system-dashboard.json")).unwrap();
        // A selected profile can contain a setup that isn't in the library.
        let mut next = old.clone();
        next.config =
            toml::to_string(&std::collections::BTreeMap::from([("setup", &doc)])).unwrap();
        assert_eq!(required_setup_version(&next).unwrap(), 3);
        for (before, after) in [(true, false), (false, true)] {
            old.enabled = before;
            next.enabled = after;
            save(&dir, &old).unwrap();
            let bytes = fs::read(&state).unwrap();
            assert!(save(&dir, &next).unwrap_err().to_string().contains("Pause"));
            assert_eq!(fs::read(&state).unwrap(), bytes);
            assert!(!signals.exists() && !system.exists());
        }
        next.enabled = false;
        let original = fs::read(&state).unwrap();
        fs::create_dir(&system).unwrap();
        assert!(save(&dir, &next).is_err());
        assert_eq!(fs::read(&state).unwrap(), original);
        assert_eq!(fs::read(&signals).unwrap(), original);
        fs::remove_dir(&system).unwrap();
        save(&dir, &next).unwrap();
        for backup in [&signals, &system] {
            assert_eq!(fs::read(backup).unwrap(), original);
            assert_eq!(
                fs::metadata(backup).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        // A later upgrade after rollback must preserve the first snapshots.
        old.config.push_str("\n# Restored profile\n");
        save(&dir, &old).unwrap();
        let later = fs::read(&state).unwrap();
        assert_ne!(original, later);
        save(&dir, &next).unwrap();
        assert_eq!(fs::read(&signals).unwrap(), original);
        assert_eq!(fs::read(&system).unwrap(), original);
        for prefix in ["state.before-signals.", "state.before-system-metrics."] {
            assert!(fs::read_dir(&dir).unwrap().flatten().any(|entry| {
                entry.file_name().to_string_lossy().starts_with(prefix)
                    && fs::read(entry.path()).unwrap() == later
            }));
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saved_library_migrates_once_and_preflights_readable_total_size() {
        let dir = std::env::temp_dir().join(format!("ug-library-limit-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut runtime = runtime(
            include_str!("../examples/layers-profile.toml").into(),
            dir.clone(),
        );
        runtime.saved.setup_library = None;
        let original_config = runtime.saved.config.clone();
        initialize_library(&mut runtime.saved).unwrap();
        assert_eq!(runtime.library().unwrap().documents.len(), 1);
        assert_eq!(runtime.saved.config, original_config);
        runtime.saved.setup_library = Some(SetupLibrary::default());
        initialize_library(&mut runtime.saved).unwrap();
        assert!(
            runtime.library().unwrap().documents.is_empty(),
            "an intentionally empty library is not repopulated"
        );
        save(&dir, &runtime.saved).unwrap();
        let before = fs::read(dir.join("state.json")).unwrap();
        runtime.saved.config = "x".repeat(LIMIT as usize);
        assert!(save(&dir, &runtime.saved).is_err());
        assert_eq!(fs::read(dir.join("state.json")).unwrap(), before);
        assert!(serde_json::from_slice::<Saved>(&before).is_ok());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn setup_json_and_cli_reject_unbounded_malformed_and_unknown_operations() {
        assert!(read_setup_json::<Vec<LayerEdit>>(&b"not json"[..]).is_err());
        assert!(read_setup_json::<Vec<LayerEdit>>(&b"[{\"op\":\"unknown\"}]"[..]).is_err());
        assert!(
            read_setup_json::<Vec<LayerEdit>>(
                &vec![b' '; underglow::setup::MAX_DOCUMENT_BYTES + 1][..]
            )
            .is_err()
        );
        assert!(crate::Cli::try_parse_from(["underglow", "control", "setup", "edit"]).is_err());
        assert!(
            crate::Cli::try_parse_from([
                "underglow",
                "control",
                "setup",
                "edit",
                "--expected-revision",
                "0"
            ])
            .is_ok()
        );
    }

    #[test]
    fn persistence_failure_leaves_saved_config_and_compiled_preview_untouched() {
        let dir = std::env::temp_dir().join(format!("ug-edit-atomic-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut runtime = runtime(
            include_str!("../examples/layers-profile.toml").into(),
            dir.clone(),
        );
        save(&dir, &runtime.saved).unwrap();
        let before_disk = fs::read(dir.join("state.json")).unwrap();
        let before = runtime.saved.config.clone();
        let info = underglow::device::DeviceInfo::synthetic_80he();
        let layout = underglow::layout::KeyboardLayout::for_device(&info);
        let ctx = crate::render::RenderContext {
            info: &info,
            layout: &layout,
            brightness: 255,
            palette: PaletteName::Ocean,
            tick: 0,
            animation_seconds: 0.0,
        };
        let frame = runtime
            .preview
            .setup
            .as_ref()
            .unwrap()
            .render(&ctx, Duration::from_secs(1));
        // create_new fails before rename; the previous durable snapshot stays valid.
        fs::write(
            dir.join(format!(".state-{}.tmp", std::process::id())),
            "occupied",
        )
        .unwrap();
        let err = runtime.action(Action::SetupEdit {
            expected_revision: 0,
            edits: vec![LayerEdit::Remove {
                id: "matrix".into(),
            }],
        });
        assert!(err.is_err());
        assert_eq!(runtime.saved.config, before);
        assert_eq!(fs::read(dir.join("state.json")).unwrap(), before_disk);
        assert_eq!(
            runtime
                .preview
                .setup
                .as_ref()
                .unwrap()
                .render(&ctx, Duration::from_secs(1)),
            frame
        );
        assert_eq!(runtime.config.setup.as_ref().unwrap().revision, 0);
        assert!(runtime.active.is_none());
        assert!(!runtime.saved.enabled);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn canonical_profiles_reject_hidden_overlays_and_hot_edit_without_acquiring_sdk() {
        let text = format!(
            "{}\n{}",
            include_str!("../examples/layers-profile.toml"),
            r#"
[[notifications]]
id = 'never-start-command'
duration_seconds = 1
zones = ['function']
[notifications.signal]
kind = 'command-pulse'
command = ['/nonexistent-command-must-not-run']
[[automation.rules]]
id = 'condition'
source = 'pi'
mode = 'while-state'
scene = 'red'
[automation.scenes.red]
color = [255, 0, 0]
zones = ['function']
"#
        );
        assert!(
            validate(&text)
                .err()
                .unwrap()
                .to_string()
                .contains("legacy notifications or automation.rules")
        );
        let mut value: toml::Value = toml::from_str(&text).unwrap();
        value.as_table_mut().unwrap().remove("notifications");
        assert!(
            validate(&toml::to_string(&value).unwrap())
                .err()
                .unwrap()
                .to_string()
                .contains("automation.rules")
        );
        value["automation"].as_table_mut().unwrap().remove("rules");
        let config = validate(&toml::to_string(&value).unwrap()).unwrap();
        let mut signal = crate::build_config_signal(&config).unwrap();
        let mut document = config.setup.clone().unwrap();
        document.layers[0].renderer = underglow::setup::Renderer::Effect {
            effect: crate::effects::EffectKind::Aurora,
            palette: None,
            speed: 100,
        };
        let candidate = CompiledSetup::compile(&document).unwrap();
        let sources = crate::ingress::SharedSources::default();
        let observation = sources.observe(0).unwrap();
        editable_runtime(&mut *signal, &candidate)
            .unwrap()
            .reconfigure(
                candidate,
                &observation.snapshot,
                &observation.events,
                observation.now,
            );
        let mut analog = document.clone();
        analog.layers[0].renderer = underglow::setup::Renderer::Reactive {
            effect: underglow::reactive::ReactiveKind::Afterimage,
            palette: None,
        };
        assert!(
            editable_runtime(&mut *signal, &CompiledSetup::compile(&analog).unwrap())
                .err()
                .unwrap()
                .to_string()
                .contains("Pause")
        );
        let mut legacy =
            crate::signals::StaticEffectSignal::new(crate::effects::EffectKind::Matrix);
        assert!(
            editable_runtime(&mut legacy, &CompiledSetup::compile(&document).unwrap())
                .err()
                .unwrap()
                .to_string()
                .contains("legacy")
        );
        // Dormant automation scene definitions cannot wrap the canonical setup.
        assert!(!signal.finished());
    }

    #[test]
    fn explicit_first_setup_adoption_clears_legacy_visuals_only_after_atomic_save() {
        let dir = std::env::temp_dir().join(format!("ug-library-adopt-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let text = "effect='matrix'\n[signal]\nkind='command-pulse'\ncommand=['/must-not-run-dormant-base']\n[[notifications]]\nid='hidden-command'\nduration_seconds=1\nzones=['function']\n[notifications.signal]\nkind='command-pulse'\ncommand=['/must-not-run-hidden-notification']\n[[automation.rules]]\nid='hidden-red'\nsource='pi'\nmode='while-state'\nscene='red'\n[automation.scenes.red]\ncolor=[255,0,0]\n";
        let migrated = crate::migration::migrate(text).unwrap();
        assert_eq!(migrated.config, text, "automatic fallback is byte-for-byte");
        assert!(migrated.warning.is_some());
        let mut runtime = runtime(text.into(), dir.clone());
        let before_library = runtime.library().unwrap().clone();
        save(&dir, &runtime.saved).unwrap();
        let before_disk = fs::read(dir.join("state.json")).unwrap();
        let document = setup_library::starter(
            setup_library::Starter::Blank,
            "mine".into(),
            "My empty stack".into(),
        )
        .unwrap();
        runtime.saved.enabled = true;
        assert!(
            runtime
                .action(Action::SetupReplace {
                    expected_revision: 0,
                    document: document.clone()
                })
                .is_err()
        );
        runtime.saved.enabled = false;
        fs::write(
            dir.join(format!(".state-{}.tmp", std::process::id())),
            "occupied",
        )
        .unwrap();
        assert!(
            runtime
                .action(Action::SetupReplace {
                    expected_revision: 0,
                    document: document.clone()
                })
                .is_err()
        );
        assert_eq!(runtime.saved.config, text);
        assert_eq!(runtime.library().unwrap(), &before_library);
        assert_eq!(fs::read(dir.join("state.json")).unwrap(), before_disk);
        runtime
            .action(Action::SetupReplace {
                expected_revision: 0,
                document,
            })
            .unwrap();
        assert!(runtime.config.notifications.is_empty());
        assert!(runtime.config.automation.rules.is_empty());
        assert!(runtime.config.automation.scenes.contains_key("red"));
        assert!(runtime.config.setup.as_ref().unwrap().layers.is_empty());
        assert!(
            !runtime.config.runs_commands(),
            "dormant legacy command providers are not effective"
        );
        assert!(
            runtime
                .config
                .signal
                .as_ref()
                .unwrap()
                .command_pulse
                .command[0]
                .contains("dormant-base")
        );
        assert!(runtime.active.is_none() && runtime.connectors.is_none());
        assert!(!runtime.saved.enabled);
        let info = underglow::device::DeviceInfo::synthetic_80he();
        let layout = underglow::layout::KeyboardLayout::for_device(&info);
        let ctx = crate::render::RenderContext {
            info: &info,
            layout: &layout,
            brightness: 255,
            palette: crate::render::PaletteName::Heat,
            tick: 0,
            animation_seconds: 0.0,
        };
        let mut signal = crate::build_config_signal(&runtime.config).unwrap();
        signal.initialize().unwrap(); // Empty declarative stack: no analog or RGB SDK.
        assert_eq!(signal.render(&ctx), crate::render::Frame::black());
        assert!(signal.composition(&ctx).1.is_empty());
        signal.shutdown(false).unwrap();
        assert!(
            runtime.preview(MetricSnapshot::default()).unwrap()["rgb"]
                .as_array()
                .unwrap()
                .iter()
                .all(|channel| channel == 0)
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn every_builtin_preset_starts_at_full_brightness() {
        for visualization in underglow::catalog::all() {
            let name = visualization.id;
            let config = validate(&preset(name).unwrap()).unwrap();
            assert_eq!(
                config.brightness, visualization.defaults.brightness,
                "{name}"
            );
            assert_eq!(config.speed, visualization.defaults.speed, "{name}");
            assert_eq!(config.fps, visualization.defaults.fps, "{name}");
            assert_eq!(config.palette, visualization.defaults.palette, "{name}");
        }
        assert!(preset("unknown").is_err());
    }

    #[test]
    fn catalog_presets_preserve_legacy_effective_configuration() {
        for name in [
            "ripples",
            "comet",
            "rainbow",
            "breath",
            "matrix",
            "focus-cockpit",
        ] {
            let old = match name {
                "ripples" => "schema_version=1\npalette='ocean'\nbrightness=255\nfps=30\ncontinuous=true\n[signal]\nkind='ripples'\n".into(),
                "focus-cockpit" => "schema_version=1\ncontinuous=true\n[signal]\nkind='focus-cockpit'\n".into(),
                effect => format!("schema_version=1\ncontinuous=true\n[signal]\nkind='static-effect'\neffect='{effect}'\n"),
            };
            let old = validate(&old).unwrap();
            let new = validate(&preset(name).unwrap()).unwrap();
            assert_eq!((new.brightness, new.fps, new.speed), (255, 30, 100));
            assert_eq!(new.palette, old.palette, "{name}");
            assert_eq!(new.effect, old.effect, "{name}");
            assert_eq!(new.continuous, old.continuous, "{name}");
            assert_eq!(new.seconds, old.seconds, "{name}");
            assert_eq!(new.signal_config().kind, old.signal_config().kind, "{name}");
            assert_eq!(
                new.signal_config().effect,
                old.signal_config().effect,
                "{name}"
            );
            assert_eq!(
                new.signal_config().ripples,
                old.signal_config().ripples,
                "{name}"
            );
        }
    }

    #[test]
    fn catalog_is_the_cli_preset_allowlist() {
        for visualization in underglow::catalog::all() {
            let parsed = crate::Cli::try_parse_from([
                "underglow",
                "control",
                "select",
                "--preset",
                visualization.id,
            ]);
            assert_eq!(
                parsed.is_ok(),
                visualization.selectable,
                "{}",
                visualization.id
            );
        }
        assert!(
            crate::Cli::try_parse_from(["underglow", "control", "select", "--preset", "unknown",])
                .is_err()
        );
    }

    #[test]
    fn strict_hex_and_cli_conflicts() {
        assert_eq!(parse_hex_color("#00aAFF").unwrap(), [0, 170, 255]);
        assert_eq!(parse_hex_color("000000").unwrap(), [0; 3]);
        for value in ["fff", "0x123456", " 123456", "1234567", "gg0000", "é1234"] {
            assert!(parse_hex_color(value).is_err(), "{value}");
        }
        assert!(
            crate::Cli::try_parse_from(["ws", "control", "settings", "--ripple-color", "abcdef"])
                .is_ok()
        );
        assert!(
            crate::Cli::try_parse_from([
                "ws",
                "control",
                "settings",
                "--ripple-color",
                "abcdef",
                "--ripple-palette"
            ])
            .is_err()
        );
        let old: Action = serde_json::from_str(r#"{"action":"settings","brightness":42}"#).unwrap();
        assert!(matches!(
            old,
            Action::Settings {
                ripple_palette: false,
                ripple_color: None,
                ..
            }
        ));
        assert!(
            serde_json::from_str::<Action>(r#"{"action":"settings","ripple_color":[256,0,0]}"#)
                .is_err()
        );
    }

    fn runtime(text: String, dir: PathBuf) -> Runtime {
        let sources = crate::ingress::SharedSources::default();
        let config = validate(&text).unwrap();
        Runtime {
            commands: Default::default(),
            preview: LivePreview::new(&config, &sources.observe(0).unwrap()).unwrap(),
            next_preview: Instant::now(),
            sources,
            connectors: None,
            connections: ConnectionRegistry::default(),
            config,
            saved: Saved {
                schema_version: 1,
                enabled: false,
                api_activation: Default::default(),
                config: text.clone(),
                _dev_starter_migrated: false,
                migration_warning: None,
                setup_library: Some(SetupLibrary {
                    documents: validate(&text).unwrap().setup.into_iter().collect(),
                    ..Default::default()
                }),
            },
            dir,
            sdk: None,
            active: None,
            last_error: None,
            release_failed: false,
            retry_attempt: 0,
            retry_at: None,
            next_frame: Instant::now(),
            healthy_since: Instant::now(),
        }
    }

    #[test]
    fn canonical_control_preview_uses_shared_stack_without_resuming_or_publishing() {
        let text = include_str!("../examples/layers-profile.toml").to_string();
        let mut runtime = runtime(text, PathBuf::from("/unused/offline-preview-test"));
        let before = runtime.sources.observe(0).unwrap().snapshot;
        let result = runtime.preview(MetricSnapshot::default()).unwrap();
        assert_eq!(result["base_effect"], "setup");
        assert_eq!(runtime.status().mode, "setup");
        assert!(!runtime.saved.enabled);
        assert!(runtime.active.is_none());
        assert!(runtime.connectors.is_none());
        assert_eq!(before, runtime.sources.observe(0).unwrap().snapshot);
        let doc = runtime.config.setup.as_ref().unwrap();
        let pure = underglow::layer_runtime::CompiledSetup::compile(doc).unwrap();
        let info = underglow::device::DeviceInfo::synthetic_80he();
        let layout = underglow::layout::KeyboardLayout::for_device(&info);
        // Static effects depend on elapsed, but black top keys are exact.
        for name in ["F1", "F3"] {
            let coord = underglow::key_targets::canonical_coord(name).unwrap();
            let offset = (usize::from(coord.row) * 21 + usize::from(coord.column)) * 3;
            assert_eq!(
                &result["rgb"].as_array().unwrap()[offset..offset + 3],
                &[
                    serde_json::json!(0),
                    serde_json::json!(0),
                    serde_json::json!(0)
                ]
            );
        }
        // At a fixed supplied clock, control preview and pure preview are exact.
        let mut registry = underglow::external::Registry::default();
        let config = &runtime.config;
        let observation = preview_observation(&mut registry, 0, 0);
        let mut preview = LivePreview::new(config, &observation).unwrap();
        let actual = preview.frame(config, Duration::from_secs(2));
        let ctx = underglow::render::RenderContext {
            info: &info,
            layout: &layout,
            brightness: config.brightness,
            palette: config.palette,
            tick: 0,
            animation_seconds: 999.0,
        };
        assert_eq!(
            actual["rgb"],
            serde_json::json!(pure.render(&ctx, Duration::from_secs(2)).as_bytes())
        );
    }

    #[test]
    fn cpu_meter_control_preview_shares_pixels_and_reports_missing_samples() {
        use underglow::meter::MetricSample;
        let doc: SetupDocument =
            serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
        let text = toml::to_string(&std::collections::BTreeMap::from([("setup", &doc)])).unwrap();
        let mut runtime = runtime(text, PathBuf::from("/unused"));
        let missing = runtime.preview(MetricSnapshot::default()).unwrap();
        assert_eq!(missing["meters"]["meter"]["health"], "unavailable");
        assert!(missing["meters"]["meter"]["value_bp"].is_null());
        let config = &runtime.config;
        let info = underglow::device::DeviceInfo::synthetic_80he();
        let layout = underglow::layout::KeyboardLayout::for_device(&info);
        let ctx = underglow::render::RenderContext {
            info: &info,
            layout: &layout,
            brightness: config.brightness,
            palette: config.palette,
            tick: 0,
            animation_seconds: 0.0,
        };
        let mut pure = CompiledSetup::compile(&doc).unwrap();
        let sample = MetricSnapshot::single(Metric::CpuUsage, MetricSample::ready(2500).unwrap());
        pure.set_metric_snapshot(sample);
        let actual = runtime.preview(sample).unwrap();
        assert_eq!(
            actual["rgb"],
            serde_json::json!(pure.render(&ctx, Duration::ZERO).as_bytes())
        );
        assert_eq!(
            actual["meters"]["meter"],
            serde_json::json!({
                "signal_id":"load", "signal_name":"CPU usage", "health":"ready",
                "value_bp":2500, "normalized_bp":2500, "lit_count":3,
            })
        );
        assert!(runtime.active.is_none() && !runtime.saved.enabled);
    }

    #[test]
    fn canonical_control_preview_fades_match_live_runtime_with_final_global_cap() {
        use underglow::external::{Payload, Registry};
        let mut config = validate(include_str!("../examples/layers-profile.toml")).unwrap();
        config.brightness = 64;
        let doc = serde_json::from_value(serde_json::json!({"schema_version":1,"id":"fades","name":"Fades","layers":[
            {"id":"base","name":"Base","renderer":{"kind":"solid","color":[255,0,0]},"target":{"kind":"whole"}},
            {"id":"status","name":"Status","blend":"add","transition":{"duration_ms":100},"renderer":{"kind":"solid","color":[0,0,255]},"target":{"kind":"whole"},
             "variants":[{"id":"working","name":"Working","activation":{"kind":"while-state","source":"pi","state":"working"},"renderer":{"kind":"solid","color":[255,0,0]}}]}
        ]})).unwrap();
        config.setup = Some(doc);
        let mut registry = Registry::default();
        let observation = preview_observation(&mut registry, 0, 0);
        let mut preview = LivePreview::new(&config, &observation).unwrap();
        let mut pure =
            underglow::layer_runtime::CompiledSetup::compile(config.setup.as_ref().unwrap())
                .unwrap();
        pure.baseline(&observation.snapshot, observation.now);
        let info = underglow::device::DeviceInfo::synthetic_80he();
        let layout = underglow::layout::KeyboardLayout::for_device(&info);
        let ctx = underglow::render::RenderContext {
            info: &info,
            layout: &layout,
            brightness: 64,
            palette: config.palette,
            tick: 0,
            animation_seconds: 0.0,
        };
        pure.prepare_render(&ctx, Duration::ZERO);
        assert_eq!(
            preview.frame(&config, Duration::ZERO)["rgb"],
            serde_json::json!(pure.render(&ctx, Duration::ZERO).as_bytes())
        );
        publish_preview(
            &mut registry,
            "a",
            1,
            Payload::State {
                state: "working".into(),
                ttl_ms: 1000,
            },
            100,
        );
        for (now, color) in [(100, [64, 0, 64]), (150, [64, 0, 32]), (200, [64, 0, 0])] {
            let observation = preview_observation(&mut registry, 0, now);
            preview.observe(&observation);
            pure.observe(&observation.snapshot, &observation.events, observation.now);
            pure.prepare_render(&ctx, observation.now);
            let before = registry.snapshot();
            let actual = preview.frame(&config, observation.now);
            assert_eq!(
                actual["rgb"],
                serde_json::json!(pure.render(&ctx, observation.now).as_bytes())
            );
            assert_eq!(
                pure.render(&ctx, observation.now)
                    .get_coord(layout.keys()[0].coord),
                underglow::render::Color::new(color[0], color[1], color[2])
            );
            assert_eq!(registry.snapshot(), before);
        }
    }

    #[test]
    fn canonical_control_preview_reads_condition_facts_without_replaying_old_events() {
        use underglow::external::{Payload, Registry};
        use underglow::setup::{Activation, Renderer, Target};
        let mut config = validate(include_str!("../examples/layers-profile.toml")).unwrap();
        let doc = config.setup.as_mut().unwrap();
        doc.layers.truncate(2);
        doc.layers[1].target = Target::Whole {};
        doc.layers[1].brightness = 255;
        doc.layers[1].renderer = Renderer::Solid { color: [255, 0, 0] };
        doc.layers[1].activation = Activation::OnEvent {
            source: "pi".into(),
            instance: None,
            event: "done".into(),
            duration_ms: 100,
        };
        let mut registry = Registry::default();
        publish_preview(
            &mut registry,
            "a",
            1,
            Payload::Event {
                event: "done".into(),
                ttl_ms: 1000,
            },
            0,
        );
        let mut preview =
            LivePreview::new(&config, &preview_observation(&mut registry, 0, 0)).unwrap();
        let first = preview.frame(&config, Duration::ZERO);
        assert!(
            preview_colors(&first, underglow::layout::Zone::Alpha)
                .iter()
                .any(|c| *c != [255, 0, 0])
        );
        publish_preview(
            &mut registry,
            "a",
            2,
            Payload::Event {
                event: "done".into(),
                ttl_ms: 1000,
            },
            1,
        );
        preview.observe(&preview_observation(
            &mut registry,
            preview.automation.event_cursor(),
            1,
        ));
        let active = preview.frame(&config, Duration::from_millis(1));
        assert!(
            preview_colors(&active, underglow::layout::Zone::Alpha)
                .iter()
                .all(|c| *c == [255, 0, 0])
        );
        preview.observe(&preview_observation(
            &mut registry,
            preview.automation.event_cursor(),
            101,
        ));
        let expired = preview.frame(&config, Duration::from_millis(101));
        assert!(
            preview_colors(&expired, underglow::layout::Zone::Alpha)
                .iter()
                .any(|c| *c != [255, 0, 0])
        );
    }

    fn preview_observation(
        registry: &mut underglow::external::Registry,
        cursor: u64,
        ms: u64,
    ) -> crate::ingress::Observation {
        let now = Duration::from_millis(ms);
        registry.expire(now).unwrap();
        crate::ingress::Observation {
            now,
            snapshot: registry.snapshot(),
            events: registry.events_since(cursor),
        }
    }

    fn publish_preview(
        registry: &mut underglow::external::Registry,
        instance: &str,
        sequence: u64,
        payload: underglow::external::Payload,
        ms: u64,
    ) {
        registry
            .apply(
                underglow::external::Message {
                    schema_version: 1,
                    source: "pi".into(),
                    instance: instance.into(),
                    sequence,
                    payload,
                },
                Duration::from_millis(ms),
            )
            .unwrap();
    }

    fn preview_colors(frame: &serde_json::Value, zone: underglow::layout::Zone) -> Vec<[u64; 3]> {
        let info = underglow::device::DeviceInfo::synthetic_80he();
        underglow::layout::KeyboardLayout::for_device(&info)
            .keys()
            .iter()
            .filter(|key| key.zone == zone)
            .map(|key| {
                let index = (usize::from(key.coord.row) * 21 + usize::from(key.coord.column)) * 3;
                std::array::from_fn(|channel| frame["rgb"][index + channel].as_u64().unwrap())
            })
            .collect()
    }

    #[test]
    fn live_preview_composes_real_rules_with_independent_instances_and_clock() {
        use underglow::external::{Payload, Registry};
        use underglow::layout::Zone;
        let config = validate(include_str!(
            "../tests/fixtures/legacy_external_profile.toml"
        ))
        .unwrap();
        let mut registry = Registry::default();
        let mut preview =
            LivePreview::new(&config, &preview_observation(&mut registry, 0, 0)).unwrap();
        publish_preview(
            &mut registry,
            "a",
            1,
            Payload::State {
                state: "working".into(),
                ttl_ms: 1000,
            },
            0,
        );
        publish_preview(
            &mut registry,
            "b",
            1,
            Payload::State {
                state: "idle".into(),
                ttl_ms: 3000,
            },
            0,
        );
        preview.observe(&preview_observation(
            &mut registry,
            preview.automation.event_cursor(),
            0,
        ));
        let first = preview.frame(&config, Duration::ZERO);
        assert!(
            preview_colors(&first, Zone::Function)
                .iter()
                .any(|c| c[2] > 100 && c[2] > c[1] * 2)
        );
        assert_eq!(first["schema_version"], 1);
        assert_eq!(
            first["rgb"].as_array().unwrap().len(),
            underglow::render::FRAME_BYTES
        );
        preview.observe(&preview_observation(
            &mut registry,
            preview.automation.event_cursor(),
            700,
        ));
        let moving = preview.frame(&config, Duration::from_millis(700));
        assert_ne!(
            preview_colors(&first, Zone::Alpha),
            preview_colors(&moving, Zone::Alpha),
            "Matrix must keep advancing"
        );
        assert_ne!(
            preview_colors(&first, Zone::Function),
            preview_colors(&moving, Zone::Function),
            "working sweep must keep advancing"
        );
        // Expiring the working instance exposes the other session's idle strip.
        preview.observe(&preview_observation(
            &mut registry,
            preview.automation.event_cursor(),
            1000,
        ));
        let idle = preview.frame(&config, Duration::from_millis(1000));
        assert!(
            preview_colors(&idle, Zone::Function)
                .iter()
                .all(|c| *c == [0, 25, 33])
        );
        publish_preview(
            &mut registry,
            "b",
            2,
            Payload::Event {
                event: "finished".into(),
                ttl_ms: 2500,
            },
            1000,
        );
        preview.observe(&preview_observation(
            &mut registry,
            preview.automation.event_cursor(),
            1000,
        ));
        let finished = preview.frame(&config, Duration::from_millis(1000));
        assert!(
            preview_colors(&finished, Zone::Function)
                .iter()
                .any(|c| c[1] > 100 && c[1] > c[2] * 2)
        );
        // Heartbeats do not restart timed alerts; profile changes baseline them away.
        let mut switched =
            LivePreview::new(&config, &preview_observation(&mut registry, 0, 1100)).unwrap();
        let switched_frame = switched.frame(&config, Duration::from_millis(1100));
        assert_eq!(
            preview_colors(&switched_frame, Zone::Function),
            preview_colors(&idle, Zone::Function)
        );
        preview.observe(&preview_observation(
            &mut registry,
            preview.automation.event_cursor(),
            3000,
        ));
        let expired = preview.frame(&config, Duration::from_millis(3000));
        assert!(expired["overlay_keys"].as_array().unwrap().is_empty());
        // A reconnect reads the current state; it does not create a new runtime.
        preview.observe(&preview_observation(
            &mut registry,
            preview.automation.event_cursor(),
            3100,
        ));
        assert!(
            preview.frame(&config, Duration::from_millis(3100))["overlay_keys"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn live_preview_never_builds_configured_command_providers_or_mutates_pause() {
        let config = "effect='matrix'\n[signal]\nkind='command-pulse'\ncommand=['/missing-provider-must-not-run']\n".to_owned();
        let mut runtime = runtime(config, std::env::temp_dir());
        let before = runtime.saved.config.clone();
        assert_eq!(
            runtime.preview(MetricSnapshot::default()).unwrap()["base_effect"],
            "matrix"
        );
        assert_eq!(runtime.status().state, "paused");
        assert!(!runtime.saved.enabled);
        assert!(runtime.active.is_none());
        assert!(runtime.last_error.is_none());
        assert_eq!(runtime.saved.config, before);
    }

    fn colors(base: Option<[u8; 3]>, ripple: Option<[u8; 3]>, reset: bool) -> Action {
        Action::Settings {
            brightness: None,
            palette: None,
            fps: None,
            speed: None,
            ripple_base_color: base,
            ripple_color: ripple,
            ripple_palette: reset,
        }
    }

    #[test]
    fn speed_updates_are_persistent_validated_and_atomic() {
        let dir = std::env::temp_dir().join(format!("wooting-speed-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut rt = runtime(preset("matrix").unwrap(), dir.clone());
        let settings = |speed| Action::Settings {
            speed: Some(speed),
            brightness: Some(73),
            palette: None,
            fps: None,
            ripple_base_color: None,
            ripple_color: None,
            ripple_palette: false,
        };
        rt.action(settings(50)).unwrap();
        assert_eq!(rt.status().speed, 50);
        let before = fs::read(dir.join("state.json")).unwrap();
        for invalid in [0, 9, 401, u32::MAX] {
            assert!(rt.action(settings(invalid)).is_err());
            assert_eq!(rt.status().speed, 50);
            assert_eq!(fs::read(dir.join("state.json")).unwrap(), before);
        }
        let saved: Saved = serde_json::from_slice(&before).unwrap();
        let config = validate(&saved.config).unwrap();
        assert_eq!(config.speed, 50);
        assert_eq!(config.brightness, 73);
        assert_eq!(config.fps, 30);
        assert!(!saved.enabled);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn colors_persist_reset_and_preserve_configuration() {
        let dir = std::env::temp_dir().join(format!("wooting-ripple-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for header in [
            "[signal]\nkind='ripples'\n[signal.ripples]",
            "[extension]\nkind='ripples'\n[extension.ripples]",
            "[[sources]]\nid='keys'\ntype='ripples'\n[sources.ripples]",
        ] {
            let text = format!("brightness=73\n{header}\nanalog_sdk_path='/test/analog.dylib'\n");
            let mut rt = runtime(text, dir.clone());
            rt.action(colors(Some([0; 3]), Some([120, 255, 255]), false))
                .unwrap();
            assert_eq!(rt.status().ripple_base_color, Some([0; 3]));
            let saved: Saved =
                serde_json::from_str(&fs::read_to_string(dir.join("state.json")).unwrap()).unwrap();
            let config = validate(&saved.config).unwrap();
            assert_eq!(config.brightness, 73);
            assert_eq!(
                config.signal_config().ripples.ripple_color,
                Some([120, 255, 255])
            );
            assert_eq!(
                config.signal_config().ripples.analog_sdk_path,
                Some(PathBuf::from("/test/analog.dylib"))
            );
            rt.action(colors(None, Some([255, 0, 0]), false)).unwrap();
            assert_eq!(rt.status().ripple_base_color, Some([0; 3]));
            let before = rt.saved.config.clone();
            assert!(rt.action(colors(Some([1; 3]), None, true)).is_err());
            assert_eq!(rt.saved.config, before);
            rt.action(colors(None, None, true)).unwrap();
            assert_eq!(rt.status().ripple_color, None);
            assert_eq!(rt.status().ripple_base_color, None);
        }
        let mut rt = runtime(preset("comet").unwrap(), dir.clone());
        let before = rt.saved.config.clone();
        assert!(rt.action(colors(Some([1; 3]), None, false)).is_err());
        assert_eq!(rt.saved.config, before);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn live_color_hook_reaches_wrapped_programs_without_initialization() {
        let notification = "[[notifications]]\nid='timer'\nduration_seconds=5\nzones=['function']\nstatuses=['break']\n[notifications.signal]\nkind='focus-cockpit'\n";
        for source in [
            "[signal]\nkind='ripples'\n",
            "[[sources]]\nid='keys'\ntype='ripples'\n[scenes.unused]\neffect='comet'\n",
        ] {
            let config = validate(&format!("{source}{notification}")).unwrap();
            let mut signal = crate::build_config_signal(&config).unwrap();
            let info = crate::preview::preview_device();
            let layout = crate::layout::KeyboardLayout::for_device(&info);
            let ctx = crate::render::RenderContext {
                animation_seconds: 0.0,
                info: &info,
                layout: &layout,
                brightness: 255,
                palette: PaletteName::Ocean,
                tick: 0,
            };
            assert_eq!(signal.render(&ctx), crate::render::Frame::black());
            signal.set_ripple_colors(Some([0, 32, 64]), Some([120, 255, 255]));
            assert_eq!(
                signal.render(&ctx).get_coord(layout.keys()[0].coord),
                crate::render::Color::new(0, 32, 64)
            );
            signal.set_ripple_colors(None, None);
            assert_eq!(signal.render(&ctx), crate::render::Frame::black());
        }
    }

    #[test]
    fn ripple_color_config_rejects_invalid_arrays() {
        for color in ["[1,2]", "[1,2,3,4]", "[256,0,0]", "[-1,0,0]", "'ffffff'"] {
            assert!(
                validate(&format!(
                    "[signal]\nkind='ripples'\n[signal.ripples]\nbase_color={color}"
                ))
                .is_err(),
                "accepted {color}"
            );
        }
    }
}
