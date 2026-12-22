//! Exercise the real CLI/FFI lifecycle without opening any HID device.
#![cfg(unix)]
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const BINARY: &str = env!("CARGO_BIN_EXE_underglow");
static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Mock {
    dir: PathBuf,
    library: PathBuf,
    log: PathBuf,
}
impl Mock {
    fn new() -> Self {
        // Keep Unix socket paths below macOS's sockaddr_un limit.
        let dir = PathBuf::from("/tmp").join(format!(
            "wooting-toy-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let source = dir.join("sdk.c");
        let library = dir.join(if cfg!(target_os = "macos") {
            "sdk.dylib"
        } else {
            "sdk.so"
        });
        fs::write(&source, MOCK_C).unwrap();
        let output = Command::new("cc")
            .args(if cfg!(target_os = "macos") {
                vec!["-dynamiclib"]
            } else {
                vec!["-shared", "-fPIC"]
            })
            .arg(&source)
            .arg("-o")
            .arg(&library)
            .output()
            .expect("C compiler required for SDK ABI tests");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let log = dir.join("calls.log");
        Self { dir, library, log }
    }
    fn calls(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    fn config_command(&self, contents: &str) -> Command {
        let config = self.dir.join("profile.toml");
        fs::write(&config, contents).unwrap();
        let mut command = Command::new(BINARY);
        command
            .arg("run")
            .arg("--config")
            .arg(config)
            .arg("--sdk-path")
            .arg(&self.library)
            .env("WOOTING_ANALOG_SDK_PATH", &self.library)
            .env("MOCK_LOG", &self.log)
            .env("WOOTING_STATE_DIR", self.dir.join("runtime"));
        command
    }
}
impl Drop for Mock {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn retired_foreground_commands_cannot_open_the_keyboard() {
    let mock = Mock::new();
    for args in [
        &["info"][..],
        &["layout-info"],
        &["doctor", "--probe-rgb"],
        &["test"],
        &["direct"],
        &["rainbow"],
        &["effect", "comet"],
        &["signal", "run", "static-effect"],
        &["extension", "run", "static-effect"],
        &["toy", "ripples"],
    ] {
        let output = mock
            .engine_command()
            .arg("--sdk-path")
            .arg(&mock.library)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
    let output = mock
        .config_command("[signal]\nkind = 'ripples'")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(mock.calls().is_empty());
    assert!(!mock.dir.join("runtime/hardware.lock").exists());
}

#[test]
fn preview_is_deterministic_and_never_loads_sdks() {
    let run = || {
        Command::new(BINARY)
            .args([
                "toy",
                "ripples",
                "--preview",
                "--ticks",
                "30",
                "--format",
                "json",
                "--sdk-path",
                "/missing-rgb",
            ])
            .env("WOOTING_ANALOG_SDK_PATH", "/missing-analog")
            .output()
            .unwrap()
    };
    let first = run();
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert_eq!(first.stdout, run().stdout);
    let json: serde_json::Value = serde_json::from_slice(&first.stdout).unwrap();
    let frames = json["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 30);
    assert!(
        frames
            .iter()
            .any(|frame| frame["lit_keys"].as_u64().unwrap() > 1)
    );
    assert_eq!(frames.last().unwrap()["lit_keys"], 0);
    for args in [
        ["--fps", "0"],
        ["--fps", "121"],
        ["--ticks", "601"],
        ["--seconds", "0"],
    ] {
        assert!(
            !Command::new(BINARY)
                .args(["toy", "ripples", "--preview"])
                .args(args)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
}

#[test]
fn configured_ripples_preview_matches_toy_and_dry_run_opens_no_sdks() {
    let mock = Mock::new();
    let config = "schema_version = 1\npalette = 'ocean'\n[signal]\nkind = 'ripples'";
    let dry = mock
        .config_command(config)
        .arg("--dry-run")
        .output()
        .unwrap();
    assert!(
        dry.status.success(),
        "{}",
        String::from_utf8_lossy(&dry.stderr)
    );
    assert!(String::from_utf8_lossy(&dry.stdout).contains("signal: Ripples"));
    let configured = mock
        .config_command(config)
        .args([
            "--preview",
            "--preview-format",
            "json",
            "--preview-ticks",
            "12",
        ])
        .output()
        .unwrap();
    let toy = Command::new(BINARY)
        .args([
            "toy",
            "ripples",
            "--preview",
            "--format",
            "json",
            "--ticks",
            "12",
        ])
        .output()
        .unwrap();
    assert!(configured.status.success() && toy.status.success());
    let _: serde_json::Value = serde_json::from_slice(&configured.stdout).unwrap();
    assert_eq!(configured.stdout, toy.stdout);
    assert!(
        mock.calls().is_empty(),
        "dry-run/preview must not initialize either SDK"
    );
}

#[test]
fn effect_preview_speed_and_fps_sample_the_same_wall_clock_frames() {
    let render = |effect: &str, fps: u32, speed: u32, ticks: u32| {
        let output = Command::new(BINARY)
            .env("WOOTING_DEV_SIMULATION", "1")
            .args([
                "preview",
                "effect",
                effect,
                "--format",
                "json",
                "--fps",
                &fps.to_string(),
                "--speed",
                &speed.to_string(),
                "--ticks",
                &ticks.to_string(),
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        data["frames"].as_array().unwrap().last().unwrap()["rows"].clone()
    };
    for effect in ["comet", "matrix", "rainbow", "breath"] {
        let expected = render(effect, 10, 100, 11); // One second at the default speed.
        for fps in [5, 30, 60] {
            assert_eq!(
                render(effect, fps, 100, fps + 1),
                expected,
                "{effect} at {fps} FPS"
            );
        }
        assert_eq!(
            render(effect, 30, 50, 61),
            expected,
            "half speed takes twice as long"
        );
        assert_ne!(
            render(effect, 30, 50, 31),
            expected,
            "speed must affect output"
        );
    }
}

#[test]
fn invalid_config_fails_before_acquiring_hardware_or_starting_a_command() {
    let mock = Mock::new();
    for config in [
        "fps = 0",
        "schema_version = 99",
        "[signal]\nkind = 'missing'",
        "[signal]\nkind = 'command-pulse'",
    ] {
        let output = mock
            .config_command(config)
            .arg("--dry-run")
            .output()
            .unwrap();
        assert!(!output.status.success(), "{config}");
        assert!(mock.calls().is_empty());
    }
    // After a rejected candidate, the normal valid configuration still works.
    let output = mock
        .config_command("[signal]\nkind = 'ripples'")
        .arg("--dry-run")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(mock.calls().is_empty());
}

#[test]
fn profile_sources_preview_ripples_without_input() {
    let mock = Mock::new();
    let config = "seconds = 1\n[[sources]]\nid = 'keys'\ntype = 'ripples'\n[scenes.unused]\neffect = 'comet'";
    let preview = mock
        .config_command(config)
        .args(["--preview", "--preview-format", "json"])
        .output()
        .unwrap();
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert!(json["frames"][0]["lit_keys"].as_u64().unwrap() > 0);
    assert!(mock.calls().is_empty());
}

struct EngineChild(std::process::Child);
impl Drop for EngineChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn renamed_binary_reuses_legacy_default_state_and_engine_lock() {
    use std::io::Read;
    use std::path::Path;
    let mock = Mock::new();
    let home = mock.dir.join("h");
    let xdg = home.join("state");
    // These strings deliberately describe the OLD application's identity, not
    // the current crate name. Changing the name must not create a second owner.
    let state = if cfg!(target_os = "macos") {
        home.join("Library/Application Support/wooting-signals/runtime")
    } else {
        xdg.join("wooting-signals")
    };
    fs::create_dir_all(&state).unwrap();
    fs::write(
        state.join("state.json"),
        serde_json::to_vec(&serde_json::json!({
            "schema_version": 1, "enabled": false,
            "config": "brightness=73\nfps=9\n[signal]\nkind='static-effect'\neffect='matrix'\n"
        }))
        .unwrap(),
    )
    .unwrap();
    let command = |binary: &Path| {
        let mut command = Command::new(binary);
        command
            .env_remove("WOOTING_STATE_DIR")
            .env("HOME", &home)
            .env("XDG_STATE_HOME", &xdg)
            .env("WOOTING_DEV_SIMULATION", "1")
            .env("WOOTING_RGB_SDK_PATH", &mock.library)
            .env("WOOTING_ANALOG_SDK_PATH", &mock.library)
            .env("MOCK_LOG", &mock.log);
        command
    };
    let binary = Path::new(BINARY);
    let legacy = mock.dir.join("wooting-signals");
    std::os::unix::fs::symlink(binary, &legacy).unwrap();
    let engine_lock = fs::File::create(state.join("engine.lock")).unwrap();
    engine_lock.try_lock().unwrap();
    let mut denied = EngineChild(
        command(binary)
            .arg("engine")
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let start = Instant::now();
    while denied.0.try_wait().unwrap().is_none() && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        denied.0.try_wait().unwrap().is_some(),
        "renamed engine bypassed the old engine lock"
    );
    let mut error = String::new();
    denied
        .0
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut error)
        .unwrap();
    assert!(error.contains("engine lock"), "{error}");
    drop(engine_lock);

    let mut engine = EngineChild(
        command(binary)
            .arg("engine")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let start = Instant::now();
    let status = loop {
        assert!(engine.0.try_wait().unwrap().is_none());
        let output = command(&legacy)
            .args(["control", "status"])
            .output()
            .unwrap();
        if output.status.success() {
            break serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap();
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "legacy state socket was not found"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(status["status"]["brightness"], 73);
    assert_eq!(status["status"]["fps"], 9);
    assert_eq!(status["status"]["mode"], "setup");
    let setup = command(&legacy)
        .args(["control", "setup", "show"])
        .output()
        .unwrap();
    let setup: serde_json::Value = serde_json::from_slice(&setup.stdout).unwrap();
    assert_eq!(
        setup["setup"]["document"]["layers"][0]["renderer"]["effect"],
        "matrix"
    );
    assert_eq!(status["status"]["state"], "paused");
    assert!(
        command(&legacy)
            .args(["control", "stop"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(engine.0.wait().unwrap().success());
    assert!(
        mock.calls().is_empty(),
        "rename compatibility must not initialize SDKs"
    );
}
impl Mock {
    fn engine_command(&self) -> Command {
        let mut command = Command::new(BINARY);
        command
            .env("WOOTING_STATE_DIR", self.dir.join("runtime"))
            .env("WOOTING_RGB_SDK_PATH", &self.library)
            .env("WOOTING_ANALOG_SDK_PATH", &self.library)
            .env("MOCK_LOG", &self.log)
            .env("MOCK_FAILURE_FILE", self.dir.join("failure"));
        command
    }
    fn control(&self, args: &[&str]) -> serde_json::Value {
        let output = self
            .engine_command()
            .arg("control")
            .args(args)
            .output()
            .unwrap();
        serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
            panic!(
                "invalid response: {}",
                String::from_utf8_lossy(&output.stderr)
            )
        })
    }
    fn engine(&self) -> EngineChild {
        let mut command = self.engine_command();
        command
            .arg("engine")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = EngineChild(command.spawn().unwrap());
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            assert!(
                child.0.try_wait().unwrap().is_none(),
                "engine exited before becoming ready"
            );
            if self.control(&["status"])["ok"] == true {
                return child;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("engine did not become ready: {}", self.control(&["status"]));
    }
    fn wait_state(&self, wanted: &str) -> serde_json::Value {
        let start = Instant::now();
        loop {
            let response = self.control(&["status"]);
            if response["status"]["state"] == wanted {
                return response;
            }
            assert!(start.elapsed() < Duration::from_secs(5), "{response}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn canonical_mode(&self) -> String {
        let setup = self.control(&["setup", "show"]);
        let renderer = &setup["setup"]["document"]["layers"][0]["renderer"];
        match renderer["kind"].as_str().unwrap() {
            "effect" | "reactive" => renderer["effect"].as_str().unwrap().to_owned(),
            "focus" => "focus-cockpit".into(),
            kind => kind.to_owned(),
        }
    }
}
#[test]
fn engine_paused_persistence_switching_and_single_writer() {
    let mock = Mock::new();
    let mut engine = mock.engine();
    assert_eq!(mock.wait_state("paused")["status"]["mode"], "setup");
    assert_eq!(mock.canonical_mode(), "ripples");
    assert!(
        mock.calls().is_empty(),
        "starting paused must never open SDKs"
    );
    assert_eq!(
        mock.control(&["settings", "--brightness", "77", "--palette", "terminal"])["ok"],
        true
    );
    assert_eq!(mock.control(&["resume"])["ok"], true);
    mock.wait_state("active");
    let hardware_lock = fs::File::options()
        .read(true)
        .write(true)
        .open(mock.dir.join("runtime/hardware.lock"))
        .unwrap();
    assert!(
        hardware_lock.try_lock().is_err(),
        "engine must own the keyboard lease"
    );
    let duplicate = mock
        .engine_command()
        .args(["engine", "--state-dir"])
        .arg(mock.dir.join("other"))
        .output()
        .unwrap();
    assert!(!duplicate.status.success());
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains("engine lock"));

    let before = fs::read(mock.dir.join("runtime/state.json")).unwrap();
    let invalid = mock.dir.join("invalid.toml");
    fs::write(&invalid, "fps = 0").unwrap();
    assert_eq!(
        mock.control(&["select", "--config", invalid.to_str().unwrap()])["ok"],
        false
    );
    assert_eq!(
        fs::read(mock.dir.join("runtime/state.json")).unwrap(),
        before
    );
    assert_eq!(mock.control(&["status"])["status"]["brightness"], 77);
    assert!(!mock.calls().contains("close\n"));
    assert_eq!(mock.control(&["select", "--preset", "comet"])["ok"], true);
    assert_eq!(mock.calls().matches("uninit\n").count(), 1);
    assert_eq!(mock.wait_state("paused")["status"]["enabled"], false);
    assert_eq!(mock.control(&["resume"])["ok"], true);
    mock.wait_state("active");
    let opened = mock.calls().matches("init\n").count();
    let closed = mock.calls().matches("close\n").count();
    let changed = mock.control(&["settings", "--speed", "75", "--fps", "60"]);
    assert_eq!(changed["ok"], true);
    assert_eq!(changed["status"]["speed"], 75);
    assert_eq!(changed["status"]["fps"], 60);
    assert_eq!(changed["status"]["state"], "active");
    assert_eq!(
        mock.calls().matches("init\n").count(),
        opened,
        "speed changes must not reopen SDKs"
    );
    assert_eq!(mock.calls().matches("close\n").count(), closed);
    assert_eq!(mock.control(&["pause"])["ok"], true);
    hardware_lock
        .try_lock()
        .expect("paused engine must release device lock");
    drop(hardware_lock);

    assert_eq!(mock.control(&["stop"])["ok"], true);
    assert!(engine.0.wait().unwrap().success());
    let calls = mock.calls();
    let mut restarted = mock.engine();
    let status = mock.wait_state("paused");
    assert_eq!(status["status"]["mode"], "setup");
    assert_eq!(mock.canonical_mode(), "comet");
    assert_eq!(status["status"]["speed"], 75);
    assert_eq!(status["status"]["fps"], 60);
    assert_eq!(
        mock.calls(),
        calls,
        "explicit pause survives restart without opening SDKs"
    );
    mock.control(&["stop"]);
    assert!(restarted.0.wait().unwrap().success());
}
#[test]
fn engine_sigterm_restores_and_retry_is_cancelled_by_pause() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    let mock = Mock::new();
    let mut engine = mock.engine();
    assert_eq!(mock.control(&["resume"])["ok"], true);
    // Canonical analog failure hides only its layer. Retry the engine writer's
    // RGB failure instead; pause must still cancel that scheduled retry.
    fs::write(mock.dir.join("failure"), "write").unwrap();
    let status = mock.wait_state("retrying");
    assert_eq!(status["status"]["retry_attempt"], 1);
    assert_eq!(mock.control(&["pause"])["ok"], true);
    let calls = mock.calls();
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(mock.calls(), calls, "pause must cancel scheduled retry");
    fs::remove_file(mock.dir.join("failure")).unwrap();
    assert_eq!(mock.control(&["resume"])["ok"], true);
    // Deliver termination inside request handling, after the outer loop check.
    let mut partial = UnixStream::connect(mock.dir.join("runtime/control.sock")).unwrap();
    partial
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    partial
        .write_all(b"{\"schema_version\":1,\"action\":")
        .unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let result = Command::new("kill")
        .args(["-TERM", &engine.0.id().to_string()])
        .status()
        .unwrap();
    assert!(result.success());
    // The signal may interrupt the read and close this partial request first.
    let _ = partial.write_all(b"\"status\"}\n");
    let mut response = String::new();
    let _ = partial.read_to_string(&mut response);
    assert!(engine.0.wait().unwrap().success());
    assert_eq!(
        mock.calls().lines().filter(|line| *line == "init").count(),
        mock.calls().matches("uninit\n").count()
    );
    assert!(!mock.dir.join("runtime/control.sock").exists());
    // SIGTERM preserves enabled intent; explicit pause above did not.
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(mock.dir.join("runtime/state.json")).unwrap()).unwrap();
    assert_eq!(saved["enabled"], true);
}
#[test]
fn engine_invalid_protocol_and_pause_persistence_failure_are_safe() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    let mock = Mock::new();
    let _engine = mock.engine();
    for message in [
        "{\"schema_version\":99,\"action\":\"resume\"}\n",
        "{\"schema_version\":1,\"action\":\"settings\",\"fps\":0,\"brightness\":null,\"palette\":null}\n",
    ] {
        let mut stream = UnixStream::connect(mock.dir.join("runtime/control.sock")).unwrap();
        stream.write_all(message.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let json: serde_json::Value = serde_json::from_str(&response).unwrap();
        assert_eq!(json["ok"], false);
    }
    assert!(mock.calls().is_empty());
    assert_eq!(mock.control(&["resume"])["ok"], true);
    let state = mock.dir.join("runtime/state.json");
    fs::remove_file(&state).unwrap();
    fs::create_dir(&state).unwrap(); // force atomic-rename failure
    let response = mock.control(&["pause"]);
    assert_eq!(response["ok"], false);
    assert_eq!(response["status"]["state"], "paused");
    assert_eq!(mock.calls().matches("close\n").count(), 1);
    assert_eq!(mock.calls().matches("uninit\n").count(), 1);
    let hardware_lock = fs::File::options()
        .read(true)
        .write(true)
        .open(mock.dir.join("runtime/hardware.lock"))
        .unwrap();
    hardware_lock
        .try_lock()
        .expect("pause releases the device even when persistence fails");
}
#[test]
fn engine_never_replays_command_presets_on_recovery_or_restart() {
    let mock = Mock::new();
    let mut engine = mock.engine();
    let marker = mock.dir.join("ran");
    let config = mock.dir.join("command.toml");
    fs::write(&config, format!("continuous = true\n[signal]\nkind = 'command-pulse'\ncommand = ['sh', '-c', 'echo ran >> {}; exec sleep 10']\noutput = 'quiet'\n", marker.display())).unwrap();
    assert_eq!(
        mock.control(&["select", "--config", config.to_str().unwrap()])["ok"],
        true
    );
    assert!(
        !marker.exists(),
        "importing while paused must not execute a command"
    );
    assert_eq!(mock.control(&["resume"])["ok"], true);
    let start = Instant::now();
    while !marker.exists() {
        assert!(start.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(10));
    }
    fs::write(mock.dir.join("failure"), "write").unwrap();
    let error = mock.wait_state("error");
    assert_eq!(error["status"]["retry_attempt"], 0);
    assert_eq!(fs::read_to_string(&marker).unwrap(), "ran\n");
    Command::new("kill")
        .args(["-TERM", &engine.0.id().to_string()])
        .status()
        .unwrap();
    assert!(engine.0.wait().unwrap().success());
    let _restarted = mock.engine();
    mock.wait_state("paused");
    assert_eq!(fs::read_to_string(marker).unwrap(), "ran\n");
}

#[test]
fn engine_does_not_retry_after_unacknowledged_cleanup() {
    let mock = Mock::new();
    let _engine = mock.engine();
    assert_eq!(mock.control(&["resume"])["ok"], true);
    fs::write(mock.dir.join("failure"), "write-close").unwrap();
    let status = mock.wait_state("error");
    assert_eq!(status["status"]["retry_attempt"], 0);
    assert!(
        status["status"]["last_error"]
            .as_str()
            .unwrap()
            .contains("cleanup")
    );
    assert_eq!(mock.calls().matches("close\n").count(), 1);
    assert_eq!(mock.calls().matches("uninit\n").count(), 1);
    mock.control(&["stop"]);
}

const MOCK_C: &str = r#"
#include <stdint.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
static bool fail(const char *name) {
  const char *path = getenv("MOCK_FAILURE_FILE");
  if (path) { FILE *f = fopen(path, "r"); if (f) { char value[64] = {0}; fgets(value, sizeof(value), f); fclose(f); if (!strcmp(value, name) || (!strcmp(value, "read-close") && (!strcmp(name, "read") || !strcmp(name, "close"))) || (!strcmp(value, "write-close") && (!strcmp(name, "write") || !strcmp(name, "close")))) return true; } }
  const char *s = getenv("MOCK_FAILURE"); return s && !strcmp(s, name);
}
static void log_call(const char *name) { FILE *f = fopen(getenv("MOCK_LOG"), "a"); if (f) { fprintf(f, "%s\n", name); fclose(f); } }
typedef struct { uint16_t vid, pid; char *manufacturer, *name; uint64_t id; int type; } AnalogInfo;
static AnalogInfo analog = {0x31e3, 0x1400, "Wooting", "80HE", 42, 1};
const char *wooting_analog_version_semver(void) { return fail("version") ? "0.8.0" : "0.9.1"; }
int wooting_analog_initialise(void) { log_call("init"); return fail("init") ? -1997 : 1; }
int wooting_analog_uninitialise(void) { log_call("uninit"); return fail("uninit") ? -1997 : 1; }
int wooting_analog_set_keycode_mode(unsigned int mode) { return fail("mode") || mode != 0 ? -1996 : 1; }
int wooting_analog_get_connected_devices_info(AnalogInfo **buffer, unsigned int len) {
    if (!len) return -1996;
    buffer[0] = &analog;
    if (fail("wrong-device")) analog.pid = 0x1300;
    return fail("devices") ? 0 : fail("multiple") ? 2 : 1;
}
int wooting_analog_read_full_buffer_device(uint16_t *codes, float *values, unsigned int len, uint64_t id) {
    log_call("read");
    if (fail("read") || id != 42 || len != 256) return -1999;
    codes[0] = 9; values[0] = fail("nan") ? NAN : 0.8f;
    return fail("overflow") ? 257 : 1;
}
typedef struct { bool connected; const char *model; uint8_t rows, columns, led_max; int type; bool v2; int layout; bool small, multi; } RgbInfo;
static RgbInfo rgb = {true, "Wooting 80HE", 6, 17, 117, 5, true, 0, false, false};
bool wooting_rgb_kbd_connected(void) { log_call("rgb-open"); return true; }
bool wooting_rgb_close(void) { log_call("close"); return !fail("close"); }
bool wooting_rgb_array_update_keyboard(void) { log_call("update"); return !fail("update"); }
void wooting_rgb_array_auto_update(bool enabled) {}
bool wooting_rgb_array_set_full(const uint8_t *colors) {
    for (unsigned int i = 0; i < 6*21*3; i++) { if (colors[i]) { log_call("lit"); break; } }
    return !fail("write");
}
RgbInfo *wooting_rgb_device_info(void) { return fail("metadata-null") ? NULL : &rgb; }
int wooting_rgb_device_layout(void) { return fail("unknown-layout") ? -1 : fail("layout") ? 1 : 0; }
"#;

#[test]
fn engine_two_tone_cli_ipc_persistence_and_rejected_updates() {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    let mock = Mock::new();
    let mut engine = mock.engine();
    let initial = mock.wait_state("paused");
    assert!(initial["status"]["ripple_base_color"].is_null());
    assert!(initial["status"]["ripple_color"].is_null());

    let applied = mock.control(&[
        "settings",
        "--ripple-base-color",
        "#000000",
        "--ripple-color",
        "78fFff",
        "--brightness",
        "73",
    ]);
    assert_eq!(applied["ok"], true, "{applied}");
    assert_eq!(
        applied["status"]["ripple_base_color"],
        serde_json::json!([0, 0, 0])
    );
    assert_eq!(
        applied["status"]["ripple_color"],
        serde_json::json!([120, 255, 255])
    );
    assert_eq!(applied["status"]["brightness"], 73);
    let state = mock.dir.join("runtime/state.json");
    let before = fs::read(&state).unwrap();
    let status = mock.control(&["status"])["status"].clone();

    // Malformed CLI arguments must fail before IPC, with the snapshot unchanged.
    for args in [
        vec!["settings", "--ripple-color", "ffffff0"],
        vec!["settings", "--ripple-base-color", "GG0000"],
        vec!["settings", "--ripple-color", "ffffff", "--ripple-palette"],
    ] {
        let output = mock
            .engine_command()
            .arg("control")
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert_eq!(fs::read(&state).unwrap(), before);
        assert_eq!(mock.control(&["status"])["status"], status);
    }
    // Bypassing clap cannot bypass atomic validation or reset/color conflicts.
    for fields in [
        r#""ripple_color":[256,0,0]"#,
        r#""ripple_color":[0,0,0,0]"#,
        r#""ripple_base_color":[1,2,3],"ripple_palette":true"#,
        r#""ripple_color":[1,2,3],"fps":0"#,
    ] {
        let mut stream = UnixStream::connect(mock.dir.join("runtime/control.sock")).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        writeln!(
            stream,
            "{{\"schema_version\":1,\"action\":\"settings\",{fields}}}"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let json: serde_json::Value = serde_json::from_str(&response).unwrap();
        assert_eq!(json["ok"], false, "{response}");
        assert_eq!(fs::read(&state).unwrap(), before);
        assert_eq!(json["status"], status);
    }

    assert_eq!(mock.control(&["stop"])["ok"], true);
    assert!(engine.0.wait().unwrap().success());
    let mut restarted = mock.engine();
    assert_eq!(mock.wait_state("paused")["status"], status);
    let partial = mock.control(&["settings", "--ripple-color", "ff0000"]);
    assert_eq!(
        partial["status"]["ripple_base_color"],
        serde_json::json!([0, 0, 0])
    );
    assert_eq!(
        partial["status"]["ripple_color"],
        serde_json::json!([255, 0, 0])
    );
    let reset = mock.control(&["settings", "--ripple-palette"]);
    assert_eq!(reset["ok"], true);
    assert!(reset["status"]["ripple_color"].is_null());
    assert!(reset["status"]["ripple_base_color"].is_null());
    assert_eq!(reset["status"]["brightness"], 73);

    assert_eq!(mock.control(&["select", "--preset", "comet"])["ok"], true);
    let before = fs::read(&state).unwrap();
    let rejected = mock.control(&["settings", "--ripple-color", "ffffff", "--brightness", "12"]);
    assert_eq!(rejected["ok"], false);
    assert_eq!(fs::read(&state).unwrap(), before);
    assert_eq!(mock.control(&["stop"])["ok"], true);
    assert!(restarted.0.wait().unwrap().success());
    assert!(
        mock.calls().is_empty(),
        "paused edits/restarts must never open either SDK"
    );
}

#[test]
fn development_start_is_paused_and_simulation_fails_closed() {
    for simulation in [false, true] {
        let mock = Mock::new();
        let state_dir = mock.dir.join("runtime");
        fs::create_dir_all(&state_dir).unwrap();
        let config =
            "brightness=73\n[signal]\nkind='ripples'\n[signal.ripples]\nbase_color=[1,2,3]\n";
        fs::write(
            state_dir.join("state.json"),
            serde_json::to_vec(&serde_json::json!({
                "schema_version":1, "enabled":true, "config":config
            }))
            .unwrap(),
        )
        .unwrap();
        let mut command = mock.engine_command();
        command
            .arg("engine")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if simulation {
            command.env("WOOTING_DEV_SIMULATION", "1");
        } else {
            command.arg("--paused");
        }
        let mut engine = EngineChild(command.spawn().unwrap());
        let state = mock.wait_state("paused");
        assert_eq!(state["status"]["brightness"], 73);
        assert_eq!(
            state["status"]["ripple_base_color"],
            serde_json::json!([1, 2, 3])
        );
        assert!(mock.calls().is_empty());
        if simulation {
            let reply = mock.control(&["resume"]);
            assert_eq!(reply["ok"], false);
            assert_eq!(reply["status"]["enabled"], false);
            assert!(
                reply["error"]
                    .as_str()
                    .unwrap()
                    .contains("development simulator")
            );
        }
        assert!(
            mock.calls().is_empty(),
            "development startup touched an SDK"
        );
        assert_eq!(mock.control(&["stop"])["ok"], true);
        assert!(engine.0.wait().unwrap().success());
    }
}

#[test]
fn new_reactive_previews_are_deterministic_and_never_open_sdks() {
    let mock = Mock::new();
    for kind in ["constellation", "heatmap", "afterimage"] {
        for source in [false, true] {
            let config = if source {
                format!(
                    "palette='heat'\n[[sources]]\nid='keys'\ntype='{kind}'\n[scenes.unused]\neffect='aurora'\n"
                )
            } else {
                format!("palette='heat'\n[signal]\nkind='{kind}'\n")
            };
            let run = || {
                mock.config_command(&config)
                    .args([
                        "--preview",
                        "--preview-ticks",
                        "40",
                        "--preview-format",
                        "json",
                    ])
                    .env("WOOTING_DEV_SIMULATION", "1")
                    .output()
                    .unwrap()
            };
            let first = run();
            assert!(
                first.status.success(),
                "{kind}: {}",
                String::from_utf8_lossy(&first.stderr)
            );
            assert_eq!(first.stdout, run().stdout);
            let json: serde_json::Value = serde_json::from_slice(&first.stdout).unwrap();
            assert!(
                json["frames"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|frame| frame["lit_keys"].as_u64().unwrap() > 0)
            );
            assert!(
                mock.calls().is_empty(),
                "preview must never initialize even synthetic SDKs"
            );
        }
        let rejected = mock
            .config_command(&format!("[signal]\nkind='{kind}'\n"))
            .env("WOOTING_DEV_SIMULATION", "1")
            .output()
            .unwrap();
        assert_eq!(rejected.status.code(), Some(2));
        assert!(mock.calls().is_empty());
        let invalid = mock
            .config_command(&format!(
                "[[sources]]\ntype='ripples'\n[[sources]]\ntype='{kind}'\n"
            ))
            .arg("--dry-run")
            .output()
            .unwrap();
        assert!(!invalid.status.success());
        assert!(
            mock.calls().is_empty(),
            "mixed analog sources must fail before SDK access"
        );
    }
}

#[test]
fn all_new_presets_persist_paused_and_reactive_switches_release_input() {
    let mock = Mock::new();
    let mut engine = mock.engine();
    for (mode, decorative) in [
        ("aurora", true),
        ("embers", true),
        ("tide", true),
        ("orbit", true),
        ("prism", true),
        ("radar", true),
        ("constellation", false),
        ("heatmap", false),
        ("afterimage", false),
    ] {
        let selected = mock.control(&["select", "--preset", mode]);
        assert_eq!(selected["ok"], true, "{selected}");
        assert_eq!(selected["status"]["mode"], "setup");
        assert_eq!(mock.canonical_mode(), mode);
        assert_eq!(selected["status"]["brightness"], 255);
        let mut settings = vec![
            "settings",
            "--brightness",
            "73",
            "--fps",
            "9",
            "--palette",
            "ocean",
        ];
        if decorative {
            settings.extend(["--speed", "125"]);
        }
        assert_eq!(mock.control(&settings)["ok"], true);
        assert_eq!(mock.control(&["stop"])["ok"], true);
        assert!(engine.0.wait().unwrap().success());
        engine = mock.engine();
        let status = mock.wait_state("paused")["status"].clone();
        assert_eq!(status["mode"], "setup");
        assert_eq!(mock.canonical_mode(), mode);
        assert_eq!(status["brightness"], 73);
        assert_eq!(status["fps"], 9);
        assert_eq!(status["palette"], "ocean");
        assert_eq!(status["speed"], if decorative { 125 } else { 100 });
        assert!(
            mock.calls().is_empty(),
            "selection/settings/restart while paused must never open SDKs"
        );
    }
    for mode in ["constellation", "heatmap", "afterimage"] {
        assert_eq!(mock.control(&["select", "--preset", mode])["ok"], true);
        assert_eq!(mock.control(&["resume"])["ok"], true);
        mock.wait_state("active");
        let counts = || {
            let calls = mock.calls();
            (
                calls.lines().filter(|c| *c == "init").count(),
                calls.lines().filter(|c| *c == "uninit").count(),
            )
        };
        let before = counts();
        assert_eq!(
            mock.control(&[
                "settings",
                "--brightness",
                "88",
                "--fps",
                "12",
                "--palette",
                "heat"
            ])["ok"],
            true
        );
        assert_eq!(counts(), before, "live visuals must not reopen input");
        let switched = mock.control(&["select", "--preset", "aurora"]);
        assert_eq!(
            switched["ok"],
            true,
            "switching from {mode}: {switched}; calls: {}",
            mock.calls()
        );
        mock.wait_state("paused");
        assert_eq!(mock.control(&["resume"])["ok"], true);
        mock.wait_state("active");
        assert_eq!(
            counts(),
            (before.0, before.1 + 1),
            "switching to decorative mode must close analog input"
        );
        assert_eq!(mock.control(&["pause"])["ok"], true);
    }
    assert_eq!(mock.control(&["stop"])["ok"], true);
    assert!(engine.0.wait().unwrap().success());
}
