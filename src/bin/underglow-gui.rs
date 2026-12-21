//! Optional native controller. All engine/service work happens in subprocesses, never SDK calls.
use clap::Parser;
use eframe::egui;
#[path = "gui/brand.rs"]
mod brand;
#[path = "gui/connections_screen.rs"]
mod connections_screen;
#[path = "gui/connectors.rs"]
mod connectors;
#[path = "gui/devpreview.rs"]
mod devpreview;
#[path = "gui/preview.rs"]
mod gui_preview;
#[cfg(test)]
#[path = "gui/navigation_tests.rs"]
mod navigation_tests;
#[cfg(test)]
#[path = "gui/secondary_flow_tests.rs"]
mod secondary_flow_tests;
#[path = "gui/setup_behavior.rs"]
mod setup_behavior;
#[path = "gui/setup_coverage.rs"]
mod setup_coverage;
#[path = "gui/setup_editor.rs"]
mod setup_editor;
#[path = "gui/setup_explanation.rs"]
mod setup_explanation;
#[path = "gui/setup_inspector.rs"]
mod setup_inspector;
#[path = "gui/setup_library_panel.rs"]
mod setup_library_panel;
#[path = "gui/setup_preview.rs"]
mod setup_preview;
#[path = "gui/setup_targets.rs"]
mod setup_targets;
#[path = "gui/setup_workflow.rs"]
mod setup_workflow;
#[cfg(test)]
#[path = "gui/setup_workflow_tests.rs"]
mod setup_workflow_tests;
#[path = "gui/sharing_panel.rs"]
mod sharing_panel;
#[cfg(test)]
#[path = "gui/visual_keyboard_tests.rs"]
mod visual_keyboard_tests;
#[cfg(test)]
#[path = "gui/workspace_journey_tests.rs"]
mod workspace_journey_tests;
#[cfg(test)]
#[path = "gui/workspace_snapshots.rs"]
mod workspace_snapshots;
#[cfg(test)]
#[path = "gui/workspace_test_ui.rs"]
mod workspace_test_ui;
#[cfg(test)]
#[path = "gui/workspace_tests.rs"]
mod workspace_tests;
use brand::{ACCENT, BG, BORDER, INK, MUTED, SURFACE, card, configure_style};
use serde::Deserialize;
use std::{
    ffi::OsString,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use underglow::catalog;

const PALETTES: &[&str] = &["wooting", "cyberpunk", "ocean", "heat", "terminal"];

#[derive(Parser)]
#[command(about = "Native controller for the sibling underglow engine")]
struct Args {
    /// Use a separate engine state directory (disables system service controls).
    #[arg(long)]
    state_dir: Option<PathBuf>,
}

#[derive(Clone, Debug, Deserialize)]
struct Status {
    schema_version: u32,
    state: String,
    enabled: bool,
    mode: String,
    brightness: u8,
    palette: String,
    fps: u32,
    #[serde(default)]
    speed: Option<u32>,
    #[serde(default)]
    ripple_base_color: Option<[u8; 3]>,
    #[serde(default)]
    ripple_color: Option<[u8; 3]>,
    last_error: Option<String>,
    retry_attempt: u32,
    #[serde(default)]
    migration_warning: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SetupEnvelope {
    revision: u64,
    document: Option<underglow::setup::SetupDocument>,
}

#[derive(Debug, Deserialize)]
struct Reply {
    ok: bool,
    error: Option<String>,
    status: Option<Status>,
    #[serde(default)]
    diagnostics: Option<serde_json::Value>,
    #[serde(default)]
    setup: Option<SetupEnvelope>,
    #[serde(default)]
    library: Option<setup_library_panel::Report>,
}

fn parse_reply(bytes: &[u8]) -> Result<Reply, String> {
    let reply: Reply =
        serde_json::from_slice(bytes).map_err(|e| format!("Invalid engine response: {e}"))?;
    if reply.status.as_ref().is_some_and(|s| s.schema_version != 1) {
        return Err(
            "Unsupported engine status schema; install matching CLI and GUI versions".into(),
        );
    }
    if reply
        .library
        .as_ref()
        .is_some_and(|report| report.schema_version != 1)
    {
        return Err(
            "Unsupported setup library schema; install matching CLI and GUI versions".into(),
        );
    }
    if reply
        .diagnostics
        .as_ref()
        .is_some_and(|value| value["schema_version"] != 1)
    {
        return Err(
            "Unsupported connector diagnostics schema; install matching CLI and GUI versions"
                .into(),
        );
    }
    Ok(reply)
}

/// Secret registry payload travels over bounded stdin, never helper argv or logs.
fn connections_input(
    revision: u64,
    registry: &underglow::connection_registry::ConnectionRegistry,
) -> Result<Vec<u8>, String> {
    if registry.revision != revision {
        return Err("Connection revision conflict; private draft retained".into());
    }
    registry
        .validate()
        .map_err(|_| "Invalid connection configuration (private details withheld)".to_string())?;
    let input = serde_json::to_vec(registry)
        .map_err(|_| "Cannot encode connection configuration".to_string())?;
    if input.len() >= underglow::connection_registry::MAX_REGISTRY_BYTES {
        return Err("Connections exceed 256 KiB".into());
    }
    Ok(input)
}

#[derive(Clone)]
enum Action {
    LibraryList,
    LibraryUpdate {
        revision: u64,
        mutation: underglow::setup_library::LibraryMutation,
    },
    ConnectionsShow,
    ConnectionsReplace {
        revision: u64,
        registry: underglow::connection_registry::ConnectionRegistry,
    },
    SetupShow,
    SetupReplace {
        revision: u64,
        document: underglow::setup::SetupDocument,
    },
    Control(Vec<OsString>),
    DiagnosticsPreview(Vec<OsString>),
    StartEngine,
    Service(String),
}

impl Action {
    fn is_status(&self) -> bool {
        matches!(self, Self::ConnectionsShow)
            || matches!(self, Self::Control(args) if args.len() == 1 && args[0] == "status")
    }
}

impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Channel errors and assertions must not print secret-bearing payloads.
        f.write_str(match self {
            Self::LibraryList => "LibraryList",
            Self::LibraryUpdate { .. } => "LibraryUpdate",
            Self::ConnectionsShow => "ConnectionsShow",
            Self::ConnectionsReplace { .. } => "ConnectionsReplace(<private>)",
            Self::SetupShow => "SetupShow",
            Self::SetupReplace { .. } => "SetupReplace",
            Self::Control(_) => "Control",
            Self::DiagnosticsPreview(_) => "DiagnosticsPreview",
            Self::StartEngine => "StartEngine",
            Self::Service(_) => "Service",
        })
    }
}

#[derive(Clone)]
struct Backend {
    directory: PathBuf,
    state_dir: Option<PathBuf>,
}

impl Backend {
    fn bundled_app(&self) -> bool {
        cfg!(target_os = "macos")
            && self
                .directory
                .file_name()
                .is_some_and(|name| name == "MacOS")
            && self
                .directory
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|name| name == "Contents")
    }

    fn command(&self, action: &Action) -> Command {
        let service = matches!(action, Action::Service(_));
        let name = if service {
            "underglow-service"
        } else {
            "underglow"
        };
        let mut command = Command::new(
            self.directory
                .join(format!("{name}{}", std::env::consts::EXE_SUFFIX)),
        );
        match action {
            Action::LibraryList | Action::LibraryUpdate { .. } => {
                command.arg("control");
                if let Some(directory) = &self.state_dir {
                    command.arg("--state-dir").arg(directory);
                }
                command.arg("library");
                if let Action::LibraryUpdate { revision, .. } = action {
                    command.args(["update", "--expected-revision", &revision.to_string()]);
                } else {
                    command.arg("list");
                }
            }
            Action::ConnectionsShow | Action::ConnectionsReplace { .. } => {
                command.arg("control");
                if let Some(directory) = &self.state_dir {
                    command.arg("--state-dir").arg(directory);
                }
                command.arg("connections");
                if let Action::ConnectionsReplace { revision, .. } = action {
                    command.args(["replace", "--expected-revision", &revision.to_string()]);
                } else {
                    command.arg("show");
                }
            }
            Action::SetupShow | Action::SetupReplace { .. } => {
                command.arg("control");
                if let Some(directory) = &self.state_dir {
                    command.arg("--state-dir").arg(directory);
                }
                command.arg("setup");
                match action {
                    Action::SetupShow => {
                        command.arg("show");
                    }
                    Action::SetupReplace { revision, .. } => {
                        command.args(["replace", "--expected-revision", &revision.to_string()]);
                    }
                    _ => unreachable!(),
                }
            }
            Action::DiagnosticsPreview(args) => {
                command.arg("diagnostics").args(args);
            }
            Action::Service(verb) => {
                command.arg(verb);
            }
            Action::StartEngine | Action::Control(_) => {
                command.arg(if matches!(action, Action::StartEngine) {
                    "engine"
                } else {
                    "control"
                });
                if let Some(directory) = &self.state_dir {
                    command.arg("--state-dir").arg(directory);
                }
                if let Action::Control(args) = action {
                    command.args(args);
                }
            }
        }
        command.stdin(Stdio::null());
        command
    }

    fn runtime_directory(&self) -> Result<PathBuf, String> {
        let directory = if let Some(path) = &self.state_dir {
            path.clone()
        } else {
            let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
            if cfg!(target_os = "macos") {
                PathBuf::from(home).join("Library/Application Support/wooting-signals/runtime")
            } else {
                std::env::var_os("XDG_STATE_HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from(home).join(".local/state"))
                    .join("wooting-signals")
            }
        };
        Ok(directory)
    }

    fn engine_log(&self) -> Result<(PathBuf, std::fs::File), String> {
        let directory = self.runtime_directory()?;
        let result = (|| -> std::io::Result<_> {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(&directory)?;
            let metadata = std::fs::symlink_metadata(&directory)?;
            if !metadata.is_dir() || metadata.file_type().is_symlink() {
                return Err(std::io::Error::other(
                    "log directory must be a real private directory",
                ));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700))?;
            }
            let path = directory.join("engine.log");
            if std::fs::symlink_metadata(&path)
                .is_ok_and(|m| !m.is_file() || m.file_type().is_symlink())
            {
                return Err(std::io::Error::other("engine.log must be a regular file"));
            }
            let mut options = std::fs::OpenOptions::new();
            options.create(true).append(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let file = options.open(&path)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            }
            Ok((path, file))
        })();
        result.map_err(|e| format!("Cannot prepare private engine log: {e}"))
    }

    fn execute(&self, action: &Action) -> Result<String, String> {
        if matches!(action, Action::StartEngine)
            && std::env::var_os("WOOTING_DEV_SUPERVISED").is_some()
        {
            return Err(
                "The development watcher owns the engine; check its terminal output".into(),
            );
        }
        let mut command = self.command(action);
        if let Action::LibraryUpdate { mutation, .. } = action {
            let input = serde_json::to_vec(mutation).map_err(|error| error.to_string())?;
            if input.len() > underglow::setup::MAX_DOCUMENT_BYTES {
                return Err("Library input exceeds 256 KiB".into());
            }
            command.stdin(Stdio::piped());
            return run_with_timeout_input(command, Duration::from_secs(15), Some(input));
        }
        if let Action::ConnectionsReplace { revision, registry } = action {
            let input = connections_input(*revision, registry)?;
            command.stdin(Stdio::piped());
            return run_with_timeout_input(command, Duration::from_secs(15), Some(input)).map_err(
                |_| "Connections write failed; private draft retained. Refresh and retry.".into(),
            );
        }
        if let Action::SetupReplace { document, .. } = action {
            let input = serde_json::to_vec(document).map_err(|error| error.to_string())?;
            if input.len() > underglow::setup::MAX_DOCUMENT_BYTES {
                return Err("Setup exceeds 256 KiB".into());
            }
            command.stdin(Stdio::piped());
            return run_with_timeout_input(command, Duration::from_secs(15), Some(input));
        }
        if matches!(action, Action::StartEngine) {
            // The window owns neither the engine lifetime nor its console streams.
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                command.process_group(0);
            }
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                command.creation_flags(0x00000008 | 0x00000200);
            }
            let (log_path, log) = self.engine_log()?;
            let offset = log.metadata().map_err(|e| e.to_string())?.len();
            let mut child = command
                .stdout(Stdio::null())
                .stderr(Stdio::from(log))
                .spawn()
                .map_err(|e| format!("Cannot start sibling engine: {e}"))?;
            let deadline = Instant::now() + Duration::from_millis(250);
            while Instant::now() < deadline {
                if let Some(exit) = child.try_wait().map_err(|e| e.to_string())? {
                    use std::io::{Seek, SeekFrom};
                    let detail = (|| -> std::io::Result<String> {
                        let mut log = std::fs::File::open(&log_path)?;
                        log.seek(SeekFrom::Start(offset))?;
                        let mut text = String::new();
                        log.take(16 * 1024).read_to_string(&mut text)?;
                        Ok(text)
                    })()
                    .unwrap_or_default();
                    return Err(format!(
                        "Engine exited {exit}: {} (log: {})",
                        detail.trim(),
                        log_path.display()
                    ));
                }
                thread::sleep(Duration::from_millis(25));
            }
            // Reap eventual exit without tying engine lifetime or logging to the UI.
            thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(format!(
                "Engine start requested. Fresh state starts paused. Log: {}",
                log_path.display()
            ));
        }
        if matches!(action, Action::Service(_)) {
            // Native service maintenance can require several bounded launchctl calls.
            run_with_timeout(command, Duration::from_secs(30))
        } else {
            run_bounded(command)
        }
    }
}

fn read_pipe(mut pipe: impl Read) -> Vec<u8> {
    let mut bytes = Vec::new();
    let _ = (&mut pipe)
        // A registry plus health/status envelope can exceed the setup-only limit.
        .take(512 * 1024)
        .read_to_end(&mut bytes);
    bytes
}

fn run_bounded(command: Command) -> Result<String, String> {
    run_with_timeout(command, Duration::from_secs(15))
}

fn stop_helper(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn kill(pid: i32, signal: i32) -> i32;
        }
        // SAFETY: every bounded helper starts in a private process group whose
        // ID is its positive child PID. Negative PID addresses only that group.
        unsafe {
            kill(-(child.id() as i32), 9);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn run_with_timeout(command: Command, timeout: Duration) -> Result<String, String> {
    run_with_timeout_input(command, timeout, None)
}

fn run_with_timeout_input(
    mut command: Command,
    timeout: Duration,
    input: Option<Vec<u8>>,
) -> Result<String, String> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Cannot run sibling helper: {e}"))?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    // Never block the worker's timeout loop on a helper that stops reading stdin.
    let (input_send, input_result) = mpsc::channel();
    if let Some(input) = input {
        let mut stdin = child.stdin.take().expect("piped stdin");
        thread::spawn(move || {
            let _ = input_send.send(stdin.write_all(&input));
        });
    }
    let (out_send, out) = mpsc::channel();
    let (err_send, err) = mpsc::channel();
    thread::spawn(move || {
        let _ = out_send.send(read_pipe(stdout));
    });
    thread::spawn(move || {
        let _ = err_send.send(read_pipe(stderr));
    });
    let deadline = Instant::now() + timeout;
    let exit = loop {
        match child.try_wait() {
            Ok(Some(exit)) => break exit,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(25)),
            result => {
                stop_helper(&mut child);
                return Err(match result {
                    Err(e) => e.to_string(),
                    _ => format!("Helper timed out after {} ms", timeout.as_millis()),
                });
            }
        }
    };
    // A completed helper must not leave grandchildren holding its output pipes.
    stop_helper(&mut child);
    if let Ok(Err(error)) = input_result.try_recv() {
        return Err(format!("Cannot send setup: {error}"));
    }
    let stdout = out
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| "Timed out reading helper output".to_string())?;
    let stderr = err
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| "Timed out reading helper diagnostics".to_string())?;
    let stdout = String::from_utf8_lossy(&stdout).into_owned();
    let stderr = String::from_utf8_lossy(&stderr).into_owned();
    // Errors from the protocol are JSON even on a nonzero exit; preserve that body.
    if !stdout.trim().is_empty() {
        return Ok(stdout);
    }
    Err(format!("Helper exited {exit}: {}", stderr.trim()))
}

#[derive(Deserialize)]
struct ServiceReply {
    ok: bool,
    supported: bool,
    enabled: bool,
    running: bool,
    error: Option<String>,
}

fn service_summary(body: &str) -> Result<String, String> {
    let reply: ServiceReply =
        serde_json::from_str(body).map_err(|e| format!("Invalid service response: {e}"))?;
    Ok(format!(
        "{} · login {} · service {}{}",
        if reply.supported {
            "Supported"
        } else {
            "Unsupported platform"
        },
        if reply.enabled { "enabled" } else { "disabled" },
        if reply.running { "running" } else { "stopped" },
        reply
            .error
            .map(|e| format!(" · {e}"))
            .unwrap_or_else(|| if reply.ok {
                String::new()
            } else {
                " · request failed".into()
            })
    ))
}

struct Completion {
    action: Action,
    result: Result<String, String>,
}

// Resolve at startup so service isolation follows the same override as engine/control.
fn effective_state_dir(
    explicit: Option<PathBuf>,
    environment: Option<OsString>,
) -> Option<PathBuf> {
    explicit.or_else(|| environment.map(PathBuf::from))
}

#[cfg(target_os = "macos")]
struct MenuBar {
    _icon: tray_icon::TrayIcon,
    quitting: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(target_os = "macos")]
impl MenuBar {
    fn new(context: &egui::Context) -> Result<Self, Box<dyn std::error::Error>> {
        use tray_icon::menu::{Menu, MenuEvent, MenuItem};
        let development = std::env::var_os("WOOTING_DEV_SUPERVISED").is_some();
        let menu = Menu::new();
        let show = MenuItem::new("Open controller", true, None);
        let quit = MenuItem::new(
            if development {
                "Quit development session"
            } else {
                "Quit controller (leave engine running)"
            },
            true,
            None,
        );
        menu.append_items(&[&show, &quit])?;
        // Constructed by eframe's app creator on the AppKit main/event-loop thread.
        let icon = tray_icon::TrayIconBuilder::new()
            .with_title(if development { "UG Dev" } else { "UG" })
            .with_tooltip(if development {
                "Underglow — Dev"
            } else {
                "Underglow"
            })
            .with_menu(Box::new(menu))
            .build()?;
        let show_id = show.id().clone();
        let quit_id = quit.id().clone();
        let quitting = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let quit_flag = quitting.clone();
        let context = context.clone();
        // Wake egui directly: a hidden window cannot be relied on to poll menu events.
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if event.id == show_id {
                context.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                context.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                context.send_viewport_cmd(egui::ViewportCommand::Focus);
            } else if event.id == quit_id {
                quit_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                context.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            context.request_repaint();
        }));
        Ok(Self {
            _icon: icon,
            quitting,
        })
    }

    fn hide_on_close(&self, context: &egui::Context) {
        if context.input(|i| i.viewport().close_requested())
            && !self.quitting.load(std::sync::atomic::Ordering::SeqCst)
        {
            context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            context.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Editor,
    Connections,
}

struct Controller {
    #[cfg(target_os = "macos")]
    menu_bar: Option<MenuBar>,
    requests: Sender<Action>,
    replies: Receiver<Completion>,
    pending: bool,
    poll_pending: bool,
    queued_action: Option<Action>,
    status: Option<Status>,
    connected: bool,
    message: String,
    diagnostics: String,
    service: String,
    custom_state: bool,
    bundled_app: bool,
    preset: String,
    brightness: u8,
    palette: String,
    fps: u32,
    speed: u32,
    ripple_colors: RippleColors,
    ripple_colors_dirty: bool,
    settings_dirty: bool,
    config_path: String,
    trust_config: bool,
    last_poll: Instant,
    settings_open: bool,
    diagnostics_open: bool,
    dev_supervised: bool,
    dev_simulation: bool,
    keyboard_preview: gui_preview::KeyboardPreview,
    live_preview: Option<devpreview::Worker>,
    connector_panel: connectors::Panel,
    connections_panel: connections_screen::Panel,
    page: Page,
    last_connections: Instant,
    setup_editor: setup_editor::Editor,
    setup_library: setup_library_panel::Panel,
    setup_sharing: sharing_panel::Panel,
    setup_workflow: setup_workflow::Workflow,
    sharing_open: bool,
    legacy_controls: bool,
    pending_adoption: Option<Action>,
    adoption_approved: bool,
    live_sources: Option<setup_preview::LiveSourceWorker>,
    setup_checked: bool,
}

impl Controller {
    fn new(context: &egui::Context, backend: Backend) -> Self {
        configure_style(context);
        let default = catalog::default_preset();
        let (requests, incoming) = mpsc::channel::<Action>();
        let (outgoing, replies) = mpsc::channel();
        let repaint = context.clone();
        let custom_state = backend.state_dir.is_some();
        let bundled_app = backend.bundled_app();
        let live_sources = backend
            .runtime_directory()
            .ok()
            .map(|directory| setup_preview::LiveSourceWorker::start(directory, context.clone()));
        let live_preview = if std::env::var("WOOTING_DEV_SUPERVISED").as_deref() == Ok("1")
            && std::env::var("WOOTING_DEV_SIMULATION").as_deref() == Ok("1")
        {
            backend
                .state_dir
                .clone()
                .map(|dir| devpreview::Worker::start(dir, context.clone()))
        } else {
            None
        };
        thread::spawn(move || {
            while let Ok(action) = incoming.recv() {
                let result = backend.execute(&action);
                if outgoing.send(Completion { action, result }).is_err() {
                    break;
                }
                repaint.request_repaint();
            }
        });
        #[cfg(target_os = "macos")]
        let menu_bar = MenuBar::new(context)
            .map_err(|error| {
                eprintln!("Menu bar unavailable; use platform launcher: {error}");
            })
            .ok();
        Self {
            #[cfg(target_os = "macos")]
            menu_bar,
            requests,
            replies,
            pending: false,
            poll_pending: false,
            queued_action: None,
            status: None,
            connected: false,
            message: "Checking engine…".into(),
            diagnostics: String::new(),
            service: "Not checked".into(),
            custom_state,
            bundled_app,
            preset: default.id.into(),
            brightness: default.defaults.brightness,
            palette: default.defaults.palette.to_string(),
            fps: default.defaults.fps,
            speed: default.defaults.speed,
            ripple_colors: RippleColors::default(),
            ripple_colors_dirty: false,
            settings_dirty: false,
            config_path: String::new(),
            trust_config: false,
            last_poll: Instant::now() - Duration::from_secs(5),
            settings_open: false,
            diagnostics_open: false,
            dev_supervised: std::env::var_os("WOOTING_DEV_SUPERVISED").is_some(),
            dev_simulation: std::env::var_os("WOOTING_DEV_SIMULATION").is_some(),
            keyboard_preview: gui_preview::KeyboardPreview::default(),
            live_preview,
            connector_panel: connectors::Panel::default(),
            connections_panel: connections_screen::Panel::default(),
            page: Page::Editor,
            last_connections: Instant::now() - Duration::from_secs(10),
            setup_editor: setup_editor::Editor::default(),
            setup_library: setup_library_panel::Panel::default(),
            setup_sharing: sharing_panel::Panel::default(),
            setup_workflow: setup_workflow::Workflow::default(),
            sharing_open: false,
            legacy_controls: false,
            pending_adoption: None,
            adoption_approved: false,
            live_sources,
            setup_checked: false,
        }
    }

    fn dispatch(&mut self, action: Action) {
        if self.pending {
            return;
        }
        let poll = action.is_status();
        if self.poll_pending {
            if !poll {
                // Keep polling invisible, but never lose a click during a slow poll.
                self.queued_action = Some(action);
                self.pending = true;
            }
            return;
        }
        match self.requests.send(action) {
            Ok(()) => {
                self.poll_pending = poll;
                self.pending = !poll;
                self.last_poll = Instant::now();
            }
            Err(_) => {
                self.setup_workflow.abort();
                self.pending_adoption = None;
                self.adoption_approved = false;
                self.pending = false;
                self.message =
                    "Background worker stopped; draft retained. Reopen this window".into();
            }
        }
    }

    fn control(&mut self, args: &[&str]) {
        self.dispatch(Action::Control(args.iter().map(OsString::from).collect()));
    }

    fn receive(&mut self) {
        while let Ok(completion) = self.replies.try_recv() {
            if completion.action.is_status() {
                self.poll_pending = false;
                self.pending = self.queued_action.is_some();
            } else {
                self.pending = false;
            }
            // Leave an interactive interval even when the previous poll was slow.
            self.last_poll = Instant::now();
            if self.setup_workflow.owns(&completion.action) {
                let parsed = completion
                    .result
                    .and_then(|body| parse_reply(body.as_bytes()));
                if let Ok(reply) = &parsed {
                    if let Some(status) = &reply.status {
                        self.connected = true;
                        self.status = Some(status.clone());
                    }
                    if reply.ok
                        && let Some(report) = &reply.library
                    {
                        let _ = self.setup_library.receive(report.clone());
                    }
                } else {
                    self.connected = false;
                }
                self.run_workflow(|flow, view| {
                    flow.complete(
                        &completion.action,
                        parsed.as_ref().map_err(String::as_str),
                        view,
                    )
                });
                continue;
            }
            match completion.action {
                action @ (Action::LibraryList | Action::LibraryUpdate { .. }) => {
                    // List/Store imports are library-only; even an unexpected
                    // setup envelope must not replace a dirty editor draft.
                    let changes_current = !self.setup_editor.dirty
                        && matches!(
                            &action,
                            Action::LibraryUpdate {
                                mutation: underglow::setup_library::LibraryMutation::Switch { .. }
                                    | underglow::setup_library::LibraryMutation::Rename { .. },
                                ..
                            }
                        );
                    match completion
                        .result
                        .and_then(|body| parse_reply(body.as_bytes()))
                    {
                        Ok(reply) => {
                            if reply.ok {
                                self.message = "Saved setup library updated. Resume lighting explicitly when ready.".into();
                                if let Some(report) = reply.library {
                                    let _ = self.setup_library.receive(report);
                                }
                                if let Some(setup) = reply.setup.filter(|_| changes_current) {
                                    if setup.document.as_ref().map_or(0, |doc| doc.revision)
                                        == setup.revision
                                    {
                                        self.setup_editor.load(setup.document);
                                    } else {
                                        self.message = "Invalid setup revision envelope".into();
                                    }
                                }
                            } else {
                                self.message = reply.error.unwrap_or_else(|| {
                                    "Library request failed; draft retained".into()
                                });
                            }
                            if let Some(status) = reply.status {
                                self.status = Some(status);
                                self.connected = true;
                            }
                        }
                        Err(error) => self.message = error,
                    }
                }
                action @ (Action::ConnectionsShow | Action::ConnectionsReplace { .. }) => {
                    // Never place the secret-bearing registry JSON in generic diagnostics.
                    if let Action::ConnectionsReplace { registry, .. } = action {
                        self.connections_panel
                            .receive_replacement(&registry, completion.result);
                    } else {
                        self.connections_panel.receive_report(completion.result);
                    }
                    if let Some(registry) = self.connections_panel.capabilities() {
                        self.setup_editor.set_capabilities(registry);
                    }
                }
                action @ (Action::SetupShow | Action::SetupReplace { .. }) => {
                    self.setup_checked = true;
                    match completion
                        .result
                        .and_then(|body| parse_reply(body.as_bytes()))
                    {
                        Ok(reply) => {
                            if let Some(report) = reply.library {
                                let _ = self.setup_library.receive(report);
                            }
                            if reply.ok {
                                if let Some(setup) = reply.setup {
                                    if setup.document.as_ref().map_or(0, |doc| doc.revision)
                                        != setup.revision
                                    {
                                        self.message = "Invalid setup revision envelope".into();
                                    } else {
                                        match action {
                                            Action::SetupReplace { revision, document } => {
                                                if let Some(saved) = setup.document.filter(|saved| {
                                                    self.setup_editor.base_revision == revision
                                                        && revision.checked_add(1) == Some(saved.revision)
                                                        && underglow::setup_library::same_content(&document, saved)
                                                        && saved.validate().is_ok()
                                                }) {
                                                    self.setup_editor.acknowledge_persisted(Some(&document), saved);
                                                    self.message = "Saved. Resume lighting separately when ready.".into();
                                                } else {
                                                    self.message = "Unexpected save acknowledgement; draft retained. Reload the saved version or save a copy to recover.".into();
                                                }
                                            }
                                            _ if !self.setup_workflow.pending() => self.setup_editor.load(setup.document),
                                            _ => {}
                                        }
                                    }
                                } else {
                                    self.message = "Engine did not return a setup envelope".into();
                                }
                            } else {
                                self.message = reply.error.unwrap_or_else(|| {
                                    "Setup request failed; draft retained".into()
                                });
                                self.setup_editor.save_error(self.message.clone());
                            }
                            if let Some(status) = reply.status {
                                self.connected = true;
                                self.status = Some(status);
                            }
                        }
                        Err(error) => {
                            self.message = error.clone();
                            self.setup_editor.save_error(error);
                        }
                    }
                }
                Action::DiagnosticsPreview(_) => {
                    self.connector_panel.receive_preview(completion.result);
                }
                Action::Service(_) => {
                    self.service = completion
                        .result
                        .and_then(|body| service_summary(&body))
                        .unwrap_or_else(|e| e);
                }
                Action::StartEngine => {
                    self.message = completion.result.unwrap_or_else(|e| e);
                }
                Action::Control(args) => match completion.result.and_then(|body| {
                    self.diagnostics = body.clone();
                    parse_reply(body.as_bytes())
                }) {
                    Ok(reply) => {
                        if args.first().is_some_and(|arg| arg == "diagnostics") {
                            if let Some(diagnostics) = reply.diagnostics {
                                self.connector_panel.receive_live(diagnostics);
                            } else {
                                self.connector_panel
                                    .error(reply.error.clone().unwrap_or_else(|| {
                                        "Engine does not support connector diagnostics".into()
                                    }));
                            }
                        }
                        if reply.ok && args.first().is_some_and(|arg| arg == "settings") {
                            self.settings_dirty = false;
                            self.ripple_colors_dirty = false;
                        }
                        if reply.ok && args.first().is_some_and(|arg| arg == "select") {
                            self.setup_checked = false;
                        }
                        self.connected = reply.status.is_some();
                        self.message = reply.error.unwrap_or_else(|| {
                            if reply.ok {
                                "Engine connected".into()
                            } else {
                                "Engine request failed".into()
                            }
                        });
                        if let Some(status) = reply.status {
                            self.preset = status.mode.clone();
                            if !self.settings_dirty {
                                self.brightness = status.brightness;
                                self.palette = status.palette.clone();
                                self.fps = status.fps;
                                self.speed =
                                    status.speed.unwrap_or(underglow::animation::DEFAULT_SPEED);
                                self.ripple_colors = RippleColors::from_status(&status);
                            }
                            self.status = Some(status);
                        }
                    }
                    Err(error) => {
                        if args.first().is_some_and(|arg| arg == "diagnostics") {
                            self.connector_panel.error(error.clone());
                        }
                        self.connected = false;
                        self.message = error;
                    }
                },
            }
        }
        if !self.poll_pending
            && let Some(action) = self.queued_action.take()
        {
            self.pending = false;
            self.dispatch(action);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct RippleColors {
    enabled: bool,
    base: [u8; 3],
    ripple: [u8; 3],
}

impl Default for RippleColors {
    fn default() -> Self {
        Self {
            enabled: false,
            base: [0, 32, 64],
            ripple: [120, 255, 255],
        }
    }
}

impl RippleColors {
    fn from_status(status: &Status) -> Self {
        let defaults = Self::default();
        Self {
            enabled: status.ripple_base_color.is_some() || status.ripple_color.is_some(),
            base: status
                .ripple_base_color
                .unwrap_or(if status.ripple_color.is_some() {
                    [0; 3]
                } else {
                    defaults.base
                }),
            ripple: status.ripple_color.unwrap_or(defaults.ripple),
        }
    }
}

fn color_hex(color: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2])
}

fn effect_description(mode: &str) -> (&str, &str) {
    catalog::find(mode)
        .map(|v| (v.title, v.description))
        .unwrap_or(("Custom profile", "Your saved configuration"))
}

fn primary_label(connected: bool, enabled: bool) -> &'static str {
    if !connected {
        "Start engine"
    } else if enabled {
        "Pause lighting"
    } else {
        "Resume lighting"
    }
}

fn effect_card(ui: &mut egui::Ui, mode: &str, selected: bool, width: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 76.0), egui::Sense::click());
    let fill = if selected {
        ui.visuals().selection.bg_fill
    } else if response.hovered() {
        brand::RAISED
    } else {
        SURFACE
    };
    let outline = if selected || response.has_focus() {
        ACCENT
    } else if response.hovered() {
        BORDER
    } else {
        egui::Color32::TRANSPARENT
    };
    ui.painter().rect(
        rect,
        6,
        fill,
        egui::Stroke::new(1.0, outline),
        egui::StrokeKind::Inside,
    );
    let (title, detail) = effect_description(mode);
    let text_color = if ui.is_enabled() { INK } else { MUTED };
    ui.painter().text(
        rect.min + egui::vec2(16.0, 22.0),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(16.0),
        text_color,
    );
    ui.painter().text(
        rect.min + egui::vec2(16.0, 49.0),
        egui::Align2::LEFT_CENTER,
        detail,
        egui::FontId::proportional(11.0),
        MUTED,
    );
    if selected {
        ui.painter()
            .circle_filled(rect.right_top() + egui::vec2(-18.0, 22.0), 3.5, ACCENT);
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), selected, title)
    });
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl Controller {
    fn refresh_connections(&mut self) {
        self.last_connections = Instant::now();
        self.dispatch(Action::ConnectionsShow);
    }

    fn show_connections(&mut self, ui: &mut egui::Ui) {
        // Facts come from the shared read worker, not simulated preview scenarios.
        let sample = self
            .live_sources
            .as_ref()
            .and_then(|worker| worker.sample())
            .or_else(|| self.setup_editor.preview.sample().cloned());
        let live_preview = self.setup_editor.preview.mode == setup_preview::Mode::Live;
        if live_preview {
            self.setup_editor.preview.set_sample(sample.clone());
            self.setup_editor
                .preview
                .update(self.setup_editor.draft.as_ref(), self.brightness);
        } else {
            ui.small("Preview uses simulated input. Connections still shows observed facts; simulated selections are not source health.");
        }
        let request = self.connections_panel.show(
            ui,
            connections_screen::View {
                sample: sample.as_ref().map(|s| connections_screen::SourceSample {
                    snapshot: &s.snapshot,
                    events: &s.events,
                    now: s.extrapolated_now(),
                    stale: s.is_stale(),
                    generation: s.generation,
                }),
                setup: self.setup_editor.draft.as_ref(),
                runtime: live_preview
                    .then(|| self.setup_editor.preview.runtime())
                    .flatten(),
                connected: self.connected,
                busy: self.pending || self.poll_pending,
            },
        );
        match request {
            Some(connections_screen::Request::Refresh) => self.refresh_connections(),
            Some(connections_screen::Request::Replace { revision, registry }) => {
                self.dispatch(Action::ConnectionsReplace { revision, registry });
            }
            Some(connections_screen::Request::OpenLayer(id)) => {
                self.setup_editor.selected = Some(id);
                self.page = Page::Editor;
            }
            Some(connections_screen::Request::RepairBinding(repair)) => {
                let result = self
                    .connections_panel
                    .registry()
                    .ok_or_else(|| "Refresh Connections before repairing a binding".into())
                    .and_then(|registry| self.setup_editor.repair_sources(registry, &repair));
                self.connections_panel.binding_repaired(result);
            }
            None => {}
        }
    }

    fn workflow_view(&self) -> setup_workflow::View<'_> {
        let lighting = match self.status.as_ref().filter(|_| self.connected) {
            Some(status) if !status.enabled && status.state == "paused" => {
                setup_workflow::Lighting::Paused
            }
            Some(status) if status.enabled => setup_workflow::Lighting::Active,
            _ => setup_workflow::Lighting::Unknown,
        };
        setup_workflow::View {
            draft: self.setup_editor.draft.as_ref(),
            dirty: self.setup_editor.dirty,
            setup_revision: self.setup_editor.base_revision,
            connected: self.connected && self.setup_checked,
            busy: self.pending,
            lighting,
            library: self.setup_library.report.as_ref(),
        }
    }

    fn run_workflow(
        &mut self,
        request: impl FnOnce(
            &mut setup_workflow::Workflow,
            &setup_workflow::View<'_>,
        ) -> Result<setup_workflow::Update, String>,
    ) {
        let mut flow = std::mem::take(&mut self.setup_workflow);
        let update = request(&mut flow, &self.workflow_view());
        self.setup_workflow = flow;
        match update {
            Ok(update) => {
                if let Some(accepted) = update.accepted {
                    self.setup_editor
                        .acknowledge_persisted(accepted.expected_draft.as_ref(), accepted.document);
                }
                if let Some(document) = update.new_draft {
                    self.setup_editor.discard();
                    self.setup_editor.starter_draft(document);
                    self.setup_library.open = false;
                }
                if let Some(notice) = update.notice {
                    self.message = notice;
                }
                if let Some(action) = update.action {
                    self.message = match &action {
                        Action::SetupReplace { .. } => "Saving setup…",
                        Action::LibraryList => "Saved; refreshing setup library before opening…",
                        Action::LibraryUpdate { .. } => "Opening saved setup…",
                        _ => "Pausing lighting…",
                    }
                    .into();
                    self.dispatch_workflow(action);
                }
            }
            Err(error) => {
                self.pending_adoption = None;
                self.adoption_approved = false;
                self.message = error.clone();
                self.setup_editor.save_error(error);
            }
        }
        if !self.setup_workflow.pending() && self.setup_workflow.prompt().is_none() {
            self.adoption_approved = false;
        }
    }

    fn dispatch_workflow(&mut self, action: Action) {
        let replaces_visuals = matches!(
            &action,
            Action::SetupReplace { .. }
                | Action::LibraryUpdate {
                    mutation: underglow::setup_library::LibraryMutation::Switch { .. },
                    ..
                }
        ) || matches!(&action, Action::Control(args) if args.len() == 1 && args[0] == "pause");
        let adopting =
            self.setup_checked && self.setup_editor.applied.is_none() && replaces_visuals;
        if adopting && !self.adoption_approved {
            // Hold the exact workflow action BEFORE any pause, switch or Save.
            // Store/import copies never pass through this path.
            self.pending_adoption = Some(action);
            self.message = "Review setup adoption before changing existing lighting.".into();
        } else {
            self.dispatch(action);
        }
    }

    fn show_adoption_prompt(&mut self, context: &egui::Context) {
        if self.pending_adoption.is_none() {
            return;
        }
        let response = egui::Modal::new(egui::Id::new("legacy-setup-adoption"))
            .frame(egui::Frame::popup(&context.style()).inner_margin(16)).show(context, |ui| {
            ui.set_width((context.screen_rect().width() - 64.0).min(420.0));
            ui.heading("Replace legacy lighting with this setup?");
            ui.label("This replaces legacy notifications, automation rules and visuals in the engine's private snapshot. Unsupported legacy behavior is not carried into the new setup.");
            ui.label("Your original source file and machine-local Connections, credentials and trust remain unchanged. Lighting is never automatically resumed.");
            ui.horizontal_wrapped(|ui| {
                if ui.button("Confirm setup adoption").clicked()
                    && let Some(action) = self.pending_adoption.take() {
                    self.adoption_approved = true;
                    self.dispatch(action);
                }
                if ui.button("Cancel adoption").clicked() { self.cancel_adoption(); }
            });
        });
        if response.should_close() {
            self.cancel_adoption();
        }
    }

    fn cancel_adoption(&mut self) {
        self.pending_adoption = None;
        self.adoption_approved = false;
        self.setup_workflow.abort();
        self.message =
            "Adoption cancelled. Existing lighting and the local draft are unchanged.".into();
    }

    fn save_setup(&mut self) {
        self.run_workflow(|flow, view| flow.request_save(view));
    }

    fn show_workflow_prompt(&mut self, context: &egui::Context) {
        use setup_workflow::{DirtyChoice, Prompt};
        let Some(prompt) = self.setup_workflow.prompt() else {
            return;
        };
        let response = egui::Modal::new(egui::Id::new("setup-persistence-choice"))
            .frame(egui::Frame::popup(&context.style()).inner_margin(16)).show(context, |ui| {
            ui.set_width((context.screen_rect().width() - 64.0).min(420.0));
            match prompt {
                Prompt::DirtyReplacement => {
                    ui.heading("Unsaved changes");
                    ui.label("Save this draft before opening or creating another setup?");
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Save changes").clicked() {
                            self.run_workflow(|flow, view| flow.resolve_dirty(DirtyChoice::Save, view));
                        }
                        if ui.button("Discard changes").clicked() {
                            self.run_workflow(|flow, view| flow.resolve_dirty(DirtyChoice::Discard, view));
                        }
                        if ui.button("Cancel").clicked() {
                            self.run_workflow(|flow, view| flow.resolve_dirty(DirtyChoice::Cancel, view));
                        }
                    });
                }
                Prompt::PauseAndSave | Prompt::PauseAndOpen => {
                    ui.heading(if prompt == Prompt::PauseAndSave { "Pause lighting to save?" } else { "Pause lighting to open setup?" });
                    ui.label("This releases keyboard lighting. Saving or opening never resumes it.");
                    if self.setup_editor.applied.is_none() {
                        ui.label("Saving adopts this setup and replaces legacy notifications and automation rules. Source profiles and Connections stay unchanged.");
                    }
                    ui.horizontal_wrapped(|ui| {
                        let label = if prompt == Prompt::PauseAndSave { "Pause and save" } else { "Pause and open" };
                        if ui.button(label).clicked() {
                            self.run_workflow(|flow, view| flow.confirm_pause(view));
                        }
                        if ui.button("Cancel").clicked() { self.setup_workflow.cancel(); }
                    });
                }
            }
        });
        if response.should_close() {
            self.setup_workflow.cancel();
        }
    }

    fn show_setup_editor(&mut self, ui: &mut egui::Ui) {
        self.setup_editor.preview_brightness = Some(self.brightness);
        if let Some(worker) = &self.live_sources {
            self.setup_editor.preview.set_sample(worker.sample());
        }
        self.setup_editor.connection_notices =
            match (&self.setup_editor.draft, &self.setup_editor.selected) {
                (Some(document), Some(selected)) => {
                    let sample = self.setup_editor.preview.sample();
                    self.connections_panel.layer_notices(
                        document,
                        selected,
                        sample.map(|sample| connections_screen::SourceSample {
                            snapshot: &sample.snapshot,
                            events: &sample.events,
                            now: sample.extrapolated_now(),
                            stale: sample.is_stale(),
                            generation: sample.generation,
                        }),
                    )
                }
                _ => vec![],
            };
        ui.add_enabled_ui(!self.pending && !self.setup_workflow.pending(), |ui| {
            self.setup_editor.show_hosted(ui);
        });
        if let Some(source) = self.setup_editor.connection_request.take()
            && let Some(layer) = self.setup_editor.selected.clone()
        {
            self.connections_panel.focus(source, layer);
            self.page = Page::Connections;
            if !self.pending && self.last_connections.elapsed() >= Duration::from_secs(5) {
                self.refresh_connections();
            }
        }
    }

    fn show_setup_library(&mut self, ui: &mut egui::Ui) {
        use setup_library_panel::Intent;
        if self.setup_checked && self.setup_editor.applied.is_none() {
            ui.small("New setups stay local drafts until you confirm adoption. Existing lighting is unchanged.");
        }
        let intent = self.setup_library.show(
            ui,
            setup_library_panel::View {
                dirty: self.setup_editor.dirty,
                busy: self.pending
                    || self.setup_workflow.pending()
                    || self.setup_workflow.prompt().is_some(),
                connected: self.connected && self.setup_checked,
                draft_name: self
                    .setup_editor
                    .draft
                    .as_ref()
                    .map(|doc| doc.name.as_str()),
                setup_revision: self.setup_editor.base_revision,
            },
        );
        match intent {
            Some(Intent::Refresh) => self.dispatch(Action::LibraryList),
            Some(Intent::ReloadSaved) => self.run_workflow(|flow, view| {
                flow.request_destination(setup_workflow::Destination::ReloadSaved, view)
            }),
            Some(Intent::NameDraft(name)) => {
                if let Err(error) = self.setup_editor.name_draft(name) {
                    self.message = error;
                }
            }
            Some(Intent::SaveCopy(name)) => {
                let action = self.setup_workflow.save_copy(
                    &self.workflow_view(),
                    setup_library_panel::fresh_id(),
                    name,
                );
                match action {
                    Ok(action) => self.dispatch(action),
                    Err(error) => self.message = error,
                }
            }
            Some(Intent::NewDraft(template, name)) => {
                match underglow::setup_library::starter(
                    template,
                    setup_library_panel::fresh_id(),
                    name,
                ) {
                    Ok(document) => self.run_workflow(|flow, view| {
                        flow.request_destination(
                            setup_workflow::Destination::NewDraft(document),
                            view,
                        )
                    }),
                    Err(error) => self.message = error,
                }
            }
            Some(Intent::Update { revision, mutation }) => {
                if let underglow::setup_library::LibraryMutation::Switch { id, .. } = mutation {
                    self.run_workflow(|flow, view| {
                        flow.request_destination(setup_workflow::Destination::Saved(id), view)
                    });
                } else {
                    self.dispatch(Action::LibraryUpdate { revision, mutation });
                }
            }
            None => {}
        }
    }

    fn show_sharing(&mut self, context: &egui::Context) {
        let mut open = self.sharing_open;
        let bounds = context.screen_rect().shrink(16.0);
        egui::Window::new("Import and export setups")
            .frame(egui::Frame::window(&context.style()).inner_margin(16))
            .open(&mut open)
            .collapsible(false)
            .default_width(520.0)
            .max_width(bounds.width())
            .max_height(bounds.height() - 40.0)
            .constrain_to(bounds)
            .show(context, |ui| {
                if ui.button("Close sharing").clicked() {
                    self.sharing_open = false;
                }
                egui::ScrollArea::vertical()
                    .id_salt("sharing-body")
                    .max_height(ui.available_height())
                    .show(ui, |ui| {
                        let existing_ids = self
                            .setup_library
                            .report
                            .as_ref()
                            .map(|report| {
                                report
                                    .setups
                                    .iter()
                                    .map(|setup| setup.id.clone())
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default();
                        let candidate = self.setup_sharing.show(
                            ui,
                            sharing_panel::View {
                                applied: self.setup_editor.applied.as_ref(),
                                draft: self.setup_editor.draft.as_ref(),
                                registry: self.connections_panel.registry(),
                                existing_ids: &existing_ids,
                                can_store: self.connected
                                    && self.setup_checked
                                    && !self.pending
                                    && self.setup_library.report.is_some(),
                            },
                        );
                        if let Some(document) = candidate {
                            self.store_imported_copy(document);
                        }
                    });
            });
        self.sharing_open &= open;
    }

    fn store_imported_copy(&mut self, document: underglow::setup::SetupDocument) {
        let Some(report) = &self.setup_library.report else {
            return;
        };
        if !self.connected || !self.setup_checked || self.pending {
            return;
        }
        if report.setups.iter().any(|setup| setup.id == document.id)
            || self
                .setup_editor
                .applied
                .as_ref()
                .is_some_and(|setup| setup.id == document.id)
        {
            self.message = "Import requires a new local ID; existing setup retained".into();
            return;
        }
        if let Err(error) = underglow::layer_runtime::CompiledSetup::compile(&document) {
            self.message = error;
            return;
        }
        self.dispatch(Action::LibraryUpdate {
            revision: report.revision,
            mutation: underglow::setup_library::LibraryMutation::Store { document },
        });
    }

    fn ripple_preview_colors(&self) -> gui_preview::RippleColors {
        if !self.ripple_colors_dirty
            && let Some(status) = &self.status
        {
            return (status.ripple_base_color, status.ripple_color);
        }
        if self.ripple_colors.enabled {
            (
                Some(self.ripple_colors.base),
                Some(self.ripple_colors.ripple),
            )
        } else {
            (None, None)
        }
    }

    fn discard_settings(&mut self) {
        if let Some(status) = &self.status {
            self.brightness = status.brightness;
            self.palette = status.palette.clone();
            self.fps = status.fps;
            self.speed = status.speed.unwrap_or(underglow::animation::DEFAULT_SPEED);
            self.ripple_colors = RippleColors::from_status(status);
            self.settings_dirty = false;
            self.ripple_colors_dirty = false;
        }
    }

    fn apply_settings(&mut self) {
        let mut args = vec![
            "settings".into(),
            "--brightness".into(),
            self.brightness.to_string().into(),
            "--palette".into(),
            self.palette.clone().into(),
            "--fps".into(),
            self.fps.to_string().into(),
        ];
        if self.two_tone_available() && self.ripple_colors_dirty {
            if self.ripple_colors.enabled {
                args.extend([
                    "--ripple-base-color".into(),
                    color_hex(self.ripple_colors.base).into(),
                    "--ripple-color".into(),
                    color_hex(self.ripple_colors.ripple).into(),
                ]);
            } else {
                args.push("--ripple-palette".into());
            }
        }
        if self.speed_available() {
            args.extend(["--speed".into(), self.speed.to_string().into()]);
        }
        self.dispatch(Action::Control(args));
    }

    fn speed_available(&self) -> bool {
        underglow::animation::supports_speed(&self.preset)
            && self
                .status
                .as_ref()
                .is_none_or(|status| status.speed.is_some())
    }

    fn two_tone_available(&self) -> bool {
        catalog::find(&self.preset).is_some_and(|v| v.supports_two_tone)
    }

    fn palette_available(&self) -> bool {
        catalog::find(&self.preset).is_some_and(|v| v.palette_available(self.ripple_colors.enabled))
    }

    fn show_settings(&mut self, context: &egui::Context) {
        let mut open = self.settings_open;
        let bounds = context.screen_rect().shrink(16.0);
        egui::Window::new("Settings").open(&mut open).default_width(480.0)
            .frame(egui::Frame::window(&context.style()).inner_margin(16))
            .max_width(bounds.width()).max_height(bounds.height() - 40.0).constrain_to(bounds)
            .resizable(true).vscroll(true).show(context, |ui| {
            ui.heading("App settings");
            ui.small("Effects, brightness, palette and frame rate are on the lighting page.");
            ui.add_enabled_ui(!self.pending, |ui| {
                ui.separator();
                ui.label(egui::RichText::new("Startup").strong());
                ui.small("Closing this window leaves the engine running. Login startup is always opt-in.");
                #[cfg(target_os = "macos")]
                if self.menu_bar.is_some() { ui.small("Use the UG menu-bar item to reopen or quit the controller."); }
                ui.small("Enable login starts the background engine at your next login, not now. Disable login also stops the managed engine.");
                if self.custom_state { ui.small("Service controls are unavailable with a custom state directory."); }
                ui.add_enabled_ui(!self.custom_state, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (label, verb) in [("Check startup status", "status"), ("Enable login", "enable"), ("Disable login", "disable")] {
                            if ui.button(label).clicked() { self.dispatch(Action::Service(verb.into())); }
                        }
                    });
                });
                ui.small(&self.service);
                if self.bundled_app {
                    ui.separator();
                    ui.label(egui::RichText::new("Updates & removal").strong());
                    ui.small("Before replacing this app, stop its engines, then quit the controller. Login preference and saved settings are kept.");
                    ui.add_enabled_ui(!self.custom_state, |ui| {
                        if ui.button("Stop engines for update").clicked() {
                            self.dispatch(Action::Service("prepare-update".into()));
                        }
                        ui.collapsing("Remove this app", |ui| {
                            ui.small("First disable login and stop background engines, then quit and move the app to Trash. Saved profiles, settings, and logs are kept.");
                            if ui.button("Disable login & stop engines").clicked() {
                                self.dispatch(Action::Service("remove".into()));
                            }
                        });
                    });
                }
                ui.separator();
                ui.collapsing("Import a trusted profile", |ui| {
                    ui.colored_label(brand::WARNING, "Profiles can execute commands as your user.");
                    if ui.add(egui::TextEdit::singleline(&mut self.config_path).hint_text("/path/to/profile.toml").desired_width(f32::INFINITY)).changed() { self.trust_config = false; }
                    ui.checkbox(&mut self.trust_config, "I trust this file and its commands");
                    if self.setup_editor.dirty { ui.small("Persist the composition draft before replacing it with a legacy profile."); }
                    if ui.add_enabled(self.connected && !self.setup_editor.dirty && self.trust_config && !self.config_path.trim().is_empty(), egui::Button::new("Use profile")).clicked() {
                        let path = self.config_path.clone(); self.control(&["select", "--config", &path]);
                    }
                });
            });
            ui.separator();
            ui.collapsing("Advanced engine controls", |ui| {
                ui.small("The engine runs your lighting in the background. For everyday use, pause or resume on the lighting page.");
                ui.label(&self.message);
                if let Some(status) = &self.status {
                    ui.small(format!("{}{} · recovery attempt {}", if self.connected { "" } else { "Last seen: " }, status.state, status.retry_attempt));
                }
                ui.add_enabled_ui(!self.pending, |ui| {
                    if ui.button("Refresh status").clicked() { self.control(&["status"]); }
                    ui.add_enabled_ui(!self.custom_state, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for (label, verb) in [("Start managed service", "start"), ("Stop managed service", "stop")] {
                                if ui.button(label).clicked() { self.dispatch(Action::Service(verb.into())); }
                            }
                        });
                    });
                    if ui.add_enabled(self.connected && !self.dev_supervised, egui::Button::new("Stop standalone engine")).clicked() { self.control(&["stop"]); }
                    if self.dev_supervised { ui.small("The development watcher manages process lifetime. Use Ctrl-C in its terminal to stop the session."); }
                });
                ui.small("For a login-managed engine, use Stop managed service; stopping it directly may cause it to restart. Stopping a service keeps login enabled.");
            });
        });
        self.settings_open = open;
    }

    fn show_setup_browser(&mut self, context: &egui::Context) {
        let mut open = self.setup_library.open;
        let bounds = context.screen_rect().shrink(16.0);
        egui::Window::new("Setup browser")
            .frame(egui::Frame::window(&context.style()).inner_margin(16))
            .open(&mut open)
            .collapsible(false)
            .default_pos(bounds.min + egui::vec2(16.0, 16.0))
            .default_width(520.0)
            .max_width(bounds.width())
            .max_height(bounds.height() - 40.0)
            .constrain_to(bounds)
            .show(context, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Close setup browser").clicked() {
                        self.setup_library.open = false;
                    }
                    if ui.button("Share setups").clicked() {
                        self.sharing_open = true;
                        self.setup_library.open = false;
                    }
                });
                ui.small("Browsing does not change your draft or keyboard lighting. Open explicitly; unsaved drafts get Save / Discard / Cancel.");
                // Keep dismissal reachable even when a picker scrolls its selection into view.
                egui::ScrollArea::vertical()
                    .id_salt("setup-browser-body")
                    .max_height(ui.available_height())
                    .show(ui, |ui| self.show_setup_library(ui));
            });
        self.setup_library.open &= open;
    }

    fn show_diagnostics(&mut self, context: &egui::Context) {
        let mut open = self.diagnostics_open;
        let bounds = context.screen_rect().shrink(16.0);
        egui::Window::new("Diagnostics")
            .frame(egui::Frame::window(&context.style()).inner_margin(16))
            .open(&mut open)
            .default_width(520.0)
            .max_width(bounds.width())
            .max_height(bounds.height() - 40.0)
            .constrain_to(bounds)
            .vscroll(true)
            .show(context, |ui| {
                if ui.button("Close diagnostics").clicked() {
                    self.diagnostics_open = false;
                }
                if let Some(request) = self.connector_panel.show(ui, self.connected, self.pending) {
                    match request {
                        connectors::Request::Refresh => self.control(&["diagnostics"]),
                        connectors::Request::Preview(args) => {
                            self.dispatch(Action::DiagnosticsPreview(args))
                        }
                    }
                }
                ui.collapsing("Engine protocol response", |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.diagnostics)
                            .code_editor()
                            .interactive(false)
                            .desired_rows(10)
                            .desired_width(f32::INFINITY),
                    );
                });
            });
        self.diagnostics_open &= open;
    }

    /// Paint only: separated from transport polling for hardware-free UI tests.
    fn show_lighting(&mut self, context: &egui::Context) {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(12)).show(context, |ui| {
            ui.horizontal(|ui| {
                ui.visuals_mut().widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
                ui.label(egui::RichText::new("underglow").size(18.0).strong());
                ui.add_space(12.0);
                ui.selectable_value(&mut self.page, Page::Editor, "Editor");
                if ui.selectable_value(&mut self.page, Page::Connections, "Connections").clicked()
                    && self.last_connections.elapsed() >= Duration::from_secs(5) { self.refresh_connections(); }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Settings").clicked() { self.settings_open = true; }
                    if ui.button("Diagnostics").clicked() { self.diagnostics_open = true; }
                });
            });
            let enabled = self.connected && self.status.as_ref().is_some_and(|s| s.enabled);
            let state = if self.dev_simulation { "Simulation · hardware disabled" } else if !self.connected { "Engine offline" } else {
                match self.status.as_ref().map(|s| s.state.as_str()) {
                    Some("active") => "Lighting active", Some("retrying") => "Reconnecting",
                    Some("error") => "Needs attention", Some("paused") => "Paused · keyboard in control", _ => "Keyboard lighting",
                }
            };
            ui.horizontal(|ui| {
                let title = self.setup_editor.draft.as_ref().map(|doc| doc.name.as_str())
                    .unwrap_or_else(|| effect_description(&self.preset).0);
                // Reserve measured control budgets before laying out long setup names.
                let output_width = if self.dev_simulation { 140.0 } else { 158.0 };
                let width = (ui.available_width() - output_width - 200.0).max(100.0);
                let kind = if self.setup_editor.draft.is_some() { "Current setup" } else { "Legacy profile" };
                let switcher = ui.allocate_ui_with_layout(egui::vec2(width, 32.0),
                    egui::Layout::left_to_right(egui::Align::Center).with_main_align(egui::Align::Min), |ui| {
                    ui.visuals_mut().widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
                    // Bound text independently of the caret, while retaining a
                    // normal labelled Button for focus, accessibility and activation.
                    let text: egui::WidgetText = egui::RichText::new(title).size(20.0).strong().into();
                    let galley = text.into_galley(ui, Some(egui::TextWrapMode::Truncate),
                        (width - 40.0).max(1.0), egui::TextStyle::Button);
                    ui.add(egui::Button::new(galley).min_size(egui::vec2(width, 32.0)))
                }).inner;
                let caret = switcher.rect.right_center() + egui::vec2(-15.0, 0.0);
                for (start, end) in [((-4.0, -2.0), (0.0, 2.0)), ((0.0, 2.0), (4.0, -2.0))] {
                    ui.painter().line_segment([
                        caret + egui::vec2(start.0, start.1), caret + egui::vec2(end.0, end.1),
                    ], egui::Stroke::new(1.5, MUTED));
                }
                if switcher.on_hover_text(format!("{kind}: {title}\nChange setup: browse, create or open a setup. Browsing never replaces this draft.")).clicked() {
                    self.setup_library.open = true;
                }
                let saving = self.setup_workflow.pending();
                ui.label(egui::RichText::new(if saving { "Pending…" } else if self.setup_editor.dirty { "Unsaved changes" }
                    else if self.setup_editor.draft.is_some() { "Saved" } else { "Legacy profile" }).small().color(MUTED));
                if self.setup_editor.draft.is_some() {
                    let can_save = self.setup_editor.dirty && self.connected && self.setup_checked
                        && !self.pending && !self.setup_workflow.pending() && self.setup_workflow.prompt().is_none()
                        && self.workflow_view().lighting != setup_workflow::Lighting::Unknown;
                    let button = egui::Button::new(egui::RichText::new("Save").color(if can_save { BG } else { INK }))
                        .min_size(egui::vec2(56.0, 30.0));
                    let button = if can_save { button.fill(ACCENT) } else { button };
                    if ui.add_enabled(can_save, button)
                        .on_hover_text(if !self.connected { "Engine offline: local edits remain available. Reconnect to save." } else { "Save this draft. Active lighting requires explicit Pause and save." }).clicked() {
                        self.save_setup();
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let saved = self.setup_editor.applied.as_ref().map(|doc| doc.name.as_str()).unwrap_or("legacy profile");
                    let context = format!("Keyboard lighting: {state}\nPhysical output uses saved: {saved}\n{}\nSaving never enables or resumes lighting.", self.message);
                    if self.dev_simulation {
                        // Label layout is left-to-right inside the trailing slot;
                        // a bare Label in an RTL row can paint beyond its right edge.
                        ui.allocate_ui_with_layout(egui::vec2(140.0, 30.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new("Hardware disabled").small().color(MUTED)).on_hover_text(context);
                        });
                    } else {
                        let label = if self.dev_supervised && !self.connected { "Waiting for engine" }
                            else { primary_label(self.connected, enabled) };
                        let button = egui::Button::new(egui::RichText::new(label).color(brand::state_color(self.connected, false, self.status.as_ref().map(|s| s.state.as_str())))).min_size(egui::vec2(140.0, 30.0));
                        if ui.add_enabled(!self.pending && !self.setup_workflow.pending() && self.setup_workflow.prompt().is_none() && !self.dev_simulation && (self.connected || !self.dev_supervised), button).on_hover_text(context).clicked() {
                            if !self.connected { self.dispatch(Action::StartEngine); }
                            else { self.control(&[if enabled { "pause" } else { "resume" }]); }
                        }
                    }
                });
            });
            // Routine transport chatter belongs in output details. Unknown notices and
            // errors stay visible: never infer severity by searching message text.
            let routine = matches!(self.message.as_str(), "" | "Engine connected" | "Checking engine…");
            let error = self.status.as_ref().and_then(|s| s.last_error.as_ref());
            if error.is_some() || !routine {
                let message = error.map_or_else(|| self.message.clone(), |error| {
                    format!("{} · {}{error}", self.message, if self.connected { "Engine: " } else { "Last seen: " })
                });
                ui.add(egui::Label::new(egui::RichText::new(&message).small().color(brand::WARNING)).truncate()).on_hover_text(message);
            }
            brand::divider(ui);
            if self.page == Page::Connections {
                egui::ScrollArea::vertical().id_salt("connections").auto_shrink([false, false])
                    .show(ui, |ui| self.show_connections(ui));
            } else if self.setup_editor.draft.is_some() {
                // No outer ScrollArea: each workspace pane owns its own bounded viewport.
                self.show_setup_editor(ui);
            } else {
                egui::ScrollArea::vertical().id_salt("legacy-editor").auto_shrink([false, false]).show(ui, |ui| {
                    if !self.setup_checked { ui.small("Loading canonical setup from engine…"); }
                    if self.setup_checked {
                        ui.heading("Keep existing lighting or begin a setup");
                        ui.label("Your current profile uses legacy behavior. Nothing changes until you choose and confirm a replacement.");
                    } else {
                        ui.heading("Choose a setup to edit");
                        ui.label("Saved setup details are unavailable. You can begin a local draft without changing existing lighting.");
                    }
                    ui.horizontal_wrapped(|ui| {
                        if self.setup_checked && ui.button("Keep current behavior").clicked() { self.legacy_controls = true; }
                        if ui.button("Begin new setup").clicked() { self.setup_library.open = true; }
                    });
                    if let Some(warning) = self.status.as_ref().and_then(|s| s.migration_warning.as_ref()) {
                        ui.collapsing("Legacy compatibility details", |ui| { ui.label(warning); });
                    }
                    if !self.legacy_controls { return; }
                    ui.small("Existing whole-profile controls. Beginning a new setup leaves this behavior intact until confirmed adoption.");
                ui.small("Legacy compatibility view · whole-preset controls");
                card().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Lighting controls").size(18.0).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add_enabled(self.settings_dirty && self.connected && !self.pending, egui::Button::new("Apply changes")).clicked() { self.apply_settings(); }
                        });
                    });
                    ui.add_enabled_ui(self.connected && !self.pending, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Brightness");
                            let slider_width = (ui.available_width() - 70.0).max(120.0);
                            ui.spacing_mut().slider_width = slider_width;
                            self.settings_dirty |= ui.add(egui::Slider::new(&mut self.brightness, 0..=255).show_value(false)).changed();
                            ui.label(format!("{}%", (u32::from(self.brightness) * 100 + 127) / 255));
                        });
                        if self.two_tone_available() {
                            let mut changed = ui.checkbox(&mut self.ripple_colors.enabled, "Two-tone ripple").changed();
                            if self.ripple_colors.enabled {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label("Base color");
                                    changed |= ui.color_edit_button_srgb(&mut self.ripple_colors.base).changed();
                                    ui.small(color_hex(self.ripple_colors.base));
                                    ui.label("Ripple color");
                                    changed |= ui.color_edit_button_srgb(&mut self.ripple_colors.ripple).changed();
                                    ui.small(color_hex(self.ripple_colors.ripple));
                                });
                                ui.small("Keys stay lit in the base color; presses send waves of the ripple color. Black base restores a dark idle keyboard.");
                            }
                            self.settings_dirty |= changed;
                            self.ripple_colors_dirty |= changed;
                        }
                        if self.palette_available() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Palette");
                            for (palette, label) in PALETTES.iter().zip(["Wooting", "Neon", "Ocean", "Ember", "Terminal"]) {
                                if ui.selectable_label(self.palette == *palette, label).clicked() {
                                    self.palette = (*palette).into(); self.settings_dirty = true;
                                }
                            }
                        });
                        } else if let Some(note) = gui_preview::fixed_color_note(&self.preset) {
                            ui.small(note);
                        }
                        if self.speed_available() {
                            ui.horizontal(|ui| {
                                ui.label("Speed");
                                ui.spacing_mut().slider_width = (ui.available_width() - 110.0).max(120.0);
                                self.settings_dirty |= ui.add(egui::Slider::new(&mut self.speed, 10..=400).suffix("%")).changed();
                            });
                            ui.small("100% = calm default pace. Speed is independent of FPS.");
                        }
                        ui.horizontal(|ui| {
                            ui.label("Frame rate");
                            ui.spacing_mut().slider_width = (ui.available_width() - 110.0).max(120.0);
                            self.settings_dirty |= ui.add(egui::Slider::new(&mut self.fps, 1..=120).suffix(" FPS")).changed();
                        });
                        ui.small("Frame rate controls how often lighting is rendered. More FPS uses more CPU.");
                        ui.horizontal(|ui| {
                            if ui.add_enabled(self.settings_dirty, egui::Button::new("Discard changes")).clicked() { self.discard_settings(); }
                            ui.label(egui::RichText::new(if self.settings_dirty { "Unapplied changes" } else { "Saved" }).small().color(MUTED));
                        });
                    });
                });
                ui.add_space(8.0);
                card().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(effect_description(&self.preset).0).size(18.0).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(egui::RichText::new(catalog::find(&self.preset).map_or("PREVIEW UNAVAILABLE", |v| v.preview_label())).size(10.0).color(MUTED));
                        });
                    });
                    let ripple_colors = self.ripple_preview_colors();
                    let live = self.live_preview.as_ref().map(|worker| worker.latest());
                    self.keyboard_preview.live = if !self.settings_dirty {
                        live.as_ref().and_then(|result| result.as_ref().ok()).filter(|sample| {
                            sample.mode == self.preset && sample.brightness == self.brightness
                                && sample.palette == self.palette && sample.speed == self.speed
                        }).cloned()
                    } else { None };
                    if let Some(result) = &live {
                        ui.small(if self.settings_dirty {
                            "Draft simulation · apply or discard changes to restore live-source overlays".to_owned()
                        } else { match result {
                            Ok(_) => "Simulated keyboard + live connector sources · not device feedback".to_owned(),
                            Err(error) => format!("Simulation only · {error}"),
                        }});
                    }
                    gui_preview::keyboard(ui, &self.preset, &self.palette, self.brightness, ripple_colors, gui_preview::PreviewTiming { fps: self.fps, speed: self.speed }, &mut self.keyboard_preview);
                    ui.label(egui::RichText::new(catalog::find(&self.preset).map_or("This custom mode has no registered hardware-free preview.", |v| v.preview_description())).small().color(MUTED));
                });
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Choose an effect").size(18.0).strong());
                let columns = if ui.available_width() >= 760.0 { 3 } else { 2 };
                let width = (ui.available_width() - 12.0 * (columns - 1) as f32) / columns as f32;
                let presets = catalog::presets().collect::<Vec<_>>();
                ui.add_enabled_ui(self.connected && !self.pending, |ui| {
                    for row in presets.chunks(columns) {
                        ui.horizontal(|ui| {
                            for visualization in row {
                                let mode = visualization.id;
                                if effect_card(ui, mode, self.preset == mode, width).clicked() { self.control(&["select", "--preset", mode]); }
                            }
                        });
                    }
                });
                    ui.small(if self.dev_supervised { "Development session · Ctrl-C stops owned processes" } else { "Pause returns control to your keyboard. Closing this window keeps your lighting running." });
                });
            }
        });
        if self.settings_open {
            self.show_settings(context);
        }
        if self.diagnostics_open {
            self.show_diagnostics(context);
        }
        if self.setup_library.open {
            self.show_setup_browser(context);
        }
        if self.sharing_open {
            self.show_sharing(context);
        }
        self.show_workflow_prompt(context);
        self.show_adoption_prompt(context);
    }
}

impl eframe::App for Controller {
    fn update(&mut self, context: &egui::Context, _: &mut eframe::Frame) {
        #[cfg(target_os = "macos")]
        if let Some(menu_bar) = &self.menu_bar {
            menu_bar.hide_on_close(context);
        }
        self.receive();
        if self.connected && !self.setup_checked && !self.pending && !self.poll_pending {
            self.dispatch(Action::SetupShow);
        } else if self.connected
            && self.setup_library.report.is_none()
            && !self.pending
            && !self.poll_pending
        {
            self.dispatch(Action::LibraryList);
        } else if (self.page == Page::Connections || !self.connections_panel.has_report())
            && self.connected
            && !self.pending
            && !self.poll_pending
            && self.last_connections.elapsed() >= Duration::from_secs(5)
        {
            self.refresh_connections();
        } else if !self.pending
            && !self.poll_pending
            && self.last_poll.elapsed() >= Duration::from_secs(3)
        {
            self.control(&["status"]);
        }
        self.show_lighting(context);
        context.request_repaint_after(Duration::from_millis(50));
    }
}

fn main() -> eframe::Result {
    let args = Args::parse();
    let directory = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .expect("Cannot locate this executable's sibling helpers");
    let backend = Backend {
        directory,
        state_dir: effective_state_dir(args.state_dir, std::env::var_os("WOOTING_STATE_DIR")),
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(application_icon(backend.bundled_app()))
            .with_inner_size([940.0, 850.0])
            .with_min_inner_size([620.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        if std::env::var_os("WOOTING_DEV_SUPERVISED").is_some() {
            "Underglow — Dev"
        } else {
            "Underglow"
        },
        options,
        Box::new(move |cc| Ok(Box::new(Controller::new(&cc.egui_ctx, backend)))),
    )
}

fn application_icon(bundled_app: bool) -> egui::IconData {
    if bundled_app {
        // Keep the bundle's ICNS (including --icon overrides). eframe otherwise
        // replaces the Dock icon with its own default, even inside a .app.
        egui::IconData::default()
    } else {
        brand::icon_data()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connections_transport_is_read_only_and_uses_explicit_private_state_directory() {
        let backend = Backend {
            directory: "/sibling tools".into(),
            state_dir: Some("/private/state with spaces".into()),
        };
        let command = backend.command(&Action::ConnectionsShow);
        assert_eq!(command.get_program(), "/sibling tools/underglow");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [
                "control",
                "--state-dir",
                "/private/state with spaces",
                "connections",
                "show"
            ]
        );
        assert!(Action::ConnectionsShow.is_status());
    }

    #[test]
    fn connections_replace_uses_private_bounded_stdin_not_argv_or_debug() {
        use underglow::connection_registry::{ConnectionRegistry, ConnectorConfig};
        let backend = Backend {
            directory: "/sibling tools".into(),
            state_dir: Some("/private/state".into()),
        };
        let mut registry = ConnectionRegistry {
            revision: 19,
            ..crate::session_capabilities::connections()
        };
        registry.connections[0].producer = Some(ConnectorConfig {
            id: "local".into(),
            source: "pi".into(),
            command: vec!["PRIVATE_ARGV".into(), "$HOME literal argument".into()],
            env: [("TOKEN".into(), "PRIVATE_ENV".into())].into(),
            ..Default::default()
        });
        let action = Action::ConnectionsReplace {
            revision: 19,
            registry: registry.clone(),
        };
        let command = backend.command(&action);
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [
                "control",
                "--state-dir",
                "/private/state",
                "connections",
                "replace",
                "--expected-revision",
                "19"
            ]
        );
        assert!(!format!("{command:?}").contains("PRIVATE"));
        assert!(!format!("{action:?}").contains("PRIVATE"));
        assert!(!action.is_status());
        let input = connections_input(19, &registry).unwrap();
        assert_eq!(ConnectionRegistry::from_json(&input).unwrap(), registry);
        assert!(connections_input(18, &registry).is_err());
        registry.connections[0]
            .producer
            .as_mut()
            .unwrap()
            .env
            .insert("TOKEN".into(), "PRIVATE_ENV".repeat(20000));
        assert!(
            !connections_input(19, &registry)
                .unwrap_err()
                .contains("PRIVATE_ENV")
        );
    }

    #[test]
    fn connection_write_completion_is_private_and_does_not_resume_lighting() {
        let (mut app, _) = controller_fixture();
        app.status = Some(serde_json::from_str(STATUS).unwrap());
        app.status.as_mut().unwrap().enabled = false;
        app.diagnostics = "prior diagnostics".into();
        let (outgoing, replies) = mpsc::channel();
        app.replies = replies;
        let registry = crate::session_capabilities::connections();
        app.connections_panel.receive_report(Ok(
            serde_json::json!({"ok":true,"connections":{"registry":registry,"runtime_index":{}}})
                .to_string(),
        ));
        app.connections_panel
            .producer_editor()
            .open(&registry, "pi");
        outgoing
            .send(Completion {
                action: Action::ConnectionsReplace {
                    revision: 0,
                    registry: registry.clone(),
                },
                result: Err("PRIVATE_ARGV PRIVATE_ENV".into()),
            })
            .unwrap();
        app.receive();
        assert_eq!(app.connections_panel.registry(), Some(&registry));
        assert_eq!(app.diagnostics, "prior diagnostics");
        assert!(!app.status.as_ref().unwrap().enabled);
        assert!(!app.message.contains("PRIVATE"));
        let mut saved = registry.clone();
        saved.revision = 1;
        outgoing.send(Completion {
            action: Action::ConnectionsReplace { revision: 0, registry },
            result: Ok(serde_json::json!({"ok":true,"connections":{"registry":saved,"runtime_index":{}}}).to_string()),
        }).unwrap();
        app.receive();
        assert_eq!(app.connections_panel.registry(), Some(&saved));
        assert_eq!(app.diagnostics, "prior diagnostics");
        assert!(!app.status.as_ref().unwrap().enabled);
    }

    #[test]
    fn connections_navigation_and_health_poll_preserve_draft_selection_and_lighting_state() {
        let (mut app, incoming) = controller_fixture();
        let (outgoing, replies) = mpsc::channel();
        app.replies = replies;
        app.setup_editor.load(Some(setup_document()));
        let id = app.setup_editor.draft.as_ref().unwrap().layers[0]
            .id
            .clone();
        app.setup_editor.selected = Some(id.clone());
        app.setup_editor
            .apply(underglow::setup_edits::LayerEdit::Enable {
                id: id.clone(),
                enabled: false,
            })
            .unwrap();
        let draft = app.setup_editor.draft.clone();
        let base_revision = app.setup_editor.base_revision;
        app.status = Some(serde_json::from_str(STATUS).unwrap());
        let enabled = app.status.as_ref().unwrap().enabled;
        let message = app.message.clone();
        app.diagnostics = "prior status only".into();
        let context = egui::Context::default();
        let input = |events| egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(940.0, 1000.0),
            )),
            events,
            ..Default::default()
        };
        let click = |app: &mut Controller, label: &str| {
            let output = context.run(input(vec![]), |ctx| app.show_lighting(ctx));
            let pos = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing tab {label}"));
            for pressed in [true, false] {
                let _ = context.run(
                    input(vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ]),
                    |ctx| app.show_lighting(ctx),
                );
            }
        };
        click(&mut app, "Connections");
        assert!(app.page == Page::Connections);
        assert!(matches!(incoming.try_recv(), Ok(Action::ConnectionsShow)));
        let mut registry = crate::session_capabilities::connections();
        registry.connections[0].producer = Some(underglow::connection_registry::ConnectorConfig {
            id: "local".into(),
            source: "pi".into(),
            command: vec!["SECRET_ARGV".into()],
            ..Default::default()
        });
        outgoing.send(Completion {action:Action::ConnectionsShow,result:Ok(serde_json::json!({"ok":true,"connections":{"registry":registry,"runtime_index":{}}}).to_string())}).unwrap();
        app.receive();
        assert!(
            app.connections_panel
                .capabilities()
                .unwrap()
                .descriptor("pi")
                .is_some()
        );
        assert_eq!(app.diagnostics, "prior status only");
        assert_eq!(app.message, message);
        outgoing
            .send(Completion {
                action: Action::ConnectionsShow,
                result: Err("source health timeout".into()),
            })
            .unwrap();
        app.receive();
        assert!(
            app.connected,
            "source health failure cannot disconnect lighting control"
        );
        click(&mut app, "Editor");
        assert!(app.page == Page::Editor);
        assert_eq!(app.setup_editor.draft, draft);
        assert!(app.setup_editor.dirty);
        assert_eq!(app.setup_editor.base_revision, base_revision);
        assert_eq!(app.setup_editor.selected.as_deref(), Some(id.as_str()));
        assert_eq!(app.status.as_ref().unwrap().enabled, enabled);
        assert!(
            incoming.try_recv().is_err(),
            "navigation must not save, resume, start producers or write lighting"
        );
    }

    pub(super) fn setup_document() -> underglow::setup::SetupDocument {
        underglow::setup::SetupDocument::from_toml(include_str!("../../examples/layer-setup.toml"))
            .unwrap()
    }

    #[test]
    fn setup_transport_uses_cas_arguments_not_document_argv_and_rejects_oversize() {
        let backend = Backend {
            directory: "/nonexistent-sibling".into(),
            state_dir: Some("/private/state with spaces".into()),
        };
        let action = Action::SetupReplace {
            revision: 9,
            document: setup_document(),
        };
        assert_eq!(
            backend.command(&action).get_args().collect::<Vec<_>>(),
            [
                "control",
                "--state-dir",
                "/private/state with spaces",
                "setup",
                "replace",
                "--expected-revision",
                "9"
            ]
        );
        assert_eq!(
            backend
                .command(&Action::SetupShow)
                .get_args()
                .collect::<Vec<_>>(),
            [
                "control",
                "--state-dir",
                "/private/state with spaces",
                "setup",
                "show"
            ]
        );
        let mut document = setup_document();
        document.name = "x".repeat(underglow::setup::MAX_DOCUMENT_BYTES);
        assert!(
            backend
                .execute(&Action::SetupReplace {
                    revision: 0,
                    document
                })
                .unwrap_err()
                .contains("256 KiB")
        );
    }

    #[test]
    fn setup_replies_load_without_poll_clobber_and_only_acknowledge_saved_draft() {
        let (mut app, incoming) = controller_fixture();
        let (outgoing, replies) = mpsc::channel();
        app.replies = replies;
        let original = setup_document();
        let reply = |document: &underglow::setup::SetupDocument| {
            serde_json::json!({
                "ok":true,"status":serde_json::from_str::<serde_json::Value>(STATUS).unwrap(),
                "setup":{"revision":document.revision,"document":document}
            })
            .to_string()
        };
        outgoing
            .send(Completion {
                action: Action::SetupShow,
                result: Ok(reply(&original)),
            })
            .unwrap();
        app.receive();
        assert_eq!(app.setup_editor.draft.as_ref(), Some(&original));
        assert!(app.setup_checked);
        app.setup_editor
            .apply(underglow::setup_edits::LayerEdit::Enable {
                id: original.layers[0].id.clone(),
                enabled: false,
            })
            .unwrap();
        let submitted = app.setup_editor.draft.clone().unwrap();
        let mut newer = original.clone();
        newer.revision = 1;
        outgoing
            .send(Completion {
                action: Action::SetupShow,
                result: Ok(reply(&newer)),
            })
            .unwrap();
        app.receive();
        assert_eq!(app.setup_editor.draft.as_ref(), Some(&submitted));
        outgoing
            .send(Completion {
                action: Action::SetupReplace {
                    revision: 0,
                    document: submitted.clone(),
                },
                result: Ok(r#"{"ok":false,"error":"stale setup revision"}"#.into()),
            })
            .unwrap();
        app.receive();
        assert!(app.setup_editor.dirty);
        assert_eq!(app.setup_editor.base_revision, 0);
        let mut saved = submitted.clone();
        saved.revision = 1;
        outgoing
            .send(Completion {
                action: Action::SetupReplace {
                    revision: 0,
                    document: submitted,
                },
                result: Ok(reply(&saved)),
            })
            .unwrap();
        app.receive();
        assert_eq!(app.setup_editor.draft, Some(saved));
        assert!(!app.setup_editor.dirty);
        assert!(
            incoming.try_recv().is_err(),
            "loading/saving cannot auto-resume or send other controls"
        );
    }

    #[test]
    fn scenario_controls_never_write_engine_or_change_hardware_enabled_intent() {
        for enabled in [false, true] {
            let (mut app, incoming) = controller_fixture();
            let original = setup_document();
            app.setup_editor
                .set_capabilities(crate::session_capabilities::capabilities());
            app.setup_editor.load(Some(original.clone()));
            let mut status: Status = serde_json::from_str(STATUS).unwrap();
            status.enabled = enabled;
            status.state = if enabled { "active" } else { "paused" }.into();
            app.status = Some(status);
            let mut harness = workspace_test_ui::Harness::new(workspace_test_ui::MINIMUM_SIZE);
            let mut click = |app: &mut Controller, label: &str| {
                workspace_tests::click_workspace_control(&mut harness, app, label);
            };
            click(&mut app, "More…");
            click(&mut app, "Advanced preview…");
            click(&mut app, "Scenario");
            click(&mut app, "Idle");
            assert_eq!(
                app.setup_editor.preview.scenario.snapshot().states[0].state,
                "idle"
            );
            click(&mut app, "Working");
            assert_eq!(
                app.setup_editor.preview.scenario.snapshot().states[0].state,
                "working"
            );
            click(&mut app, "Finished (settled, not success)");
            assert_eq!(
                app.setup_editor
                    .preview
                    .scenario
                    .events_since(0)
                    .events
                    .len(),
                1
            );
            click(&mut app, "Disconnect / remove session");
            assert!(
                app.setup_editor
                    .preview
                    .scenario
                    .snapshot()
                    .states
                    .is_empty()
            );
            click(&mut app, "Reset scenario");
            assert!(
                app.setup_editor
                    .preview
                    .scenario
                    .events_since(0)
                    .events
                    .is_empty()
            );
            click(&mut app, "Return to Live");
            assert_eq!(app.status.as_ref().unwrap().enabled, enabled);
            assert_eq!(app.setup_editor.draft.as_ref(), Some(&original));
            assert_eq!(app.setup_editor.applied.as_ref(), Some(&original));
            assert!(!app.setup_editor.dirty);
            assert!(
                incoming.try_recv().is_err(),
                "no engine writes, publish, Resume or Save"
            );
        }
    }

    #[test]
    fn canonical_main_page_mounts_inspector_canvas_and_persists_only_explicitly() {
        let (mut app, incoming) = controller_fixture();
        let original = setup_document();
        app.setup_editor.load(Some(original.clone()));
        app.setup_editor.selected = Some(original.layers[0].id.clone());
        let mut harness = workspace_test_ui::Harness::new(workspace_test_ui::DEFAULT_SIZE);
        let output = harness.settle(|ctx| app.show_lighting(ctx));
        let text = output
            .texts()
            .into_iter()
            .map(|t| t.text)
            .collect::<Vec<_>>()
            .join("\n");
        for label in ["Keyboard", "Save", "More…"] {
            assert!(text.contains(label), "missing {label}");
        }
        let mut click = |app: &mut Controller, label: &str| {
            workspace_tests::click_workspace_control(&mut harness, app, label);
        };
        // Inspector controls remain mounted and reachable within their own scroll area.
        click(&mut app, "Layer brightness");
        click(&mut app, "Edit keys");
        click(&mut app, "Selection options");
        assert!(!text.contains("Choose an effect"));
        assert!(!text.contains("Lighting controls"));
        click(&mut app, "Looks");
        click(&mut app, "Matrix");
        click(&mut app, "Aurora");
        click(&mut app, "Edit keys");
        click(&mut app, "Select keys");
        click(&mut app, "F1");
        let draft = app.setup_editor.draft.as_ref().unwrap();
        assert_eq!(draft.layers[0].renderer.catalog_id(), Some("aurora"));
        assert_eq!(
            draft.layers[0].target,
            underglow::setup::Target::Selection {
                zones: vec![],
                keys: vec!["F1".into()],
                groups: vec![]
            }
        );
        assert_eq!(draft.layers[1], original.layers[1]);
        assert_eq!(draft.groups, original.groups);
        assert!(
            incoming.try_recv().is_err(),
            "local appearance/target clicks never issue select preset or write engine"
        );
        let expected = draft.clone();
        let mut active: Status = serde_json::from_str(STATUS).unwrap();
        active.state = "active".into();
        active.enabled = true;
        app.status = Some(active);
        click(&mut app, "Save");
        assert!(
            incoming.try_recv().is_err(),
            "Save cannot hot-apply while active"
        );
        assert_eq!(app.setup_editor.applied.as_ref(), Some(&original));
        click(&mut app, "Cancel");
        let mut paused: Status = serde_json::from_str(STATUS).unwrap();
        paused.state = "paused".into();
        paused.enabled = false;
        app.status = Some(paused);
        app.connected = false;
        click(&mut app, "Save");
        assert!(
            incoming.try_recv().is_err(),
            "Offline Save retains the draft"
        );
        app.connected = true;
        click(&mut app, "Save");
        match incoming.try_recv().unwrap() {
            Action::SetupReplace { revision, document } => {
                assert_eq!(revision, 0);
                assert_eq!(document, expected);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(app.pending);
        click(&mut app, "Add layer");
        assert_eq!(
            app.setup_editor.draft.as_ref(),
            Some(&expected),
            "inflight save disables edits"
        );
        assert!(incoming.try_recv().is_err());
        // Native minimum width retains the editor without whole-preset controls.
        harness.resize(workspace_test_ui::MINIMUM_SIZE);
        let output = harness.settle(|ctx| app.show_lighting(ctx));
        let text = output
            .texts()
            .into_iter()
            .map(|t| t.text)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("Keyboard"));
        assert!(text.contains("Resume lighting"));
        assert!(!text.contains("Choose an effect"));
    }

    #[cfg(unix)]
    #[test]
    fn setup_stdin_and_large_replies_are_bounded_without_blocking_on_stdin() {
        let input = vec![b'x'; 200 * 1024];
        let mut command = Command::new("/bin/cat");
        command.stdin(Stdio::piped());
        assert_eq!(
            run_with_timeout_input(command, Duration::from_secs(2), Some(input.clone()))
                .unwrap()
                .as_bytes(),
            input
        );
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 5"]).stdin(Stdio::piped());
        let start = Instant::now();
        assert!(
            run_with_timeout_input(command, Duration::from_millis(80), Some(input))
                .unwrap_err()
                .contains("timed out")
        );
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn connector_preview_uses_worker_arguments_without_engine_control_or_shell() {
        let backend = Backend {
            directory: "/bundle".into(),
            state_dir: Some("/private/state".into()),
        };
        let action = Action::DiagnosticsPreview(vec![
            "preview".into(),
            "--config".into(),
            "/tmp/profile with spaces.toml".into(),
        ]);
        let command = backend.command(&action);
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [
                "diagnostics",
                "preview",
                "--config",
                "/tmp/profile with spaces.toml"
            ]
        );
        let (mut app, incoming) = controller_fixture();
        app.dispatch(action.clone());
        assert!(matches!(
            incoming.try_recv(),
            Ok(Action::DiagnosticsPreview(_))
        ));
        let (outgoing, replies) = mpsc::channel();
        app.replies = replies;
        outgoing
            .send(Completion {
                action,
                result: Err("invalid preview fixture".into()),
            })
            .unwrap();
        app.receive();
        assert!(
            app.connected,
            "offline preview errors must not disconnect the engine"
        );
        assert!(!app.pending);
    }

    #[test]
    fn connector_report_is_optional_and_status_parsing_stays_compatible() {
        let old = parse_reply(format!(r#"{{"ok":true,"status":{STATUS}}}"#).as_bytes()).unwrap();
        assert!(old.diagnostics.is_none());
        let report = parse_reply(format!(r#"{{"ok":true,"status":{STATUS},"diagnostics":{{"schema_version":1,"lighting_applied":false}}}}"#).as_bytes()).unwrap();
        assert_eq!(report.diagnostics.unwrap()["lighting_applied"], false);
        let (mut app, _) = controller_fixture();
        let (outgoing, replies) = mpsc::channel();
        app.replies = replies;
        outgoing.send(Completion { action:Action::Control(vec!["diagnostics".into()]),
            result:Ok(format!(r#"{{"ok":true,"status":{STATUS},"diagnostics":{{"schema_version":1,"lighting_applied":false,"instances":[],"rules":[]}}}}"#)) }).unwrap();
        app.receive();
        assert!(app.connected);
    }

    #[test]
    fn application_icon_preserves_bundle_art_and_has_transparent_margins() {
        assert_eq!(application_icon(true), egui::IconData::default());
        let icon = application_icon(false);
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
        let alpha = |x: usize, y: usize| icon.rgba[(y * 256 + x) * 4 + 3];
        for (x, y) in [(0, 0), (255, 0), (0, 255), (255, 255), (128, 8), (8, 128)] {
            assert_eq!(alpha(x, y), 0);
        }
        assert_eq!(alpha(128, 128), 255);
        assert_eq!(alpha(128, 190), 255); // Keep the glow inside the tile.
        assert!(icon.rgba.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255));
    }

    fn painted_text(shape: &egui::Shape, text: &mut String) {
        match shape {
            egui::Shape::Text(shape) => {
                text.push_str(&shape.galley.job.text);
                text.push('\n');
            }
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    painted_text(shape, text);
                }
            }
            _ => {}
        }
    }
    #[test]
    fn primary_control_handles_offline_paused_and_enabled_states() {
        assert_eq!(primary_label(false, false), "Start engine");
        assert_eq!(primary_label(false, true), "Start engine");
        assert_eq!(primary_label(true, false), "Resume lighting");
        assert_eq!(primary_label(true, true), "Pause lighting");
    }

    #[test]
    fn supervised_and_simulated_gui_cannot_start_untracked_engines() {
        for (supervised, simulation, label, can_start) in [
            (false, false, "Start engine", true),
            (true, false, "Waiting for engine", false),
            (true, true, "Hardware disabled", false),
        ] {
            let (mut app, incoming) = controller_fixture();
            app.connected = false;
            app.dev_supervised = supervised;
            app.dev_simulation = simulation;
            let context = egui::Context::default();
            let input = |events| egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(940.0, 850.0),
                )),
                events,
                ..Default::default()
            };
            let output = context.run(input(vec![]), |ctx| app.show_lighting(ctx));
            let position = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(text) if text.galley.job.text == label => {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .expect("primary button should be visible");
            for pressed in [true, false] {
                let _ = context.run(
                    input(vec![
                        egui::Event::PointerMoved(position),
                        egui::Event::PointerButton {
                            pos: position,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ]),
                    |ctx| app.show_lighting(ctx),
                );
            }
            assert_eq!(
                matches!(incoming.try_recv(), Ok(Action::StartEngine)),
                can_start
            );
        }
    }

    fn legacy_controller_fixture() -> (Controller, Receiver<Action>) {
        let (mut app, incoming) = controller_fixture();
        // Compatibility checks enter through the actual explicit legacy choice.
        let mut harness = workspace_test_ui::Harness::new(workspace_test_ui::DEFAULT_SIZE);
        harness.click("Keep current behavior", None, |ctx| app.show_lighting(ctx));
        assert!(incoming.try_recv().is_err());
        (app, incoming)
    }

    pub(super) fn controller_fixture() -> (Controller, Receiver<Action>) {
        let (requests, incoming) = mpsc::channel();
        let (_outgoing, replies) = mpsc::channel();
        let app = Controller {
            #[cfg(target_os = "macos")]
            menu_bar: None,
            requests,
            replies,
            pending: false,
            poll_pending: false,
            queued_action: None,
            status: None,
            connected: true,
            message: "Engine connected".into(),
            diagnostics: String::new(),
            service: String::new(),
            custom_state: true,
            bundled_app: true,
            preset: "comet".into(),
            brightness: 128,
            palette: "ocean".into(),
            fps: 30,
            speed: underglow::animation::DEFAULT_SPEED,
            ripple_colors: RippleColors::default(),
            ripple_colors_dirty: false,
            settings_dirty: false,
            config_path: String::new(),
            trust_config: false,
            last_poll: Instant::now(),
            settings_open: false,
            diagnostics_open: false,
            dev_supervised: false,
            dev_simulation: false,
            keyboard_preview: gui_preview::KeyboardPreview::default(),
            live_preview: None,
            connector_panel: connectors::Panel::default(),
            setup_editor: setup_editor::Editor::default(),
            connections_panel: connections_screen::Panel::default(),
            setup_library: setup_library_panel::Panel::default(),
            setup_sharing: sharing_panel::Panel::default(),
            setup_workflow: setup_workflow::Workflow::default(),
            sharing_open: false,
            legacy_controls: false,
            pending_adoption: None,
            adoption_approved: false,
            page: Page::Editor,
            last_connections: Instant::now() - Duration::from_secs(10),
            live_sources: None,
            setup_checked: true,
        };
        (app, incoming)
    }

    #[test]
    fn sharing_import_dispatches_only_store_and_preserves_dirty_editor_on_success_and_failure() {
        use underglow::setup_library::{LibraryMutation, SetupSummary};
        let (mut app, incoming) = controller_fixture();
        let (outgoing, replies) = mpsc::channel();
        app.replies = replies;
        app.status = Some(serde_json::from_str(STATUS).unwrap());
        app.status.as_mut().unwrap().enabled = false;
        app.status.as_mut().unwrap().state = "paused".into();
        let original = setup_document();
        app.setup_editor.load(Some(original.clone()));
        app.setup_editor.draft.as_mut().unwrap().name = "Dirty local draft".into();
        app.setup_editor.dirty = true;
        let draft = app.setup_editor.draft.clone();
        app.setup_library
            .receive(setup_library_panel::Report {
                schema_version: 1,
                revision: 7,
                current_id: Some(original.id.clone()),
                setups: vec![SetupSummary {
                    id: original.id.clone(),
                    name: original.name.clone(),
                    layers: original.layers.len(),
                }],
            })
            .unwrap();
        app.store_imported_copy(original.clone());
        assert!(incoming.try_recv().is_err(), "collision never overwrites");
        let mut imported = original.clone();
        imported.id = "imported-new-copy".into();
        imported.revision = 0;
        app.store_imported_copy(imported.clone());
        let action = incoming.try_recv().unwrap();
        assert!(
            matches!(&action, Action::LibraryUpdate { revision: 7, mutation: LibraryMutation::Store { document } } if document == &imported)
        );
        assert!(
            incoming.try_recv().is_err(),
            "no Resume or connection replacement"
        );
        outgoing
            .send(Completion {
                action,
                result: Err("CAS conflict".into()),
            })
            .unwrap();
        app.receive();
        assert_eq!(app.setup_editor.draft, draft);
        assert!(app.setup_editor.dirty);
        app.store_imported_copy(imported.clone());
        let action = incoming.try_recv().unwrap();
        outgoing
            .send(Completion {
                action,
                result: Ok(serde_json::json!({
                    "ok":true,
                    "library":{"schema_version":1,"revision":8,"current_id":original.id,"setups":[
                        {"id":original.id,"name":original.name,"layers":original.layers.len()},
                        {"id":imported.id,"name":imported.name,"layers":imported.layers.len()}
                    ]},
                    // Store replies normally omit setup. Defend against a stale/mixed
                    // envelope too: library-only work must never discard dirty edits.
                    "setup":{"revision":imported.revision,"document":imported}
                })
                .to_string()),
            })
            .unwrap();
        app.receive();
        assert_eq!(app.setup_editor.draft, draft);
        assert_eq!(app.setup_editor.applied.as_ref(), Some(&original));
        assert!(app.setup_editor.dirty);
        assert!(!app.status.as_ref().unwrap().enabled);
        assert_eq!(app.setup_library.report.as_ref().unwrap().revision, 8);
        assert!(incoming.try_recv().is_err());
        app.store_imported_copy(imported);
        assert!(incoming.try_recv().is_err(), "new library ID now collides");
    }

    #[test]
    fn live_sources_paint_main_preview_without_clobbering_drafts_or_synthetic_controls() {
        let info = underglow::device::DeviceInfo::synthetic_80he();
        let layout = underglow::layout::KeyboardLayout::for_device(&info);
        let keys: Vec<_> = layout
            .keys()
            .iter()
            .filter(|key| key.zone == underglow::layout::Zone::Function)
            .map(|key| [key.coord.row, key.coord.column])
            .collect();
        let rgb: Vec<_> = (0..underglow::render::FRAME_BYTES)
            .map(|index| [231, 17, 199][index % 3])
            .collect();
        for mode in ["matrix", "ripples", "heatmap"] {
            let (mut app, requests) = legacy_controller_fixture();
            app.preset = mode.into();
            app.dev_supervised = true;
            app.dev_simulation = true;
            let value = serde_json::json!({"ok":true,"status":{
                "schema_version":1,"state":"paused","enabled":false,"mode":mode,
                "brightness":128,"palette":"ocean","fps":30,"speed":100,
                "last_error":null,"retry_attempt":0},"preview":{
                    "schema_version":1,"kind":"simulated-live-sources","layout":layout.name,
                    "rgb":rgb,"overlay_keys":keys}});
            app.status = Some(serde_json::from_value(value["status"].clone()).unwrap());
            app.live_preview = Some(devpreview::Worker::fixture(
                devpreview::parse(&serde_json::to_vec(&value).unwrap()).unwrap(),
            ));
            let context = egui::Context::default();
            let render = |app: &mut Controller| {
                context.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(940.0, 1800.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| app.show_lighting(ctx),
                )
            };
            let _ = render(&mut app);
            let output = render(&mut app);
            assert!(app.keyboard_preview.live.is_some(), "{mode}");
            let painted = output
                .shapes
                .iter()
                .filter(|shape| {
                    matches!(&shape.shape,
                egui::Shape::Rect(rect) if rect.fill == egui::Color32::from_rgb(231,17,199))
                })
                .count();
            assert_eq!(
                painted,
                keys.len(),
                "{mode}: live strip must be on main keyboard"
            );
            let mut text = String::new();
            for shape in &output.shapes {
                painted_text(&shape.shape, &mut text);
            }
            assert!(text.contains("not device feedback"));
            if mode != "matrix" {
                assert!(
                    text.contains("Auto demo"),
                    "synthetic controls disappeared for {mode}"
                );
            }
            app.settings_dirty = true;
            app.brightness = 64;
            let output = render(&mut app);
            assert!(app.keyboard_preview.live.is_none());
            assert_eq!(app.brightness, 64);
            assert!(app.settings_dirty);
            assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Rect(rect) if rect.fill == egui::Color32::from_rgb(231,17,199))));
            app.discard_settings();
            let _ = render(&mut app);
            assert_eq!(app.brightness, 128);
            assert!(app.keyboard_preview.live.is_some());
            assert!(
                requests.try_recv().is_err(),
                "preview must not dispatch engine controls"
            );
        }
    }

    #[test]
    fn polling_is_silent_and_serializes_one_user_action_without_dropping_it() {
        let (mut app, incoming) = controller_fixture();
        let (outgoing, replies) = mpsc::channel();
        app.replies = replies;
        app.control(&["status"]);
        assert!(incoming.try_recv().unwrap().is_status());
        assert!(app.poll_pending);
        assert!(
            !app.pending,
            "polls must not disable controls or show a spinner"
        );
        app.control(&["status"]);
        assert!(incoming.try_recv().is_err(), "do not accumulate polls");
        app.control(&["pause"]);
        assert!(app.pending);
        assert!(
            incoming.try_recv().is_err(),
            "serialize behind the current poll"
        );
        app.control(&["resume"]);
        outgoing
            .send(Completion {
                action: Action::Control(vec!["status".into()]),
                result: Ok(format!(r#"{{"ok":true,"status":{STATUS}}}"#)),
            })
            .unwrap();
        app.receive();
        let Action::Control(args) = incoming.try_recv().unwrap() else {
            panic!("expected pause");
        };
        assert_eq!(args, [OsString::from("pause")]);
        assert!(app.pending);
        assert!(!app.poll_pending);
        assert!(app.queued_action.is_none());
        assert!(
            incoming.try_recv().is_err(),
            "only one explicit action may queue"
        );
        outgoing
            .send(Completion {
                action: Action::Control(vec!["pause".into()]),
                result: Err("fixture error".into()),
            })
            .unwrap();
        app.receive();
        assert!(!app.pending);
        assert!(!app.connected);
        assert!(
            incoming.try_recv().is_err(),
            "failed actions are never replayed"
        );
    }

    #[test]
    fn polling_and_dirty_edits_do_not_shift_the_controls() {
        let (mut app, _incoming) = legacy_controller_fixture();
        let context = egui::Context::default();
        configure_style(&context);
        let frame = |app: &mut Controller| {
            context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(940.0, 850.0),
                    )),
                    time: Some(1.0),
                    ..Default::default()
                },
                |ctx| app.show_lighting(ctx),
            )
        };
        // Warm up scroll/layout state before comparing frames.
        for _ in 0..3 {
            let _ = frame(&mut app);
        }
        let labels = |output: &egui::FullOutput| {
            output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t)
                        if [
                            "Brightness",
                            "Palette",
                            "Frame rate",
                            "Apply changes",
                            "Discard changes",
                        ]
                        .contains(&t.galley.job.text.as_str()) =>
                    {
                        Some((t.galley.job.text.clone(), t.pos))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let before = labels(&frame(&mut app));
        assert_eq!(before.len(), 5);
        app.control(&["status"]);
        assert_eq!(labels(&frame(&mut app)), before);
        app.settings_dirty = true;
        assert_eq!(
            labels(&frame(&mut app)),
            before,
            "dragging must not move a slider under the pointer"
        );
        app.settings_dirty = false;
        assert_eq!(labels(&frame(&mut app)), before);
    }

    #[test]
    fn palette_control_is_only_shown_for_supported_modes() {
        for visualization in catalog::all() {
            let mode = visualization.id;
            for two_tone in [false, true] {
                let (mut app, _incoming) = legacy_controller_fixture();
                app.preset = mode.into();
                app.ripple_colors.enabled = two_tone;
                let context = egui::Context::default();
                configure_style(&context);
                let output = context.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(940.0, 850.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| app.show_lighting(ctx),
                );
                let has_text = |expected: &str| {
                    output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.job.text == expected))
                };
                let supported = visualization.palette_available(two_tone);
                assert_eq!(
                    has_text("Palette"),
                    supported,
                    "{mode}, two-tone={two_tone}"
                );
                assert_eq!(
                    has_text("Speed"),
                    underglow::animation::supports_speed(mode)
                );
                if let Some(note) = gui_preview::fixed_color_note(mode) {
                    assert!(has_text(note), "fixed-color behavior must be explained");
                }
                assert!(
                    !app.settings_dirty,
                    "hiding a control must not change settings"
                );
                assert_eq!(app.palette, "ocean");
            }
        }
    }

    #[test]
    fn renders_compact_and_desktop_without_dispatching_commands() {
        let (mut app, incoming) = legacy_controller_fixture();
        for size in [egui::vec2(620.0, 640.0), egui::vec2(940.0, 850.0)] {
            for settings_open in [false, true] {
                let context = egui::Context::default();
                configure_style(&context);
                app.settings_open = settings_open;
                let output = context.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| app.show_lighting(ctx),
                );
                assert!(!output.shapes.is_empty());
                assert!(incoming.try_recv().is_err());
                if !settings_open {
                    let mut text = String::new();
                    for shape in &output.shapes {
                        painted_text(&shape.shape, &mut text);
                    }
                    for label in [
                        "underglow",
                        "Lighting controls",
                        "Brightness",
                        "Palette",
                        "Frame rate",
                    ] {
                        assert!(text.contains(label), "{label} missing at {size:?}");
                    }
                    assert!(!text.contains("Start managed service"));
                }
            }
        }

        // Settings never duplicates visual sliders or exposes advanced actions by default.
        let context = egui::Context::default();
        app.settings_open = true;
        for _ in 0..2 {
            let _ = context.run(egui::RawInput::default(), |ctx| app.show_settings(ctx));
        }
        let output = context.run(egui::RawInput::default(), |ctx| app.show_settings(ctx));
        let mut text = String::new();
        for shape in &output.shapes {
            painted_text(&shape.shape, &mut text);
        }
        assert!(text.contains("App settings"));
        assert!(text.contains("Advanced engine controls"));
        for label in [
            "Frame rate",
            "Apply changes",
            "Start managed service",
            "Stop standalone engine",
        ] {
            assert!(
                !text.contains(label),
                "{label} leaked into basic app settings"
            );
        }
        assert!(incoming.try_recv().is_err());
    }

    #[test]
    fn compact_brand_header_keeps_status_and_primary_action_inside_window() {
        for simulation in [false, true] {
            let (mut app, incoming) = controller_fixture();
            app.dev_simulation = simulation;
            let context = egui::Context::default();
            configure_style(&context);
            let output = context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(620.0, 640.0),
                    )),
                    ..Default::default()
                },
                |ctx| app.show_lighting(ctx),
            );
            for shape in output.shapes {
                if let egui::Shape::Text(text) = shape.shape
                    && [
                        "underglow",
                        "Settings",
                        "Resume lighting",
                        "Hardware disabled",
                    ]
                    .contains(&text.galley.job.text.as_str())
                {
                    assert!(
                        text.pos.x >= 0.0 && text.pos.x + text.galley.size().x <= 620.0,
                        "{} exceeds compact header bounds",
                        text.galley.job.text
                    );
                }
            }
            assert!(incoming.try_recv().is_err());
        }
    }

    #[test]
    fn visual_edits_apply_together_and_discard_without_changing_engine() {
        let (mut app, incoming) = controller_fixture();
        // A single explicit apply sends the visual settings together.
        app.brightness = 200;
        app.palette = "ember".into();
        app.fps = 60;
        app.speed = 75;
        app.settings_dirty = true;
        app.apply_settings();
        let Action::Control(args) = incoming.try_recv().unwrap() else {
            panic!("expected visual settings");
        };
        assert_eq!(
            args,
            [
                "settings",
                "--brightness",
                "200",
                "--palette",
                "ember",
                "--fps",
                "60",
                "--speed",
                "75"
            ]
            .map(OsString::from)
        );
        assert!(
            app.settings_dirty,
            "wait for confirmation before clearing edits"
        );
        app.pending = false;
        app.status = Some(serde_json::from_str(STATUS).unwrap());
        app.discard_settings();
        assert!(!app.settings_dirty);
        assert_eq!(app.brightness, 96);
        assert_eq!(app.palette, "wooting");
        assert_eq!(app.fps, 30);
        assert!(
            incoming.try_recv().is_err(),
            "discard must not change the engine"
        );
    }

    #[test]
    fn speed_support_is_detected_and_polling_preserves_drafts() {
        let (mut app, incoming) = controller_fixture();
        let mut status: Status = serde_json::from_str(STATUS).unwrap();
        status.mode = "comet".into();
        app.status = Some(status);
        assert!(
            !app.speed_available(),
            "old engines must not receive unsupported speed settings"
        );
        app.apply_settings();
        let Action::Control(args) = incoming.try_recv().unwrap() else {
            panic!("expected settings");
        };
        assert!(!args.contains(&OsString::from("--speed")));

        let (outgoing, replies) = mpsc::channel();
        app.replies = replies;
        app.speed = 55;
        app.settings_dirty = true;
        let mut status: serde_json::Value = serde_json::from_str(STATUS).unwrap();
        status["mode"] = "comet".into();
        status["speed"] = 75.into();
        outgoing
            .send(Completion {
                action: Action::Control(vec!["status".into()]),
                result: Ok(format!(r#"{{"ok":true,"status":{status}}}"#)),
            })
            .unwrap();
        app.receive();
        assert!(app.speed_available());
        assert_eq!(app.speed, 55);
        assert_eq!(app.status.as_ref().unwrap().speed, Some(75));
        app.discard_settings();
        assert_eq!(app.speed, 75);
        assert!(incoming.try_recv().is_err(), "discard is local only");
    }

    #[test]
    fn ripple_colors_are_explicit_preserved_and_only_sent_for_ripples() {
        let (mut app, incoming) = controller_fixture();
        app.preset = "ripples".into();
        app.ripple_colors = RippleColors {
            enabled: true,
            base: [0, 32, 64],
            ripple: [120, 255, 255],
        };
        app.ripple_colors_dirty = true;
        app.settings_dirty = true;
        app.apply_settings();
        let Action::Control(args) = incoming.try_recv().unwrap() else {
            panic!("expected settings");
        };
        assert_eq!(
            &args[7..],
            [
                "--ripple-base-color",
                "#002040",
                "--ripple-color",
                "#78ffff"
            ]
            .map(OsString::from)
        );

        app.pending = false;
        app.ripple_colors.enabled = false;
        app.apply_settings();
        let Action::Control(args) = incoming.try_recv().unwrap() else {
            panic!("expected settings");
        };
        assert_eq!(&args[7..], [OsString::from("--ripple-palette")]);

        // Brightness/FPS-only edits must preserve advanced, partially specified colors.
        app.pending = false;
        app.ripple_colors_dirty = false;
        app.apply_settings();
        let Action::Control(args) = incoming.try_recv().unwrap() else {
            panic!("expected settings");
        };
        assert_eq!(args.len(), 7);
        app.pending = false;
        app.preset = "comet".into();
        app.ripple_colors_dirty = true;
        app.apply_settings();
        let Action::Control(args) = incoming.try_recv().unwrap() else {
            panic!("expected settings");
        };
        assert_eq!(
            &args[7..],
            [OsString::from("--speed"), OsString::from("100")]
        );

        let mut status: Status = serde_json::from_str(STATUS).unwrap();
        assert!(!RippleColors::from_status(&status).enabled);
        status.ripple_base_color = Some([12, 34, 56]);
        status.ripple_color = Some([200, 150, 100]);
        app.status = Some(status);
        app.discard_settings();
        assert_eq!(
            app.ripple_colors,
            RippleColors {
                enabled: true,
                base: [12, 34, 56],
                ripple: [200, 150, 100]
            }
        );
        assert!(!app.ripple_colors_dirty);
        assert!(!app.settings_dirty);
    }

    #[test]
    fn ripple_color_pickers_render_on_the_main_page() {
        let (mut app, incoming) = legacy_controller_fixture();
        app.preset = "ripples".into();
        app.ripple_colors.enabled = true;
        let context = egui::Context::default();
        configure_style(&context);
        let output = context.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(620.0, 640.0),
                )),
                ..Default::default()
            },
            |ctx| app.show_lighting(ctx),
        );
        let mut text = String::new();
        for shape in &output.shapes {
            painted_text(&shape.shape, &mut text);
        }
        for label in [
            "Two-tone ripple",
            "Base color",
            "Ripple color",
            "Frame rate",
        ] {
            assert!(text.contains(label), "{label} missing in compact layout");
        }
        assert!(!text.contains("Palette"));
        assert!(incoming.try_recv().is_err());
    }
    const STATUS: &str = r#"{"schema_version":1,"state":"retrying","enabled":true,"mode":"ripples","brightness":96,"palette":"wooting","fps":30,"last_error":"unplugged","retry_attempt":2}"#;

    #[test]
    fn parses_status_and_nonzero_error_protocol() {
        let reply = parse_reply(
            format!(r#"{{"ok":false,"error":"unplugged","status":{STATUS}}}"#).as_bytes(),
        )
        .unwrap();
        assert!(!reply.ok);
        assert_eq!(reply.error.as_deref(), Some("unplugged"));
        assert_eq!(reply.status.unwrap().retry_attempt, 2);
        assert!(
            parse_reply(br#"{"ok":false,"error":"engine absent"}"#)
                .unwrap()
                .status
                .is_none()
        );
    }

    #[test]
    fn rejects_malformed_or_incompatible_protocol() {
        assert!(parse_reply(b"not JSON").is_err());
        assert!(
            parse_reply(
                format!(
                    r#"{{"ok":true,"status":{}}}"#,
                    STATUS.replace("\"schema_version\":1", "\"schema_version\":2")
                )
                .as_bytes()
            )
            .is_err()
        );
    }

    #[test]
    fn subprocess_arguments_preserve_paths_without_shell() {
        let backend = Backend {
            directory: PathBuf::from("/installed tools"),
            state_dir: Some("/state dir;not a command".into()),
        };
        let command = backend.command(&Action::Control(vec![
            "select".into(),
            "--config".into(),
            "/trusted file.toml".into(),
        ]));
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [
                "control",
                "--state-dir",
                "/state dir;not a command",
                "select",
                "--config",
                "/trusted file.toml"
            ]
        );
        assert!(
            command
                .get_program()
                .to_string_lossy()
                .contains("/installed tools/underglow")
        );
    }

    #[test]
    fn start_does_not_resume_or_override_saved_configuration() {
        let backend = Backend {
            directory: "/tools".into(),
            state_dir: None,
        };
        assert_eq!(
            backend
                .command(&Action::StartEngine)
                .get_args()
                .collect::<Vec<_>>(),
            ["engine"]
        );
        assert_eq!(
            backend
                .command(&Action::Service("enable".into()))
                .get_args()
                .collect::<Vec<_>>(),
            ["enable"]
        );
    }

    #[test]
    fn polling_does_not_clobber_unsaved_edits() {
        let (requests, _incoming) = mpsc::channel();
        let (outgoing, replies) = mpsc::channel();
        let mut app = Controller {
            #[cfg(target_os = "macos")]
            menu_bar: None,
            requests,
            replies,
            pending: true,
            poll_pending: false,
            queued_action: None,
            status: None,
            connected: false,
            message: String::new(),
            diagnostics: String::new(),
            service: String::new(),
            custom_state: false,
            bundled_app: false,
            preset: "ripples".into(),
            brightness: 7,
            palette: "custom".into(),
            fps: 12,
            speed: 150,
            ripple_colors: RippleColors::default(),
            ripple_colors_dirty: false,
            settings_dirty: true,
            config_path: String::new(),
            trust_config: false,
            last_poll: Instant::now() - Duration::from_secs(10),
            settings_open: false,
            diagnostics_open: false,
            dev_supervised: false,
            dev_simulation: false,
            keyboard_preview: gui_preview::KeyboardPreview::default(),
            live_preview: None,
            connector_panel: connectors::Panel::default(),
            setup_editor: setup_editor::Editor::default(),
            connections_panel: connections_screen::Panel::default(),
            setup_library: setup_library_panel::Panel::default(),
            setup_sharing: sharing_panel::Panel::default(),
            setup_workflow: setup_workflow::Workflow::default(),
            sharing_open: false,
            legacy_controls: false,
            pending_adoption: None,
            adoption_approved: false,
            page: Page::Editor,
            last_connections: Instant::now() - Duration::from_secs(10),
            live_sources: None,
            setup_checked: true,
        };
        app.ripple_colors = RippleColors {
            enabled: true,
            base: [20, 40, 60],
            ripple: [200, 180, 160],
        };
        app.ripple_colors_dirty = true;
        outgoing
            .send(Completion {
                action: Action::Control(vec!["status".into()]),
                result: Ok(format!(r#"{{"ok":true,"status":{STATUS}}}"#)),
            })
            .unwrap();
        app.receive();
        assert!(app.connected);
        assert!(!app.pending);
        assert!(app.last_poll.elapsed() < Duration::from_secs(3));
        assert_eq!(app.brightness, 7);
        assert_eq!(app.fps, 12);
        assert_eq!(app.speed, 150);
        assert_eq!(app.palette, "custom");
        assert_eq!(app.ripple_colors.base, [20, 40, 60]);
        assert!(app.ripple_colors_dirty);
        outgoing
            .send(Completion {
                action: Action::Control(vec!["settings".into()]),
                result: Ok(format!(
                    r#"{{"ok":false,"error":"disk full","status":{STATUS}}}"#
                )),
            })
            .unwrap();
        app.receive();
        assert!(app.settings_dirty);
        assert_eq!(app.brightness, 7);
        outgoing
            .send(Completion {
                action: Action::Control(vec!["settings".into()]),
                result: Ok(format!(r#"{{"ok":true,"status":{STATUS}}}"#)),
            })
            .unwrap();
        app.receive();
        assert!(!app.settings_dirty);
        assert_eq!(app.brightness, app.status.as_ref().unwrap().brightness);
        assert_eq!(
            app.speed,
            app.status
                .as_ref()
                .unwrap()
                .speed
                .unwrap_or(underglow::animation::DEFAULT_SPEED)
        );
        assert!(!app.ripple_colors.enabled);
        assert!(!app.ripple_colors_dirty);
        outgoing
            .send(Completion {
                action: Action::StartEngine,
                result: Err("fixture-start-failure".into()),
            })
            .unwrap();
        app.receive();
        assert!(app.message.contains("fixture-start-failure"));
        assert!(
            app.last_poll.elapsed() < Duration::from_secs(3),
            "startup diagnostics need an interactive interval before polling"
        );
    }
    #[test]
    fn service_status_and_errors_are_human_readable() {
        let message =
            service_summary(r#"{"ok":true,"supported":true,"enabled":true,"running":false}"#)
                .unwrap();
        assert!(message.contains("login enabled"));
        assert!(message.contains("service stopped"));
        let message = service_summary(r#"{"ok":false,"supported":false,"enabled":false,"running":false,"error":"no manager"}"#).unwrap();
        assert!(message.contains("Unsupported platform"));
        assert!(message.contains("no manager"));
        assert!(service_summary("not JSON").is_err());
    }

    #[test]
    #[cfg(unix)]
    fn helper_nonzero_json_is_not_discarded() {
        // A shell fixture only; production commands never use a shell.
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            "printf '%s' '{\"ok\":false,\"error\":\"fixture failure\"}'; exit 7",
        ]);
        let body = run_bounded(command).unwrap();
        assert_eq!(
            parse_reply(body.as_bytes()).unwrap().error.as_deref(),
            Some("fixture failure")
        );
    }

    #[test]
    #[cfg(unix)]
    fn unresponsive_helper_is_bounded() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "exec sleep 2"]);
        let started = Instant::now();
        assert!(
            run_with_timeout(command, Duration::from_millis(30))
                .unwrap_err()
                .contains("timed out")
        );
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    #[cfg(unix)]
    fn inherited_pipes_do_not_stall_worker() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 1 & exit 0"]);
        let started = Instant::now();
        assert!(run_with_timeout(command, Duration::from_millis(30)).is_err());
        assert!(started.elapsed() < Duration::from_secs(1));
    }
    #[test]
    #[cfg(unix)]
    fn timeout_stops_helper_descendants() {
        let marker = std::env::temp_dir().join(format!(
            "underglow-gui-descendant-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut command = Command::new("/bin/sh");
        command
            .args([
                "-c",
                "(sleep 0.2; echo unexpected > \"$1\") & wait",
                "fixture",
            ])
            .arg(&marker);
        assert!(run_with_timeout(command, Duration::from_millis(30)).is_err());
        thread::sleep(Duration::from_millis(300));
        let leaked = marker.exists();
        let _ = std::fs::remove_file(&marker);
        assert!(!leaked, "a timed-out helper left a running descendant");
    }

    #[test]
    #[cfg(unix)]
    fn startup_errors_are_reported_and_logged_without_a_pipe_to_the_window() {
        use std::os::unix::fs::PermissionsExt;
        let directory =
            std::env::temp_dir().join(format!("underglow-gui-start-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let binary = directory.join("underglow");
        std::fs::write(
            &binary,
            "#!/bin/sh\necho fixture-start-failure >&2\nexit 1\n",
        )
        .unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        let backend = Backend {
            directory: directory.clone(),
            state_dir: Some(directory.join("state")),
        };
        let result = backend.execute(&Action::StartEngine);
        // Under load the fixture may exit after the short startup observation
        // window. Both outcomes must expose diagnostics without retaining a pipe.
        let deadline = Instant::now() + Duration::from_secs(3);
        let log = loop {
            let log = std::fs::read_to_string(directory.join("state/engine.log")).unwrap();
            if log.contains("fixture-start-failure") || Instant::now() >= deadline {
                break log;
            }
            thread::sleep(Duration::from_millis(10));
        };
        std::fs::remove_dir_all(&directory).unwrap();
        match result {
            Err(error) => assert!(error.contains("fixture-start-failure")),
            Ok(message) => assert!(message.contains("engine.log")),
        }
        assert!(log.contains("fixture-start-failure"));
    }

    #[test]
    fn state_override_includes_environment_and_preserves_explicit_precedence() {
        assert_eq!(effective_state_dir(None, None), None);
        assert_eq!(
            effective_state_dir(None, Some("/environment state".into())),
            Some("/environment state".into())
        );
        assert_eq!(
            effective_state_dir(Some("/explicit".into()), Some("/environment".into())),
            Some("/explicit".into())
        );
        // Even an empty env override must not silently enable default-instance controls.
        assert!(effective_state_dir(None, Some(OsString::new())).is_some());
    }
}

#[cfg(test)]
#[path = "../../tests/fixtures/activity_setup.rs"]
mod activity_setup;
#[cfg(test)]
#[path = "../../tests/fixtures/session_capabilities.rs"]
mod session_capabilities;
