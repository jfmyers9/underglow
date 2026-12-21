//! Studio and engine keyboard acceptance tests using a C SDK fixture.
#![cfg(unix)]
use serde_json::Value;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use underglow::device::DeviceInfo;
use underglow::layout::{KeyboardLayout, Zone};

const BINARY: &str = env!("CARGO_BIN_EXE_underglow");
const PROFILE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/legacy_external_profile.toml"
);
static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Harness {
    dir: PathBuf,
    engine: Option<Child>,
}
impl Harness {
    fn new() -> Self {
        let dir = PathBuf::from(format!(
            "/tmp/ug-studio-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("home")).unwrap();
        let output = Command::new("cc")
            .args(if cfg!(target_os = "macos") {
                vec!["-dynamiclib"]
            } else {
                vec!["-shared", "-fPIC"]
            })
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/fake_rgb_sdk.c"
            ))
            .arg("-o")
            .arg(dir.join("sdk.so"))
            .output()
            .expect("C compiler required");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Self { dir, engine: None }
    }
    fn command(&self) -> Command {
        let mut c = Command::new(BINARY);
        c.env("HOME", self.dir.join("home"))
            .env("WOOTING_STATE_DIR", self.dir.join("runtime"))
            .env_remove("WOOTING_DEV_SIMULATION")
            // Authoritative fake library; never fall back to an installed vendor SDK.
            .env("WOOTING_RGB_SDK_PATH", self.dir.join("sdk.so"))
            .env("WOOTING_ANALOG_SDK_PATH", "/missing-analog-sdk")
            .env("UNDERGLOW_TEST_RGB_LOG", self.dir.join("rgb.log"));
        c
    }
    fn cli(&self, args: &[&str]) -> Value {
        let output = self.command().args(args).output().unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["ok"], true, "{value}");
        value
    }
    fn start(&mut self, profile: &str) {
        self.engine = Some(
            self.command()
                .args(["engine", "--paused", "--config", profile])
                .stdout(Stdio::null())
                .stderr(Stdio::from(
                    File::create(self.dir.join("engine.log")).unwrap(),
                ))
                .spawn()
                .unwrap(),
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.dir.join("runtime/events.sock").exists() {
            assert!(
                self.engine.as_mut().unwrap().try_wait().unwrap().is_none(),
                "engine exited: {}",
                fs::read_to_string(self.dir.join("engine.log")).unwrap()
            );
            assert!(Instant::now() < deadline, "engine startup timeout");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            self.cli(&["control", "status"])["status"]["state"],
            "paused"
        );
    }
    fn stop(&mut self) {
        self.cli(&["control", "stop"]);
        assert!(self.engine.take().unwrap().wait().unwrap().success());
    }
    fn log(&self) -> String {
        fs::read_to_string(self.dir.join("rgb.log")).unwrap_or_default()
    }
    fn frames(&self) -> Vec<Vec<u8>> {
        self.log()
            .lines()
            .filter_map(|l| l.strip_prefix("frame "))
            .filter(|s| s.len() == 6 * 21 * 3 * 2)
            .map(|s| {
                (0..s.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
                    .collect()
            })
            .collect()
    }
    fn wait_frame(&self, after: usize, matches: impl Fn(&[u8]) -> bool) -> Vec<u8> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(frame) = self.frames().into_iter().skip(after).find(|f| matches(f)) {
                return frame;
            }
            assert!(
                Instant::now() < deadline,
                "frame timeout: {}",
                fs::read_to_string(self.dir.join("engine.log")).unwrap()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
impl Drop for Harness {
    fn drop(&mut self) {
        if let Some(mut c) = self.engine.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn rule<'a>(report: &'a Value, id: &str) -> &'a Value {
    // Migration assigns stable canonical identities by legacy declaration index.
    // Offline previews still evaluate the untouched legacy source document.
    let id = if report["status"]["mode"] == "setup" {
        match id {
            "pi-present" => "legacy-rule-0",
            "pi-working" => "legacy-rule-1",
            "pi-finished" => "legacy-rule-2",
            "ci-failed" => "legacy-rule-3",
            other => other,
        }
    } else {
        id
    };
    report["diagnostics"]["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rule_id"] == id)
        .unwrap()
}
#[test]
fn paused_control_accepts_a_client_before_its_request_bytes_arrive() {
    let mut h = Harness::new();
    h.start(PROFILE);
    let mut stream = UnixStream::connect(h.dir.join("runtime/control.sock")).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    // Darwin accept inherits O_NONBLOCK from the listener. Give the engine time
    // to accept before writing: it must explicitly restore blocking mode and
    // honor its request deadline, not respond immediately with EAGAIN/os35.
    std::thread::sleep(Duration::from_millis(80));
    writeln!(stream, r#"{{"schema_version":1,"action":"diagnostics"}}"#).unwrap();
    let mut response = String::new();
    BufReader::new(stream).read_line(&mut response).unwrap();
    let response: Value = serde_json::from_str(&response).unwrap();
    assert_eq!(response["ok"], true, "{response}");
    assert_eq!(response["status"]["state"], "paused");
    assert!(h.log().is_empty());
    h.stop();
}

#[test]
fn starter_preview_preserves_matrix_outside_function_and_restores_idle() {
    let h = Harness::new();
    for elapsed in ["0", "400", "2000"] {
        let preview = |source: &str, state: &str, event: bool| {
            let mut args = vec![
                "diagnostics",
                "preview",
                "--config",
                PROFILE,
                "--source",
                source,
                "--state",
                state,
                "--elapsed-ms",
                elapsed,
            ];
            if event {
                args.extend(["--event", "finished"]);
            }
            h.cli(&args)
        };
        let base = preview("unconfigured", "idle", false);
        let idle = preview("pi", "idle", false);
        let working = preview("pi", "working", false);
        let done = preview("pi", "idle", true);
        let layout = KeyboardLayout::for_device(&DeviceInfo::synthetic_80he());
        for (i, key) in layout.keys().iter().enumerate() {
            if key.zone != Zone::Function {
                for report in [&idle, &working, &done] {
                    assert_eq!(report["preview"]["keys"][i], base["preview"]["keys"][i]);
                }
            }
        }
        assert_eq!(rule(&working, "pi-present")["obscured"], true);
        assert_eq!(
            rule(&working, "pi-working")["visible_keys"],
            rule(&working, "pi-working")["targeted_keys"]
        );
        if elapsed == "2000" {
            assert_eq!(rule(&done, "pi-finished")["active"], false);
            assert_eq!(done["preview"], idle["preview"]);
        } else {
            assert_eq!(rule(&done, "pi-finished")["active"], true);
        }
    }
    assert!(
        !h.dir.join("runtime").exists(),
        "preview must not create/connect to an engine"
    );
    assert!(h.log().is_empty(), "preview must not open the SDK");
}

#[test]
fn studio_upgrades_paused_state_reopens_and_drives_the_fake_keyboard_until_pause() {
    use std::os::unix::fs::PermissionsExt;
    use underglow::control::{self, Action, SaveMode, StudioBase};
    let mut h = Harness::new();
    h.start(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/layers-profile.toml"
    ));
    let dir = h.dir.join("runtime");
    let call = |action| control::request(&dir, action).unwrap();
    let inspected = || {
        let info = control::discover(&dir).unwrap().studio.unwrap();
        let setup = info.active_setup.unwrap();
        StudioBase {
            generation: info.generation,
            id: setup.id,
            revision: setup.revision,
            library_revision: info.library_revision,
        }
    };
    let base = inspected();
    let state = dir.join("state.json");
    let backup = dir.join("state.before-signals.json");
    let before = fs::read(&state).unwrap();
    let save = || Action::StudioSave {
        expected: base.clone(),
        mode: SaveMode::Create,
        document: serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap(),
    };
    fs::create_dir(&backup).unwrap();
    assert_eq!(call(save())["reason"], "persistence_failed");
    assert_eq!(fs::read(&state).unwrap(), before);
    assert_eq!(inspected(), base);
    fs::remove_dir(&backup).unwrap();
    let result = call(save());
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["status"]["state"], "paused");
    assert_eq!(result["setup"]["document"]["revision"], 1);
    assert_eq!(result["studio"]["library_revision"], 1);
    assert_eq!(fs::read(&backup).unwrap(), before);
    assert_eq!(
        fs::metadata(&backup).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(call(save())["reason"], "conflict");
    assert_eq!(
        call(Action::StudioResume { expected: base })["reason"],
        "conflict"
    );
    assert!(h.log().is_empty());
    let saved = inspected();
    h.stop();
    h.start(PROFILE);
    assert_eq!(
        call(Action::StudioResume { expected: saved })["reason"],
        "conflict"
    );
    let ready = inspected();
    assert_eq!(ready.id, "cpu-meter");
    assert_eq!(
        call(Action::LibraryGet {
            id: ready.id.clone()
        })["library"]["document"],
        result["setup"]["document"]
    );
    let resume = call(Action::StudioResume {
        expected: ready.clone(),
    });
    assert_eq!(resume["status"]["state"], "active", "{resume}");
    let rejected = call(Action::StudioSave {
        expected: ready.clone(),
        mode: SaveMode::Active,
        document: serde_json::from_value(result["setup"]["document"].clone()).unwrap(),
    });
    assert_eq!(rejected["reason"], "pause_required");
    // Each control connection is already closed. The engine owns sampling and output.
    let deadline = Instant::now() + Duration::from_secs(7);
    let preview = loop {
        let value = call(Action::Preview);
        if value["sample"]["health"] == "ready" {
            break value;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(50));
    };
    let expected: Vec<u8> = serde_json::from_value(preview["preview"]["rgb"].clone()).unwrap();
    h.wait_frame(0, |rgb| rgb == expected);
    let written = h.frames().len();
    h.wait_frame(written + 2, |_| true);
    assert_eq!(h.cli(&["control", "pause"])["status"]["state"], "paused");
    assert!(h.log().lines().last() == Some("close"));
    assert_eq!(fs::read(&backup).unwrap(), before);
    h.stop();
    fs::rename(&state, dir.join("preserved-v2.json")).unwrap();
    fs::copy(&backup, &state).unwrap();
    h.start(PROFILE);
    assert_eq!(inspected().id, "layer-demo");
    h.stop();
}

#[test]
fn studio_live_dashboard_matches_the_fake_keyboard_without_a_studio_client() {
    let mut h = Harness::new();
    let doc: underglow::setup::SetupDocument =
        serde_json::from_str(include_str!("../examples/system-dashboard.json")).unwrap();
    let profile = h.dir.join("system-dashboard.toml");
    fs::write(
        &profile,
        toml::to_string(&std::collections::BTreeMap::from([("setup", doc)])).unwrap(),
    )
    .unwrap();
    h.start(profile.to_str().unwrap());
    assert!(h.log().is_empty());
    h.cli(&["control", "resume"]);
    // The active renderer alone has to keep all three workers running.
    std::thread::sleep(Duration::from_millis(1500));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let result = h.cli(&["control", "preview"]);
        let samples = &result["samples"];
        if samples["cpu.usage"]["health"] == "ready"
            && samples["memory.usage"]["health"] == "ready"
            && matches!(
                samples["battery.level"]["health"].as_str(),
                Some("ready" | "unavailable")
            )
        {
            let level = &samples["battery.level"];
            let arrows = &result["preview"]["meters"]["battery-arrows"];
            assert_eq!(arrows["health"], level["health"]);
            assert_eq!(
                arrows["lit_count"],
                level["value_bp"].as_u64().unwrap_or(0) / 2500
            );
            let expected: Vec<u8> =
                serde_json::from_value(result["preview"]["rgb"].clone()).unwrap();
            let written = h.wait_frame(0, |frame| frame == expected);
            // Preview and output share a key map. Check the SDK columns
            // independently so a shared offset error cannot pass unnoticed.
            let cpu = samples["cpu.usage"]["value_bp"].as_u64().unwrap();
            let lit = (cpu * 12 / 10000) as usize;
            for (column, rgb) in written.chunks_exact(3).take(17).enumerate() {
                assert_eq!(
                    rgb != [0; 3],
                    (1..=lit).contains(&column),
                    "column {column}"
                );
            }
            break;
        }
        assert!(Instant::now() < deadline, "no live frame: {samples}");
        std::thread::sleep(Duration::from_millis(100));
    }
    h.cli(&["control", "pause"]);
    assert_eq!(h.log().lines().last(), Some("close"));
    h.stop();
}
