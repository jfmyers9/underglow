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
        self.start_with(self.command(), profile);
    }
    fn start_with(&mut self, mut command: Command, profile: &str) {
        self.engine = Some(
            command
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
            command_revision: None,
            source_revision: None,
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
fn studio_light_bar_uses_direct_output_and_resets_when_disabled() {
    use underglow::control::{self, Action};
    use underglow::setup_edits::LayerEdit;

    let mut h = Harness::new();
    let profile = h.dir.join("bar.toml");
    fs::write(
        &profile,
        r#"
schema_version = 1
brightness = 255
[setup]
schema_version = 1
id = "bar-test"
name = "Light bar"
[[setup.layers]]
id = "bar"
name = "Bar"
renderer = { kind = "solid", color = [20, 80, 150] }
target = { kind = "selection", keys = ["LightBar"] }
"#,
    )
    .unwrap();
    h.start(profile.to_str().unwrap());
    h.cli(&["control", "resume"]);
    h.wait_frame(1, |_| true);
    assert!(
        h.log()
            .lines()
            .any(|line| line == format!("bar {}", "145096".repeat(10)))
    );

    let result = control::request(
        &h.dir.join("runtime"),
        Action::SetupEdit {
            expected_revision: 0,
            edits: vec![LayerEdit::Enable {
                id: "bar".into(),
                enabled: false,
            }],
        },
    )
    .unwrap();
    assert_eq!(result["ok"], true, "{result}");
    h.wait_frame(h.frames().len() + 2, |_| true);
    h.stop();
    let log = h.log();
    assert_eq!(log.matches("bar reset").count(), 1);
    assert_eq!(log.matches("open").count(), 1);
}

#[test]
fn studio_writes_ten_distinct_rgb_triples_in_led_order() {
    let mut h = Harness::new();
    let profile = h.dir.join("leds.toml");
    let mut setup = String::from(
        "schema_version=1\nbrightness=255\n[setup]\nschema_version=1\nid='leds'\nname='LEDs'\n",
    );
    let mut expected = String::from("bar ");
    for n in 1..=10 {
        setup.push_str(&format!(
            r#"
[[setup.layers]]
id = "led-{n}"
name = "LED {n}"
renderer = {{kind="solid",color=[{n},20,150]}}
target = {{kind="selection",keys=["LightBar{n}"]}}
"#
        ));
        expected.push_str(&format!("{n:02x}1496"));
    }
    fs::write(&profile, setup).unwrap();
    h.start(profile.to_str().unwrap());
    h.cli(&["control", "resume"]);
    h.wait_frame(2, |bytes| bytes.iter().all(|&b| b == 0));
    assert!(h.log().lines().any(|line| line == expected));
    let preview = h.cli(&["control", "preview"]);
    assert_eq!(
        preview["preview"]["light_bar_leds"][9],
        serde_json::json!([10, 20, 150])
    );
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

#[test]
fn studio_api_output_is_guarded_persistent_and_independent_of_the_window() {
    use serde_json::json;
    use underglow::control::{self, Action, SaveMode, StudioBase, api};
    let mut h = Harness::new();
    let dir = h.dir.join("runtime");
    let start = |h: &mut Harness| {
        let mut cmd = h.command();
        cmd.env("CI", "1"); // Offline API fixtures, fake SDK output still enabled.
        h.start_with(cmd, PROFILE);
    };
    start(&mut h);
    let call = |action| control::request(&dir, action).unwrap();
    let inspect = |rev| {
        let info = control::discover(&dir).unwrap().studio.unwrap();
        let active = info.active_setup.unwrap();
        StudioBase {
            generation: info.generation,
            id: active.id,
            revision: active.revision,
            library_revision: info.library_revision,
            command_revision: None,
            source_revision: Some(rev),
        }
    };
    let setup = h
        .command()
        .args(["api-dev", "--state-dir"])
        .arg(&dir)
        .args([
            "--fixture",
            "tests/fixtures/api-series.json",
            "test",
            "examples/api-series.json",
            "--send-to",
            "example.org",
            "--save-at",
            "0",
        ])
        .output()
        .unwrap();
    assert!(
        setup.status.success(),
        "{}",
        String::from_utf8_lossy(&setup.stderr)
    );
    let source: Value = serde_json::from_str(
        std::str::from_utf8(&setup.stdout)
            .unwrap()
            .lines()
            .last()
            .unwrap(),
    )
    .unwrap();
    let id = source["sources"][0]["connection_id"].as_str().unwrap();
    let field = source["sources"][0]["field_ids"][0].as_str().unwrap();
    let mut doc: Value = serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
    doc["schema_version"] = json!(4);
    doc["signals"][0] = json!({"id":"load","source":"api","name":"Wind","connection_id":id,
        "field_id":field,"unit":"m/s","min_milli":-5000,"max_milli":0});
    let save = |revision| {
        call(Action::StudioSave {
            expected: inspect(revision),
            mode: SaveMode::Create,
            document: serde_json::from_value(doc.clone()).unwrap(),
        })
    };
    let before = fs::read(dir.join("state.json")).unwrap();
    assert_eq!(save(0)["reason"], "source_changed");
    let saved = save(1);
    assert_eq!(saved["ok"], true, "{saved}");
    assert_eq!(
        fs::read(dir.join("state.before-api-signals.json")).unwrap(),
        before
    );
    assert!(
        !String::from_utf8(fs::read(dir.join("state.json")).unwrap())
            .unwrap()
            .contains("example.org")
    );
    let resume = |revision| {
        call(Action::StudioResume {
            expected: inspect(revision),
        })
    };
    assert_eq!(resume(1)["reason"], "source_unavailable");
    assert_eq!(call(Action::Resume)["ok"], false);
    assert!(h.log().is_empty());
    h.stop();
    start(&mut h);
    assert_eq!(
        call(Action::LibraryGet {
            id: "cpu-meter".into()
        })["library"]["document"]["signals"],
        doc["signals"]
    );
    let edit = |rev, enable| {
        let base = inspect(rev);
        let guard = api::Guard {
            id: id.into(),
            revision: rev.to_string(),
            library_revision: base.library_revision.to_string(),
        };
        let command = if enable {
            api::Command::Enable {
                guard,
                host: "example.org".into(),
            }
        } else {
            api::Command::Disable { guard }
        };
        let r = call(Action::Api {
            generation: base.generation,
            command: Box::new(command),
        });
        assert_eq!(r["ok"], true, "{r}");
    };
    edit(1, true);
    assert_eq!(resume(1)["reason"], "source_changed");
    let active = resume(2);
    assert_eq!(active["status"]["state"], "active", "{active}");
    // No studio-readings or preview requests precede these hardware frames.
    let three = |frame: &[u8]| {
        frame
            .chunks_exact(3)
            .take(17)
            .enumerate()
            .all(|(col, rgb)| (rgb != [0; 3]) == (1..=3).contains(&col))
    };
    h.wait_frame(0, three);
    let preview = call(Action::Preview);
    assert_eq!(
        preview["preview"]["meters"]["meter"]["lit_count"], 3,
        "{preview}"
    );
    // Simulate process loss without issuing Stop (which intentionally pauses).
    let mut engine = h.engine.take().unwrap();
    engine.kill().unwrap();
    engine.wait().unwrap();
    let written = h.frames().len();
    h.engine = Some(
        h.command()
            .env("CI", "1")
            .arg("engine")
            .stdout(Stdio::null())
            .stderr(Stdio::from(File::create(h.dir.join("engine.log")).unwrap()))
            .spawn()
            .unwrap(),
    );
    h.wait_frame(written, three);
    let stale = inspect(2);
    edit(2, false);
    h.wait_frame(h.frames().len() + 1, |rgb| rgb.iter().all(|v| *v == 0));
    assert_eq!(
        call(Action::StudioPause { expected: stale })["reason"],
        "source_changed"
    );
    assert_eq!(call(Action::Status)["status"]["state"], "active");
    edit(3, true);
    h.wait_frame(h.frames().len(), three);
    let configure = |revision, seconds| {
        let base = inspect(revision);
        call(Action::Api {
            generation: base.generation,
            command: Box::new(api::Command::Configure {
                guard: api::Guard {
                    id: id.into(),
                    revision: revision.to_string(),
                    library_revision: base.library_revision.to_string(),
                },
                name: "My sensor".into(),
                interval_seconds: seconds,
            }),
        })
    };
    let renamed = configure(4, 60);
    assert_eq!(renamed["api"]["sources"][0]["enabled"], true);
    assert_eq!(configure(4, 900)["ok"], false);
    let changed = configure(5, 900);
    assert_eq!(changed["api"]["sources"][0]["enabled"], false);
    assert_eq!(changed["api"]["sources"][0]["references"][0], "CPU meter");
    h.wait_frame(h.frames().len() + 1, |rgb| rgb.iter().all(|v| *v == 0));
    h.stop();
}

#[path = "fixtures/command_sources.rs"]
mod command_sources;

#[test]
fn studio_command_keyboard_requires_session_approval_and_runs_without_preview() {
    command_layers(false);
}

#[test]
fn disk_indicator_and_meter_use_one_approved_source_and_clear_together() {
    command_layers(true);
}

fn command_layers(indicator: bool) {
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;
    use underglow::control::{self, Action, SaveMode, StudioBase};
    let mut h = Harness::new();
    let dir = h.dir.join("runtime");
    let mut engine = h.command();
    engine.env("CI", "1");
    h.start_with(engine, PROFILE);
    let store = command_sources::command_store();
    let path = dir.join("command-sources.json");
    fs::write(&path, store.to_string()).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let source = &store["sources"][0];
    let id = source["connection_id"].as_str().unwrap();
    let call = |action| control::request(&dir, action).unwrap();
    let inspect = || {
        let info = control::discover(&dir).unwrap().studio.unwrap();
        let active = info.active_setup.unwrap();
        StudioBase {
            generation: info.generation,
            id: active.id,
            revision: active.revision,
            library_revision: info.library_revision,
            command_revision: info.command_revision,
            source_revision: None,
        }
    };
    let mut doc: Value = serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
    doc["schema_version"] = json!(5);
    doc["signals"][0] = json!({"id":"load","name":"Disk used","source":"command","connection_id":id,
        "field_id":source["fields"][0]["field_id"],"unit":"%","min_milli":0,"max_milli":100000});
    if indicator {
        doc["schema_version"] = json!(7);
        let mut alert = doc["layers"][0].clone();
        alert["id"] = json!("alert");
        alert["target"]["keys"] = json!(["Escape"]);
        alert["renderer"] = json!({"kind":"threshold-indicator","signal_id":"load","threshold":{
            "bands":[{"value_milli":44000,"color":[255,170,0]}]}});
        doc["layers"].as_array_mut().unwrap().push(alert);
    }
    // An unused command must not prevent activation or create demand.
    doc["signals"].as_array_mut().unwrap().push(json!({"id":"unused","name":"Unused","source":"command",
        "connection_id":"missing","field_id":"missing","unit":"","min_milli":0,"max_milli":100000}));
    let save = call(Action::StudioSave {
        expected: inspect(),
        mode: SaveMode::Create,
        document: serde_json::from_value(doc).unwrap(),
    });
    assert_eq!(save["ok"], true, "{save}");
    let resume = || {
        call(Action::StudioResume {
            expected: inspect(),
        })
    };
    assert_eq!(resume()["reason"], "source_unavailable");
    let command =
        |args: &[&str]| h.cli(&[&["control", "command"][..], args].concat())["command"].clone();
    let confirm = |purpose| {
        let review = command(&["review", id, purpose]);
        assert_eq!(review["fixture"], true);
        command(&["confirm", review["ticket"].as_str().unwrap()])
    };
    let test = confirm("test");
    let deadline = Instant::now() + Duration::from_secs(3);
    while command(&["result", test["job"].as_str().unwrap()])["state"] != "ready" {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(resume()["reason"], "source_unavailable");
    assert_eq!(confirm("live")["state"], "approved");
    for revision in [None, Some(0)] {
        let stale = StudioBase {
            command_revision: revision,
            ..inspect()
        };
        assert_eq!(
            call(Action::StudioResume { expected: stale })["reason"],
            "source_changed"
        );
    }
    assert_eq!(call(Action::Resume)["ok"], false);
    assert!(h.log().is_empty());
    let result = resume();
    assert_eq!(result["status"]["state"], "active", "{result}");
    // No explicit reading or preview request. SDK column zero is Escape.
    let written = h.wait_frame(0, |rgb| {
        rgb.chunks_exact(3)
            .enumerate()
            .all(|(col, c)| (c != [0; 3]) == ((1..=5).contains(&col) || (indicator && col == 0)))
    });
    let preview = call(Action::Preview);
    assert_eq!(preview["preview"]["meters"]["meter"]["value_milli"], 44000);
    if indicator {
        assert_eq!(preview["preview"]["visualizations"]["alert"]["band"], 0);
        assert!(written[0] > written[1] && written[1] > written[2]);
    }
    assert_eq!(
        serde_json::to_value(written).unwrap(),
        preview["preview"]["rgb"]
    );
    let snapshot: Value =
        serde_json::from_slice(&fs::read(dir.join("state.json")).unwrap()).unwrap();
    assert_eq!(snapshot["enabled"], false);
    assert_eq!(command(&["list"])["sources"][0]["hardware"], true);
    assert_eq!(
        call(Action::StudioPause {
            expected: inspect()
        })["status"]["state"],
        "paused"
    );
    assert_eq!(command(&["list"])["sources"][0]["hardware"], false);
    assert_eq!(h.log().lines().last(), Some("close"));
    assert_eq!(resume()["status"]["state"], "active");
    command(&["stop", id]);
    h.wait_frame(h.frames().len() + 1, |rgb| rgb.iter().all(|c| *c == 0));
    assert_eq!(
        call(Action::Preview)["preview"]["meters"]["meter"]["health"],
        "unavailable"
    );
    assert_eq!(call(Action::Status)["status"]["state"], "active");
    h.stop();
}

#[test]
fn temperature_wash_reopens_and_drives_the_whole_keyboard_from_one_weather_poll() {
    use serde_json::json;
    use underglow::control::{self, Action, SaveMode, StudioBase, api};
    let mut h = Harness::new();
    let dir = h.dir.join("runtime");
    let start = |h: &mut Harness| {
        let mut command = h.command();
        command
            .env("CI", "1")
            .env("UNDERGLOW_FIXTURE_BENCH", "healthy");
        h.start_with(command, PROFILE);
    };
    start(&mut h);
    let call = |action| control::request(&dir, action).unwrap();
    let base = |rev| {
        let info = control::discover(&dir).unwrap().studio.unwrap();
        let active = info.active_setup.unwrap();
        StudioBase {
            generation: info.generation,
            id: active.id,
            revision: active.revision,
            library_revision: info.library_revision,
            command_revision: None,
            source_revision: Some(rev),
        }
    };
    let mut definition: Value =
        serde_json::from_str(include_str!("../examples/api-weather.json")).unwrap();
    definition["fields"].as_array_mut().unwrap().truncate(1);
    let path = h.dir.join("temperature.json");
    fs::write(&path, definition.to_string()).unwrap();
    let out = h
        .command()
        .args(["api-dev", "--state-dir"])
        .arg(&dir)
        .args([
            "--fixture",
            "tests/fixtures/open_meteo_current.json",
            "test",
        ])
        .arg(path)
        .args(["--send-to", "api.open-meteo.com", "--save-at", "0"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let listing: Value = serde_json::from_str(
        std::str::from_utf8(&out.stdout)
            .unwrap()
            .lines()
            .last()
            .unwrap(),
    )
    .unwrap();
    let source = &listing["sources"][0];
    let id = source["connection_id"].as_str().unwrap();
    let field = source["field_ids"][0].as_str().unwrap();
    let mut doc: Value =
        serde_json::from_str(include_str!("../examples/temperature-wash.json")).unwrap();
    doc["signals"][0]["connection_id"] = json!(id);
    doc["signals"][0]["field_id"] = json!(field);
    let save = |rev| {
        call(Action::StudioSave {
            expected: base(rev),
            mode: SaveMode::Create,
            document: serde_json::from_value(doc.clone()).unwrap(),
        })
    };
    let resume = |rev| {
        call(Action::StudioResume {
            expected: base(rev),
        })
    };
    let original = fs::read(dir.join("state.json")).unwrap();
    assert_eq!(save(0)["reason"], "source_changed");
    let saved = save(1);
    assert_eq!(saved["ok"], true, "{saved}");
    assert_eq!(
        fs::read(dir.join("state.before-color-scales.json")).unwrap(),
        original
    );
    assert_eq!(resume(1)["reason"], "source_unavailable");
    assert!(h.log().is_empty());
    h.stop();
    start(&mut h);
    let reopened = call(Action::LibraryGet {
        id: "temperature-wash".into(),
    });
    assert_eq!(reopened["library"]["document"]["layers"], doc["layers"]);
    assert_eq!(reopened["library"]["document"]["signals"], doc["signals"]);
    let toggle = |rev, enabled| {
        let expected = base(rev);
        let guard = api::Guard {
            id: id.into(),
            revision: rev.to_string(),
            library_revision: expected.library_revision.to_string(),
        };
        let command = if enabled {
            api::Command::Enable {
                guard,
                host: "api.open-meteo.com".into(),
            }
        } else {
            api::Command::Disable { guard }
        };
        let reply = call(Action::Api {
            generation: expected.generation,
            command: Box::new(command),
        });
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(reply["api"]["sources"][0]["used_by_active"], true);
    };
    toggle(1, true);
    assert_eq!(resume(1)["reason"], "source_changed");
    let active = resume(2);
    assert_eq!(active["status"]["state"], "active", "{active}");
    // No Studio discovery, field leases or preview request until the SDK gets the frame.
    let expected: Vec<u8> = (0..6 * 21)
        .flat_map(|i| if i % 21 < 17 { [33, 151, 143] } else { [0; 3] })
        .collect();
    h.wait_frame(0, |rgb| rgb == expected);
    let preview = call(Action::Preview);
    assert_eq!(preview["preview"]["rgb"], json!(expected));
    assert_eq!(
        preview["preview"]["visualizations"]["weather-base"]["resolved_rgb"],
        json!([47, 215, 203])
    );
    let reading = api::readings(
        &dir,
        &base(2).generation,
        &[],
        &[api::FieldKey {
            connection_id: id.into(),
            field_id: field.into(),
        }],
    )
    .unwrap();
    assert_eq!(reading.fields[0].value_milli, Some(4800));
    assert!(reading.fields[0].weather);
    assert_eq!(reading.fields[0].sequence, "1");
    assert!(
        control::discover(&dir)
            .unwrap()
            .studio
            .unwrap()
            .weather_wait
            .is_none()
    );
    let pause = call(Action::StudioPause { expected: base(2) });
    assert_eq!(pause["status"]["state"], "paused");
    let mut mixed = doc.clone();
    mixed["id"] = json!("wash-meter");
    let meter: Value = serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
    let mut layer = meter["layers"][0].clone();
    layer["renderer"]["signal_id"] = json!("temperature");
    mixed["layers"].as_array_mut().unwrap().push(layer);
    let saved = call(Action::StudioSave {
        expected: base(2),
        mode: SaveMode::Create,
        document: serde_json::from_value(mixed).unwrap(),
    });
    assert_eq!(saved["ok"], true, "{saved}");
    let count = h.frames().len();
    assert_eq!(resume(2)["status"]["state"], "active");
    let overlay = call(Action::Preview);
    assert_eq!(overlay["preview"]["meters"]["meter"]["lit_count"], 3);
    let pixels: Vec<u8> = serde_json::from_value(overlay["preview"]["rgb"].clone()).unwrap();
    assert_ne!(pixels, expected);
    h.wait_frame(count, |frame| frame == pixels);
    toggle(2, false);
    h.wait_frame(h.frames().len(), |frame| frame.iter().all(|v| *v == 0));
    h.stop();
    assert_eq!(
        fs::read_to_string(h.dir.join("engine.log"))
            .unwrap()
            .matches("fixture-start")
            .count(),
        1
    );
}

#[test]
fn studio_live_battery_pulse_only_writes_arrows_to_the_capture_sdk() {
    let mut h = Harness::new();
    let doc: underglow::setup::SetupDocument =
        serde_json::from_str(include_str!("../examples/battery-pulse.json")).unwrap();
    let profile = h.dir.join("pulse.toml");
    fs::write(
        &profile,
        toml::to_string(&std::collections::BTreeMap::from([("setup", doc)])).unwrap(),
    )
    .unwrap();
    h.start(profile.to_str().unwrap());
    assert!(h.log().is_empty());
    h.cli(&["control", "resume"]);
    let deadline = Instant::now() + Duration::from_secs(12);
    let (mut min, mut max) = (255, 0);
    let mut completed = false;
    let mut seen = 0;
    loop {
        let reply = h.cli(&["control", "preview"]);
        let reading = &reply["preview"]["visualizations"]["battery-arrows"];
        let sample = &reply["samples"]["battery.level"];
        assert_eq!(reading["health"], sample["health"]);
        if let Some(level) = sample["value_bp"].as_u64() {
            assert_eq!(reading["period_ms"], 1500 + (4500 * level + 5000) / 10000);
            assert_eq!(reading["active"], true);
            for rgb in h.frames().into_iter().skip(seen) {
                seen += 1;
                let arrow = &rgb[3 * (4 * 21 + 15)..3 * (4 * 21 + 16)];
                for (i, cell) in rgb.chunks_exact(3).enumerate() {
                    if matches!((i / 21, i % 21), (4, 15) | (5, 14..=16)) {
                        assert_eq!(cell, arrow);
                    } else {
                        assert_eq!(cell, [0; 3]);
                    }
                }
                if arrow[1] > 0 {
                    min = min.min(arrow[1]);
                    max = max.max(arrow[1]);
                    completed |= max >= 205 && arrow[1] <= 36;
                }
            }
            if completed {
                println!(
                    "Live battery {}%, cycle {} ms, captured arrow green channel {min}..{max}",
                    level as f64 / 100.,
                    reading["period_ms"]
                );
                break;
            }
        } else if sample["health"] == "unavailable" {
            assert!(reading["period_ms"].is_null());
            assert_eq!(reading["active"], false);
            h.wait_frame(0, |rgb| rgb.iter().all(|c| *c == 0));
            println!("Battery unavailable, captured a transparent contribution");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "no changing battery frame: {reading}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    h.cli(&["control", "pause"]);
    assert_eq!(h.log().lines().last(), Some("close"));
    h.stop();
}
