//! Development supervisor integration with the real engine.
//! Simulation only: no model calls, real GUI, SDK, global settings or installed services.
#![cfg(unix)]

use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const REPOSITORY: &str = env!("CARGO_MANIFEST_DIR");
const BINARY: &str = env!("CARGO_BIN_EXE_underglow");
static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Peer {
    child: Child,
    input: Option<ChildStdin>,
    output: Receiver<String>,
}

impl Peer {
    fn start(mut command: Command) -> Self {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let (sender, output) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if sender.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            input,
            output,
        }
    }

    fn read(&self) -> Value {
        let line = self
            .output
            .recv_timeout(Duration::from_secs(12))
            .expect("fixture response timeout/exit");
        serde_json::from_str(&line).expect("fixture emitted non-JSON")
    }

    fn action(&mut self, action: &str) -> Value {
        writeln!(
            self.input.as_mut().unwrap(),
            "{}",
            json!({"action": action})
        )
        .unwrap();
        self.read()
    }

    fn finish(&mut self) {
        // EOF lets the fixture clean up its own process groups, including on panic.
        self.input.take();
        let deadline = Instant::now() + Duration::from_secs(8);
        while self.child.try_wait().ok().flatten().is_none() {
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.wait();
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.finish();
    }
}

struct Harness {
    supervisor: Peer,
    checkout: PathBuf,
    runtime: PathBuf,
    state: PathBuf,
    engine_pid: Value,
}

fn isolated(command: &mut Command, home: &Path) {
    command
        .env("HOME", home)
        .env("XDG_STATE_HOME", home.join("state"));
    for key in [
        "WOOTING_STATE_DIR",
        "WOOTING_DEV_SIMULATION",
        "WOOTING_DEV_SUPERVISED",
    ] {
        command.env_remove(key);
    }
    command
        .env("WOOTING_RGB_SDK_PATH", home.join("no-sdk"))
        .env("WOOTING_ANALOG_SDK_PATH", home.join("no-sdk"));
}

impl Harness {
    fn start(existing: bool) -> Self {
        let checkout = PathBuf::from("/tmp").join(format!(
            "ug-workflow-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&checkout).unwrap();
        fs::create_dir(checkout.join("home")).unwrap();
        let mut command = Command::new("python3");
        command
            .arg(Path::new(REPOSITORY).join("tests/fixtures/dev_workflow.py"))
            .args([
                REPOSITORY,
                checkout.to_str().unwrap(),
                BINARY,
                if existing { "existing" } else { "fresh" },
            ]);
        isolated(&mut command, &checkout.join("home"));
        let supervisor = Peer::start(command);
        let ready = supervisor.read();

        let runtime = PathBuf::from(ready["runtime"].as_str().unwrap());
        let state = PathBuf::from(ready["state"].as_str().unwrap());
        Self {
            supervisor,
            checkout,
            runtime,
            state,
            engine_pid: ready["engine_pid"].clone(),
        }
    }

    fn cli(&self, args: &[&str]) -> Value {
        let mut command = Command::new(BINARY);
        isolated(&mut command, &self.checkout.join("home"));
        command
            .env("WOOTING_DEV_SIMULATION", "1")
            .env("WOOTING_STATE_DIR", &self.state)
            .args(args);
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn profile(&self) -> toml::Value {
        let saved: Value =
            serde_json::from_slice(&fs::read(self.state.join("state.json")).unwrap()).unwrap();
        assert_eq!(saved["enabled"], false);
        toml::from_str(saved["config"].as_str().unwrap()).unwrap()
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        self.supervisor.finish();
        let _ = fs::remove_dir_all(&self.runtime);
        let _ = fs::remove_dir_all(&self.checkout);
    }
}

#[test]
fn fresh_development_starts_paused_with_the_default_setup_and_an_empty_registry() {
    let mut harness = Harness::start(false);
    let profile = harness.profile();
    assert_eq!(profile["setup"]["layers"].as_array().unwrap().len(), 1);
    let preview = harness.cli(&["control", "preview"]);
    assert_eq!(preview["status"]["state"], "paused");
    assert_eq!(preview["preview"]["schema_version"], 1);
    assert!(!harness.state.join("hardware.lock").exists());
    let connections = harness.cli(&["control", "connections", "show"]);
    assert_eq!(
        connections["connections"]["registry"]["connections"],
        json!([])
    );

    let gui = harness.supervisor.action("gui");
    assert_eq!(gui["engine_pid"], harness.engine_pid);
    let engine = harness.supervisor.action("engine");
    assert_ne!(engine["engine_pid"], harness.engine_pid);
    assert_eq!(harness.profile(), profile);
}

#[test]
fn saved_development_selection_survives_upgrade_and_restart() {
    let mut harness = Harness::start(true);
    let profile = harness.profile();
    let layers = profile["setup"]["layers"].as_array().unwrap();
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0]["renderer"]["effect"].as_str(), Some("breath"));
    assert_eq!(profile["brightness"].as_integer(), Some(73));
    assert_eq!(layers[0]["renderer"]["speed"].as_integer(), Some(65));
    assert_eq!(profile["fps"].as_integer(), Some(30));
    harness.supervisor.action("engine");
    assert_eq!(harness.profile(), profile);
}
