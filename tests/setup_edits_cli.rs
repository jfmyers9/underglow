//! Real IPC/CAS/persistence acceptance; no SDK, HID, GUI, or producer is started.
#![cfg(unix)]
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

#[path = "fixtures/command_sources.rs"]
mod command_sources;

static NEXT: AtomicUsize = AtomicUsize::new(0);
struct Harness {
    dir: PathBuf,
    child: Option<Child>,
}
impl Harness {
    fn new(config: &str) -> Self {
        let dir = PathBuf::from(format!(
            "/tmp/ug-edits-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("home")).unwrap();
        fs::write(dir.join("profile.toml"), config).unwrap();
        let mut harness = Self { dir, child: None };
        harness.start();
        harness
    }
    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_underglow"));
        command
            .env("HOME", self.dir.join("home"))
            .env("WOOTING_STATE_DIR", self.dir.join("runtime"))
            .env("WOOTING_DEV_SIMULATION", "1")
            .env("WOOTING_RGB_SDK_PATH", "/must-not-open-rgb-sdk")
            .env("WOOTING_ANALOG_SDK_PATH", "/must-not-open-analog-sdk");
        command
    }
    fn start(&mut self) {
        self.child = Some(
            self.command()
                .args(["engine", "--paused", "--config"])
                .arg(self.dir.join("profile.toml"))
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.dir.join("runtime/state.json").exists()
            || std::os::unix::net::UnixStream::connect(self.dir.join("runtime/control.sock"))
                .is_err()
        {
            assert!(self.child.as_mut().unwrap().try_wait().unwrap().is_none());
            assert!(Instant::now() < deadline, "engine startup timeout");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn call(&self, args: &[&str], input: Option<&str>, ok: bool) -> Value {
        let mut child = self
            .command()
            .arg("control")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(input) = input {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
        }
        drop(child.stdin.take());
        let output = child.wait_with_output().unwrap();
        assert_eq!(
            output.status.success(),
            ok,
            "{} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }
    fn show(&self) -> Value {
        self.call(&["setup", "show"], None, true)["setup"].clone()
    }
    fn stop(&mut self) {
        self.call(&["stop"], None, true);
        assert!(self.child.take().unwrap().wait().unwrap().success());
    }
    fn disk(&self) -> Vec<u8> {
        fs::read(self.dir.join("runtime/state.json")).unwrap()
    }
}
impl Drop for Harness {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn sharing_preview_and_rebinding_store_only_a_new_library_copy_with_no_activation_or_trust_change()
{
    use underglow::connection_registry::ConnectionRegistry;
    use underglow::setup::SetupDocument;
    use underglow::setup_sharing::{self, BindingMapping, Format, ImportPreview};
    let config = format!(
        "{}\n{}",
        include_str!("../examples/layers-profile.toml"),
        r#"
[[connectors]]
id = 'private-fixture'
source = 'pi'
command = ['/never-launch-sharing-fixture']
env = { TOKEN = 'SHARING_PRIVATE_FIXTURE' }
working_dir = '/never-open-sharing-fixture'
enabled = false
trusted = true
"#
    );
    let mut harness = Harness::new(&config);
    let original = harness.show();
    let disk = harness.disk();
    let connections_path = harness.dir.join("runtime/connections.json");
    let connections_before = fs::read(&connections_path).unwrap();
    let registry = ConnectionRegistry::from_json(&connections_before).unwrap();
    let mut document: SetupDocument = serde_json::from_value(original["document"].clone()).unwrap();
    document.layers[1].activation = underglow::setup::Activation::WhileState {
        source: "pi".into(),
        instance: None,
        state: Some("working".into()),
    };
    let exported = setup_sharing::export_document(&document, Format::Json).unwrap();
    assert!(!exported.contains("SHARING_PRIVATE_FIXTURE"));
    assert!(!exported.contains("never-launch"));
    let preview = ImportPreview::parse(exported.as_bytes(), Format::Json).unwrap();
    let library = harness.call(&["library", "list"], None, true)["library"].clone();
    let existing_ids = library["setups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert!(
        preview
            .prepare("shared-copy", &[], &registry, &existing_ids)
            .is_err()
    );
    let mappings = preview
        .bindings()
        .into_iter()
        .map(|binding| BindingMapping {
            key: binding.key,
            source: "pi".into(),
            instance: None,
        })
        .collect::<Vec<_>>();
    let candidate = preview
        .prepare("shared-copy", &mappings, &registry, &existing_ids)
        .unwrap();
    let mut malicious: Value = serde_json::from_str(&exported).unwrap();
    malicious["trusted"] = json!(true);
    assert!(ImportPreview::parse(malicious.to_string().as_bytes(), Format::Json).is_err());
    assert_eq!(
        harness.disk(),
        disk,
        "all preview/invalid/cancel work is read-only"
    );
    assert_eq!(harness.show(), original);
    let mutation = json!({"op":"store","document":candidate.document});
    let revision = library["revision"].as_u64().unwrap();
    let stored = harness.call(
        &[
            "library",
            "update",
            "--expected-revision",
            &revision.to_string(),
        ],
        Some(&mutation.to_string()),
        true,
    );
    assert_eq!(stored["status"]["enabled"], false);
    assert_eq!(stored["library"]["current_id"], document.id);
    assert_eq!(
        harness.show(),
        original,
        "Store never switches active setup"
    );
    assert_eq!(fs::read(&connections_path).unwrap(), connections_before);
    let new_disk = harness.disk();
    harness.call(
        &[
            "library",
            "update",
            "--expected-revision",
            &revision.to_string(),
        ],
        Some(&mutation.to_string()),
        false,
    );
    assert_eq!(
        harness.disk(),
        new_disk,
        "stale import store cannot overwrite"
    );
    let retrieved = harness.call(&["library", "get", "shared-copy"], None, true);
    assert_eq!(retrieved["library"]["document"], mutation["document"]);
    assert!(!harness.dir.join("runtime/lighting.lock").exists());
    harness.stop();
}

#[test]
fn atomic_renderer_edit_preserves_outer_config_and_survives_restart_without_hardware() {
    let config = format!(
        "{}\n{}",
        include_str!("../examples/layers-profile.toml"),
        r#"
[[connectors]]
id = 'retained'
source = 'pi'
command = ['/must-not-run-provider']
enabled = false
trusted = true
"#
    );
    let mut harness = Harness::new(&config);
    let original = harness.show();
    let before_disk = harness.disk();
    harness.call(&["setup", "show"], None, true);
    assert_eq!(harness.disk(), before_disk, "show must be read-only");
    let edit = json!([{"op":"update", "id":"matrix", "patch":{"renderer":{"kind":"effect", "effect":"aurora", "palette":"ocean", "speed":170}}}]);
    let result = harness.call(
        &["setup", "edit", "--expected-revision", "0"],
        Some(&edit.to_string()),
        true,
    );
    let mut expected = original["document"].clone();
    expected["layers"][0]["renderer"] = edit[0]["patch"]["renderer"].clone();
    expected["revision"] = json!(1);
    assert_eq!(result["setup"]["document"], expected);
    assert_eq!(result["status"]["enabled"], false);
    let saved: Value = serde_json::from_slice(&harness.disk()).unwrap();
    let mut outer_before: toml::Value = toml::from_str(&config).unwrap();
    let mut outer_after: toml::Value = toml::from_str(saved["config"].as_str().unwrap()).unwrap();
    outer_before.as_table_mut().unwrap().remove("setup");
    // Startup migrates machine-local producers out of visual configuration.
    outer_before.as_table_mut().unwrap().remove("connectors");
    outer_after.as_table_mut().unwrap().remove("setup");
    assert_eq!(outer_after, outer_before);
    for (revision, input) in [
        ("0", edit.to_string()), // stale
        ("1", json!([{"op":"remove","id":"missing"}]).to_string()),
        ("1", json!([{"op":"update","id":"matrix","patch":{"renderer":{"kind":"effect","effect":"aurora","speed":0}}}]).to_string()),
        ("1", "[{\"op\":\"execute\",\"command\":[\"sh\"]}]".into()),
        ("1", "malformed".into()),
    ] {
        let before = harness.disk();
        harness.call(&["setup", "edit", "--expected-revision", revision], Some(&input), false);
        assert_eq!(harness.disk(), before);
        assert_eq!(harness.show()["document"], expected);
    }
    harness.call(&["resume"], None, false);
    harness.call(&["preview"], None, true);
    assert!(
        !harness.dir.join("runtime/hardware.lock").exists(),
        "edit/show/preview or rejected resume acquired an SDK lease"
    );
    harness.stop();
    harness.start();
    assert_eq!(harness.show()["document"], expected);
    assert_eq!(
        harness.call(&["status"], None, true)["status"]["state"],
        "paused"
    );
    // Imported revision and setup identity must not reset the local CAS epoch.
    expected["id"] = json!("different-setup");
    expected["revision"] = json!(0);
    let replaced = harness.call(
        &["setup", "replace", "--expected-revision", "1"],
        Some(&expected.to_string()),
        true,
    );
    assert_eq!(replaced["setup"]["revision"], 2);
    assert_eq!(replaced["setup"]["document"]["id"], "different-setup");
}

#[test]
fn compatibility_show_is_read_only_and_replacement_is_validated_before_save() {
    let harness = Harness::new(
        "effect = 'matrix'\nbrightness = 99\n[signal]\nkind='command-pulse'\ncommand=['never-run']\n",
    );
    let before = harness.disk();
    assert_eq!(harness.show(), json!({"revision":0,"document":null}));
    assert_eq!(harness.disk(), before);
    harness.call(
        &["setup", "edit", "--expected-revision", "0"],
        Some("[{\"op\":\"remove\",\"id\":\"x\"}]"),
        false,
    );
    let mut draft =
        underglow::setup::SetupDocument::from_toml(include_str!("../examples/layer-setup.toml"))
            .unwrap();
    // Pure model validity is insufficient: competing analog consumers fail compile.
    for layer in &mut draft.layers {
        layer.renderer = underglow::setup::Renderer::Reactive {
            effect: underglow::reactive::ReactiveKind::Afterimage,
            palette: None,
        };
    }
    draft.validate().unwrap();
    harness.call(
        &["setup", "replace", "--expected-revision", "0"],
        Some(&serde_json::to_string(&draft).unwrap()),
        false,
    );
    assert_eq!(harness.disk(), before);
    let draft =
        underglow::setup::SetupDocument::from_toml(include_str!("../examples/layer-setup.toml"))
            .unwrap();
    let result = harness.call(
        &["setup", "replace", "--expected-revision", "0"],
        Some(&serde_json::to_string(&draft).unwrap()),
        true,
    );
    assert_eq!(result["setup"]["revision"], 1);
    assert_eq!(result["status"]["brightness"], 99);
    assert_eq!(result["status"]["enabled"], false);
    assert!(!harness.dir.join("runtime/hardware.lock").exists());
}

#[test]
fn named_library_duplicate_dismantle_switch_and_restart_are_atomic_and_private() {
    use std::os::unix::fs::PermissionsExt;
    let mut h = Harness::new(include_str!("../examples/layers-profile.toml"));
    let original = h.show()["document"].clone();
    let original_id = original["id"].as_str().unwrap();
    let connections_path = h.dir.join("runtime/connections.json");
    let connections = fs::read(&connections_path).unwrap();
    let list = h.call(&["library", "list"], None, true);
    assert_eq!(list["library"]["revision"], 0);
    assert_eq!(list["library"]["setups"].as_array().unwrap().len(), 1);
    assert!(list["library"]["document"].is_null());
    assert_eq!(
        fs::metadata(h.dir.join("runtime/state.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    let update = |revision: &str, mutation: Value, ok: bool| {
        h.call(
            &["library", "update", "--expected-revision", revision],
            Some(&mutation.to_string()),
            ok,
        )
    };
    update(
        "0",
        json!({"op":"duplicate","id":original_id,"new_id":"custom/../copy","name":"Mine"}),
        true,
    );
    let copy =
        h.call(&["library", "get", "custom/../copy"], None, true)["library"]["document"].clone();
    assert_eq!(copy["layers"], original["layers"]);
    update(
        "1",
        json!({"op":"switch","id":"custom/../copy","expected_setup_revision":0}),
        true,
    );
    let mut custom = h.show()["document"].clone();
    custom["name"] = json!("Dismantled by user");
    custom["layers"] = json!([]);
    custom["groups"] = json!({});
    let result = h.call(
        &["setup", "replace", "--expected-revision", "1"],
        Some(&custom.to_string()),
        true,
    );
    assert_eq!(result["library"]["revision"], 3);
    custom["revision"] = json!(2);
    assert_eq!(
        h.call(&["library", "get", "custom/../copy"], None, true)["library"]["document"],
        custom
    );
    let before = h.disk();
    for (revision, mutation) in [
        ("0", json!({"op":"delete","id":original_id})),
        ("3", json!({"op":"delete","id":"custom/../copy"})),
        (
            "3",
            json!({"op":"switch","id":original_id,"expected_setup_revision":1}),
        ),
        ("3", json!({"op":"rename","id":"custom/../copy","name":""})),
    ] {
        update(revision, mutation, false);
        assert_eq!(h.disk(), before);
        assert_eq!(h.show()["document"], custom);
    }
    update(
        "3",
        json!({"op":"switch","id":original_id,"expected_setup_revision":2}),
        true,
    );
    let returned = h.show()["document"].clone();
    assert_eq!(returned["layers"], original["layers"]);
    assert_eq!(
        h.call(&["library", "get", original_id], None, true)["library"]["document"],
        original
    );
    update(
        "4",
        json!({"op":"create","starter":"matrix","id":"starter","name":"Reusable"}),
        true,
    );
    let starter = h.call(&["library", "get", "starter"], None, true)["library"]["document"].clone();
    assert_eq!(starter["layers"].as_array().unwrap().len(), 1);
    assert_eq!(starter["layers"][0]["renderer"]["effect"], "matrix");
    assert_eq!(
        h.show()["document"],
        returned,
        "creating a saved template cannot switch or activate it"
    );
    update(
        "5",
        json!({"op":"switch","id":"starter","expected_setup_revision":3}),
        true,
    );
    let mut dismantled = h.show()["document"].clone();
    dismantled["layers"] = json!([]);
    dismantled["name"] = json!("User-owned empty setup");
    h.call(
        &["setup", "replace", "--expected-revision", "4"],
        Some(&dismantled.to_string()),
        true,
    );
    update(
        "7",
        json!({"op":"switch","id":original_id,"expected_setup_revision":5}),
        true,
    );
    let returned = h.show()["document"].clone();
    assert_eq!(fs::read(&connections_path).unwrap(), connections);
    assert!(!h.dir.join("runtime/hardware.lock").exists());
    assert!(
        !h.dir.join("custom").exists(),
        "document IDs must not become paths"
    );
    h.stop();
    h.start();
    assert_eq!(
        h.call(&["library", "list"], None, true)["library"]["revision"],
        8
    );
    assert_eq!(
        h.call(&["library", "get", "custom/../copy"], None, true)["library"]["document"],
        custom
    );
    assert_eq!(h.show()["document"], returned);
    let reopened_starter =
        h.call(&["library", "get", "starter"], None, true)["library"]["document"].clone();
    assert_eq!(reopened_starter["layers"], json!([]));
    assert_eq!(reopened_starter["name"], "User-owned empty setup");
    assert_eq!(fs::read(connections_path).unwrap(), connections);
    assert_eq!(h.call(&["status"], None, true)["status"]["state"], "paused");
}

#[test]
fn studio_discovery_matches_cli_through_edits_and_restart() {
    use underglow::control::{ControlError, discover};
    let mut engine = Harness::new(include_str!("../examples/layers-profile.toml"));
    let dir = engine.dir.join("runtime");
    let disk = engine.disk();
    let status = engine.call(&["status"], None, true);
    assert!(status.get("studio").is_none());
    let cli = engine.call(&["studio-info"], None, true);
    assert_eq!(cli["status"], status["status"]);
    let discovery = discover(&dir).unwrap();
    assert_eq!(discovery.status.state, "paused");
    assert_eq!(discovery.status.brightness, cli["status"]["brightness"]);
    let info = discovery.studio.unwrap();
    assert_eq!(info.generation, cli["studio"]["generation"]);
    assert_eq!(info.setup_versions, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    assert!(info.supports_layer_groups());
    assert!(info.supports_color_scale());
    assert!(info.features.iter().any(|f| f == "gradient-meter"));
    assert!(info.features.iter().any(|f| f == "setup-show"));
    let setup = info.active_setup.unwrap();
    let show = engine.show();
    assert_eq!(setup.id, show["document"]["id"]);
    assert_eq!(setup.name, show["document"]["name"]);
    assert_eq!(setup.revision, show["revision"]);
    assert_eq!(engine.disk(), disk);

    engine.call(&["settings", "--brightness", "134"], None, true);
    let edit = r#"[{"op":"update","id":"matrix","patch":{"brightness":80}}]"#;
    let edited = engine.call(
        &["setup", "edit", "--expected-revision", "0"],
        Some(edit),
        true,
    );
    let updated = discover(&dir).unwrap();
    assert_eq!(updated.status.brightness, 134);
    let changed = updated.studio.unwrap();
    assert_eq!(changed.generation, info.generation);
    assert_eq!(changed.active_setup.unwrap().revision, 1);
    assert_eq!(changed.library_revision, edited["library"]["revision"]);
    engine.stop();
    assert!(matches!(discover(&dir), Err(ControlError::Unavailable(_))));
    engine.start();
    let restarted = discover(&dir).unwrap().studio.unwrap();
    assert_ne!(restarted.generation, info.generation);
    assert_eq!(restarted.active_setup.unwrap().revision, 1);
    assert!(!dir.join("lighting.lock").exists());
    engine.stop();
}

#[test]
fn studio_v2_setup_in_simulation_round_trips_without_persisting_a_sample() {
    let mut engine = Harness::new(include_str!("../examples/layers-profile.toml"));
    let mut document: underglow::setup::SetupDocument =
        serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
    document.id = engine.show()["document"]["id"].as_str().unwrap().into();
    engine.call(
        &["setup", "replace", "--expected-revision", "0"],
        Some(&serde_json::to_string(&document).unwrap()),
        true,
    );
    document.revision = 1;
    assert_eq!(engine.show()["document"], json!(document));
    let before = engine.disk();
    let preview = engine.call(&["preview"], None, true);
    assert_eq!(preview["preview"]["meters"]["meter"]["health"], "warming");
    assert!(preview["sample"]["value_bp"].is_null());
    assert_eq!(preview["status"]["state"], "paused");
    let info = engine.call(&["studio-info"], None, true);
    assert!(
        info["studio"]["features"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "studio-sample")
    );
    let dir = engine.dir.join("runtime");
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        assert!(
            Instant::now() < deadline,
            "CPU meter never produced a matching frame"
        );
        std::thread::sleep(Duration::from_millis(100));
        let sample = underglow::control::cpu_sample(&dir).unwrap();
        assert_eq!(sample.generation, info["studio"]["generation"]);
        let Some(bp) = sample.value_bp else { continue };
        let frame = engine.call(&["preview"], None, true);
        if frame["sample"]["sequence"] != sample.sequence {
            continue;
        }
        assert_eq!(frame["sample"]["value_bp"], bp);
        assert_eq!(frame["preview"]["meters"]["meter"]["value_bp"], bp);
        let lit = (usize::from(bp) * 12) / 10_000;
        assert_eq!(frame["preview"]["meters"]["meter"]["lit_count"], lit);
        let rgb = frame["preview"]["rgb"].as_array().unwrap();
        for (i, pixel) in rgb.chunks_exact(3).enumerate() {
            assert_eq!(pixel.iter().any(|c| c != 0), (1..1 + lit).contains(&i));
        }
        let cli = engine.call(&["studio-sample", "cpu.usage"], None, true);
        assert_eq!(cli["sample"]["health"], "ready");
        assert_eq!(cli["sample"]["generation"], sample.generation);
        assert!(cli["sample"]["age_ms"].as_u64().unwrap() < 3000);
        break;
    }
    assert_eq!(engine.disk(), before);
    engine.stop();
    engine.start();
    assert_eq!(engine.show()["document"], json!(document));
    assert!(!engine.dir.join("runtime/lighting.lock").exists());
    engine.stop();
}

#[test]
fn studio_guarded_cli_round_trip_checks_all_revisions_and_preserves_other_entries() {
    let mut h = Harness::new(include_str!("../examples/layers-profile.toml"));
    let info = h.call(&["studio-info"], None, true);
    let generation = info["studio"]["generation"].as_str().unwrap();
    let original = h.show()["document"].clone();
    let save = |id: &str, rev: &str, lib: &str, mode: &str, doc: &Value, ok| {
        h.call(
            &[
                "studio-save",
                "--generation",
                generation,
                "--id",
                id,
                "--revision",
                rev,
                "--library-revision",
                lib,
                "--mode",
                mode,
            ],
            Some(&doc.to_string()),
            ok,
        )
    };
    let mut meter: Value =
        serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
    let before = h.disk();
    for (id, rev, lib) in [
        ("other", "0", "0"),
        ("layer-demo", "1", "0"),
        ("layer-demo", "0", "1"),
    ] {
        assert_eq!(
            save(id, rev, lib, "create", &meter, false)["reason"],
            "conflict"
        );
    }
    meter["signals"][0]["max_bp"] = json!(0);
    assert_eq!(
        save("layer-demo", "0", "0", "create", &meter, false)["reason"],
        "invalid_document"
    );
    assert_eq!(h.disk(), before);
    meter["signals"][0]["max_bp"] = json!(6500);
    let created = save("layer-demo", "0", "0", "create", &meter, true);
    assert_eq!(created["setup"]["document"]["signals"], meter["signals"]);
    assert_eq!(
        h.call(&["library", "get", "layer-demo"], None, true)["library"]["document"],
        original
    );
    let resume = [
        "studio-resume",
        "--generation",
        generation,
        "--id",
        "cpu-meter",
        "--revision",
        "1",
        "--library-revision",
        "1",
    ];
    assert_eq!(h.call(&resume, None, false)["reason"], "hardware_disabled");
    assert_eq!(
        save("cpu-meter", "1", "1", "create", &original, false)["reason"],
        "conflict"
    );
    meter["name"] = json!("Updated");
    assert_eq!(
        save("cpu-meter", "1", "1", "active", &meter, true)["setup"]["revision"],
        2
    );
    assert_eq!(
        save("cpu-meter", "2", "2", "library", &original, true)["setup"]["revision"],
        3
    );
    let reopened =
        h.call(&["library", "get", "cpu-meter"], None, true)["library"]["document"].clone();
    assert_eq!(reopened["name"], "Updated");
    assert_eq!(
        save("layer-demo", "3", "3", "library", &reopened, true)["setup"]["revision"],
        4
    );
    assert_eq!(
        h.call(&["library", "list"], None, true)["library"]["setups"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    h.stop();
}

#[test]
fn studio_v3_inactive_upgrade_is_atomic_reopens_and_rolls_back_to_cpu() {
    use std::os::unix::fs::PermissionsExt;
    use underglow::setup::SetupDocument;
    let mut h = Harness::new(include_str!("../examples/layers-profile.toml"));
    let dir = h.dir.join("runtime");
    let state = dir.join("state.json");
    let backup = dir.join("state.before-system-metrics.json");
    let original = h.disk();
    let cpu = include_str!("../examples/cpu-meter.json");
    h.call(
        &["setup", "replace", "--expected-revision", "0"],
        Some(cpu),
        true,
    );
    let v2 = h.disk();
    let selected = h.show();
    assert_eq!(selected["document"]["schema_version"], 2);
    assert!(!backup.exists());
    let dashboard: SetupDocument =
        serde_json::from_str(include_str!("../examples/system-dashboard.json")).unwrap();
    let store = json!({"op":"store","document": dashboard}).to_string();
    let update = ["library", "update", "--expected-revision", "1"];
    fs::create_dir(&backup).unwrap();
    h.call(&update, Some(&store), false);
    assert_eq!(h.disk(), v2);
    assert_eq!(
        h.call(&["library", "list"], None, true)["library"]["revision"],
        1
    );
    fs::remove_dir(&backup).unwrap();
    h.call(&update, Some(&store), true);
    assert_eq!(fs::read(&backup).unwrap(), v2);
    assert_eq!(
        fs::metadata(&backup).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        fs::read(dir.join("state.before-signals.json")).unwrap(),
        original
    );
    let stored = h.disk();
    h.call(&update, Some(&store), false);
    assert_eq!(h.disk(), stored);
    h.stop();
    h.start();
    assert_eq!(h.show(), selected);
    assert_eq!(
        h.call(&["library", "get", "system-dashboard"], None, true)["library"]["document"],
        json!(dashboard)
    );
    h.call(
        &["library", "update", "--expected-revision", "2"],
        Some(r#"{"op":"switch","id":"system-dashboard","expected_setup_revision":1}"#),
        true,
    );
    let active = h.show();
    assert_eq!(active["document"]["schema_version"], 3);
    let preview = h.call(&["preview"], None, true);
    assert_eq!(preview["preview"]["meters"]["ram-row"]["health"], "warming");
    assert_eq!(
        preview["preview"]["meters"]["battery-arrows"]["health"],
        "warming"
    );
    assert!(preview["samples"]["battery.level"]["value_bp"].is_null());
    assert_eq!(fs::read(&backup).unwrap(), v2);
    h.stop();
    h.start();
    assert_eq!(h.show(), active);
    h.stop();
    fs::rename(&state, dir.join("preserved-v3.json")).unwrap();
    fs::copy(&backup, &state).unwrap();
    h.start();
    assert_eq!(h.show(), selected);
    assert_eq!(
        h.call(&["library", "list"], None, true)["library"]["revision"],
        1
    );
    assert_eq!(h.call(&["status"], None, true)["status"]["state"], "paused");
    h.stop();
}

#[test]
fn studio_batches_live_dashboard_in_the_same_frame_without_persisting_samples() {
    use underglow::control::{self, Action};
    use underglow::setup::Metric::{BatteryCharging, BatteryLevel, CpuUsage, MemoryUsage};
    let mut h = Harness::new(include_str!("../examples/layers-profile.toml"));
    let dir = h.dir.join("runtime");
    let info = control::discover(&dir).unwrap().studio.unwrap();
    assert!(info.features.iter().any(|f| f == "studio-samples-v1"));
    assert_eq!(
        info.live_metrics(),
        [CpuUsage, MemoryUsage, BatteryLevel, BatteryCharging]
    );
    let metrics = [MemoryUsage, CpuUsage];
    let before = h.disk();
    for bad in [
        vec![],
        vec![CpuUsage, CpuUsage],
        vec![MemoryUsage, BatteryLevel, BatteryLevel],
        vec![MemoryUsage; 5],
    ] {
        let response = control::request(&dir, Action::StudioSamples { metrics: bad }).unwrap();
        assert_eq!(response["ok"], false);
        assert!(response.get("samples").is_none());
    }
    assert_eq!(h.disk(), before);
    let active = info.active_setup.unwrap();
    let save = control::request(
        &dir,
        Action::StudioSave {
            expected: control::StudioBase {
                generation: info.generation.clone(),
                id: active.id,
                revision: active.revision,
                library_revision: info.library_revision,
                command_revision: None,
                source_revision: None,
            },
            mode: control::SaveMode::Create,
            document: serde_json::from_str(include_str!("../examples/system-dashboard.json"))
                .unwrap(),
        },
    )
    .unwrap();
    assert_eq!(save["ok"], true, "{save}");
    let saved = h.disk();
    let first = h.call(&["studio-samples", "memory.usage", "cpu.usage"], None, true);
    assert_eq!(first["generation"], info.generation);
    assert_eq!(first["samples"].as_object().unwrap().len(), 2);
    assert_eq!(first["samples"]["cpu.usage"]["health"], "warming");
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        assert!(
            Instant::now() < deadline,
            "no matching live CPU and memory readings"
        );
        std::thread::sleep(Duration::from_millis(100));
        let batch = control::studio_samples(&dir, control::LIVE_METRICS).unwrap();
        assert_eq!(batch.generation, info.generation);
        let level = &batch.samples[&BatteryLevel];
        let charging = &batch.samples[&BatteryCharging];
        assert_eq!(level.sequence, charging.sequence);
        assert_eq!(level.age_ms, charging.age_ms);
        if level.health == underglow::meter::Health::Warming {
            continue;
        }
        for reading in [level, charging] {
            if reading.health == underglow::meter::Health::Unavailable {
                assert!(reading.reason.is_some());
                assert!(reading.value_bp.is_none());
            } else {
                assert!(matches!(reading.value_bp, Some(0..=10000)));
            }
        }
        assert!(matches!(charging.value_bp, None | Some(0 | 10000)));
        if metrics.iter().any(|m| batch.samples[m].value_bp.is_none()) {
            continue;
        }
        let reply = control::request(&dir, Action::Preview).unwrap();
        assert_eq!(reply["generation"], info.generation);
        if [CpuUsage, MemoryUsage, BatteryLevel].iter().any(|m| {
            reply["samples"][json!(m).as_str().unwrap()]["sequence"] != batch.samples[m].sequence
        }) {
            continue;
        }
        let arrows = &reply["preview"]["meters"]["battery-arrows"];
        assert_eq!(arrows["health"], json!(level.health));
        assert_eq!(arrows["value_bp"], json!(level.value_bp));
        let filled = usize::from(level.value_bp.unwrap_or(0)) / 2500;
        assert_eq!(arrows["lit_count"], filled);
        let pixels = reply["preview"]["rgb"].as_array().unwrap();
        for (index, cell) in [4 * 21 + 15, 5 * 21 + 14, 5 * 21 + 15, 5 * 21 + 16]
            .into_iter()
            .enumerate()
        {
            assert_eq!(
                pixels[cell * 3..cell * 3 + 3].iter().any(|c| c != 0),
                index < filled
            );
        }
        for (metric, id, start, count) in [
            (CpuUsage, "cpu-row", 1, 12),
            (MemoryUsage, "ram-row", 22, 10),
        ] {
            let reading = &batch.samples[&metric];
            let value = reading.value_bp.unwrap();
            let key = json!(metric);
            let observed = &reply["samples"][key.as_str().unwrap()];
            assert_eq!(observed["value_bp"], value);
            assert_eq!(observed["health"], "ready");
            if metric == CpuUsage {
                assert_eq!(reply["sample"]["value_bp"], value);
            }
            let meter = &reply["preview"]["meters"][id];
            assert_eq!(meter["value_bp"], value);
            let lit = usize::from(value) * count / 10000;
            assert_eq!(meter["lit_count"], lit);
            let rgb = reply["preview"]["rgb"].as_array().unwrap();
            for i in 0..count {
                let offset = (start + i) * 3;
                assert_eq!(
                    rgb[offset..offset + 3].iter().any(|c| c != 0),
                    i < lit,
                    "{metric:?} key {i}"
                );
            }
        }
        break;
    }
    let single = control::studio_samples(&dir, &[MemoryUsage]).unwrap();
    assert_eq!(single.samples.len(), 1);
    assert!(single.samples[&MemoryUsage].value_bp.is_some());
    assert_eq!(h.disk(), saved);
    h.stop();
    h.start();
    assert_ne!(
        control::studio_samples(&dir, &metrics).unwrap().generation,
        info.generation
    );
    assert_eq!(h.show()["document"], save["setup"]["document"]);
    h.stop();
}

#[test]
fn studio_api_sessions_bind_the_reviewed_form_and_never_modify_lighting() {
    use underglow::control::{self, Action, api::*};
    let mut h = Harness::new(include_str!("../examples/layers-profile.toml"));
    let dir = h.dir.join("runtime");
    let info = control::discover(&dir).unwrap().studio.unwrap();
    assert!(info.features.iter().any(|s| s == FEATURE));
    assert!(info.features.iter().any(|s| s == FIXTURES));
    assert!(info.features.iter().any(|s| s == READINGS));
    let before = h.disk();
    let file = dir.join("api-sources.json");
    let call = |command| {
        control::request(
            &dir,
            Action::Api {
                generation: info.generation.clone(),
                command: Box::new(command),
            },
        )
        .unwrap()
    };
    let initial = call(Command::List);
    assert_eq!(initial["api"]["sources"], json!([]));
    let start = |revision, host: &str| Command::TestStart {
        session: Session {
            editor: "editor-a".into(),
            revision,
        },
        form: Form {
            name: "Wind sensor".into(),
            endpoint: "https://example.org/readings".into(),
            query: vec![("region".into(), "private-location".into())],
            interval_seconds: 60,
            weather: false,
        },
        host: host.into(),
    };
    assert_eq!(call(start(1, "wrong.org"))["ok"], false);
    let started = call(start(2, "example.org"));
    let ticket: Ticket = serde_json::from_value(started["api"]["ticket"].clone()).unwrap();
    let result = |ticket| call(Command::TestResult { ticket, page: 0 });
    let mut foreign = ticket.clone();
    foreign.session.revision += 1;
    assert_eq!(result(foreign)["ok"], false);
    let mut foreign = ticket.clone();
    foreign.session.editor = "other".into();
    assert_eq!(result(foreign)["ok"], false);
    let deadline = Instant::now() + Duration::from_secs(3);
    let page = loop {
        let reply = result(ticket.clone());
        assert_eq!(reply["ok"], true, "{reply}");
        if reply["api"]["kind"] == "page" {
            break reply;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(!file.exists());
    let i = page["api"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|n| n["milli"] == -3501)
        .unwrap();
    let save = |selected| {
        call(Command::Save {
            ticket: ticket.clone(),
            selected,
            store_revision: "0".into(),
        })
    };
    for bad in [vec![], vec![0], vec![i, i], vec![10000]] {
        assert_eq!(save(bad)["ok"], false);
    }
    let saved = save(vec![i]);
    assert_eq!(saved["ok"], true, "{saved}");
    assert_eq!(save(vec![i])["api"]["saved"], saved["api"]["saved"]);
    assert!(!saved.to_string().contains("private-location"));
    let id = saved["api"]["saved"].as_str().unwrap().to_owned();
    assert_eq!(saved["api"]["sources"][0]["enabled"], false);
    assert!(!fs::read_to_string(&file).unwrap().contains("-3501"));
    let details = call(Command::Details { id: id.clone() });
    assert_eq!(details["api"]["fields"][0]["path"][1]["index"], 1);
    let key = FieldKey {
        connection_id: id.clone(),
        field_id: details["api"]["fields"][0]["id"].as_str().unwrap().into(),
    };
    let read = || {
        readings(
            &dir,
            &info.generation,
            &[underglow::setup::Metric::CpuUsage],
            std::slice::from_ref(&key),
        )
        .unwrap()
    };
    assert_eq!(read().fields[0].reason.as_deref(), Some("disabled"));
    assert!(readings(&dir, "old", &[], std::slice::from_ref(&key)).is_err());
    assert!(validate_keys(&[], &[key.clone(), key.clone()]).is_err());
    let keys = (0..16)
        .map(|i| FieldKey {
            connection_id: id.clone(),
            field_id: format!("field-{i}"),
        })
        .collect::<Vec<_>>();
    assert!(validate_keys(&[], &keys).is_ok());
    assert!(validate_keys(&[underglow::setup::Metric::CpuUsage], &keys).is_err());
    assert!(
        serde_json::from_value::<control::Request>(
            json!({"action":"studio-readings","schema_version":1,"generation":info.generation,
        "metrics":[],"fields":[{"connection_id":id,"field_id":"field-1","value_milli":0}]})
        )
        .is_err()
    );
    let guard = |r: u64| Guard {
        id: id.clone(),
        revision: r.to_string(),
        library_revision: info.library_revision.to_string(),
    };
    let enable = |host: &str| {
        call(Command::Enable {
            guard: guard(1),
            host: host.into(),
        })
    };
    assert_eq!(enable("other.org")["ok"], false);
    assert_eq!(enable("example.org")["api"]["sources"][0]["enabled"], true);
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let batch = read();
        assert_eq!(batch.samples.len(), 1);
        if let Some(value) = batch.fields[0].value_milli {
            assert_eq!(value, -3501);
            assert_eq!(batch.fields[0].revision, "2");
            assert_eq!(batch.fields[0].sequence, "1");
            assert_eq!(batch.fields[0].max_age_ms, 120000);
            break;
        }
        assert!(Instant::now() < deadline, "{batch:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(call(Command::Disable { guard: guard(1) })["ok"], false);
    let delete = |r| {
        call(Command::Delete {
            guard: guard(r),
            store_revision: r.to_string(),
        })
    };
    assert_eq!(delete(2)["ok"], false);
    assert_eq!(call(Command::Disable { guard: guard(2) })["ok"], true);
    let revoked = read();
    assert_eq!(revoked.fields[0].reason.as_deref(), Some("disabled"));
    assert_eq!(revoked.fields[0].value_milli, None);
    assert_eq!(delete(3)["ok"], true);
    assert_eq!(read().fields[0].reason.as_deref(), Some("missing"));
    assert_eq!(
        call(Command::TestCancel {
            ticket: ticket.clone()
        })["ok"],
        true
    );
    assert_eq!(result(ticket)["ok"], false);
    assert_eq!(h.disk(), before);
    assert!(!dir.join("api-cooldowns.json").exists());
    h.stop();
    h.start();
    assert_eq!(call(Command::List)["ok"], false);
    h.stop();
}

#[test]
fn legacy_stdio_mcp_previews_and_stores_a_copy_without_studio_or_hardware() {
    mcp_round_trip(false);
}

#[test]
fn current_stdio_mcp_previews_and_stores_a_copy_without_studio_or_hardware() {
    mcp_round_trip(true);
}

#[test]
fn terminal_tool_session_preserves_proposals() {
    use std::io::{BufRead, BufReader};

    let mut engine = Harness::new(include_str!("../examples/layers-profile.toml"));
    engine.call(
        &["setup", "replace", "--expected-revision", "0"],
        Some(include_str!("../examples/cpu-meter.json")),
        true,
    );
    let initial = engine.disk();
    let mut client = engine
        .command()
        .args(["tools", "session"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = client.stdin.take().unwrap();
    let mut output = BufReader::new(client.stdout.take().unwrap());
    let mut call = |name: &str, arguments: Value| {
        writeln!(input, "{}", json!({"name": name, "arguments": arguments})).unwrap();
        let mut line = String::new();
        assert!(output.read_line(&mut line).unwrap() > 0);
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_ne!(reply["isError"], true, "{reply}");
        reply
    };
    let inspected = call("get_setup", json!({"setup_id": "cpu-meter"}));
    let proposal = call(
        "propose_edit",
        json!({
            "setup_id": "cpu-meter",
            "revision_token": inspected["structuredContent"]["revision_token"],
            "edits": [{"layer_id": "meter", "keys": ["W"]}]
        }),
    );
    let preview = call(
        "preview_setup",
        json!({
            "proposal_id": proposal["structuredContent"]["proposal_id"],
            "signal_id": "load",
            "value_bp": 10000
        }),
    );
    assert_eq!(preview["structuredContent"]["lit_keys"], json!(["W"]));
    assert_eq!(engine.disk(), initial);
    let saved = call(
        "save_setup_copy",
        json!({
            "proposal_id": proposal["structuredContent"]["proposal_id"],
            "name": "Terminal copy"
        }),
    );
    assert_eq!(saved["structuredContent"]["name"], "Terminal copy");
    drop(input);
    assert!(client.wait().unwrap().success());
    engine.stop();
}

fn mcp_round_trip(current: bool) {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::io::{BufRead, BufReader};

    let mut engine = Harness::new(include_str!("../examples/layers-profile.toml"));
    let mut setup: Value =
        serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
    if current {
        // Read-only visualizations must survive edits to the system meter.
        let wash: Value =
            serde_json::from_str(include_str!("../examples/temperature-wash.json")).unwrap();
        setup["schema_version"] = json!(10);
        setup["layer_groups"] = json!([{"kind":"custom","id":"grouped","name":"Custom",
            "members":["battery-arrows","linked-meter"]}]);
        setup["signals"]
            .as_array_mut()
            .unwrap()
            .push(wash["signals"][0].clone());
        setup["layers"]
            .as_array_mut()
            .unwrap()
            .push(wash["layers"][0].clone());
        let mut alert = wash["layers"][0].clone();
        alert["id"] = json!("alert");
        alert["renderer"] = json!({"kind":"threshold-indicator","signal_id":"temperature",
            "threshold":{"bands":[{"value_milli":35000,"color":[255,35,35]}]}});
        alert["show_when"] = json!({"match":"all","conditions":[
            {"signal_id":"load","op":"gt","value_milli":25000}
        ]});
        setup["layers"].as_array_mut().unwrap().push(alert);
        let battery: Value =
            serde_json::from_str(include_str!("../examples/battery-pulse.json")).unwrap();
        setup["signals"]
            .as_array_mut()
            .unwrap()
            .push(battery["signals"][0].clone());
        setup["layers"]
            .as_array_mut()
            .unwrap()
            .push(battery["layers"][0].clone());
        let mut linked = setup["layers"][0].clone();
        linked["id"] = json!("linked-meter");
        setup["layers"].as_array_mut().unwrap().push(linked);
    }
    engine.call(
        &["setup", "replace", "--expected-revision", "0"],
        Some(&setup.to_string()),
        true,
    );
    if current {
        let mut disk: Value =
            serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
        disk["schema_version"] = json!(5);
        disk["id"] = json!("disk-fkeys");
        disk["name"] = json!("Disk usage");
        disk["signals"][0] = json!({"id":"load", "name":"Disk used", "source":"command",
            "connection_id":"test-disk", "field_id":"used", "unit":"%",
            "min_milli":0, "max_milli":100000});
        disk["layers"][0]["name"] = json!("Disk on F1–F12");
        disk["layers"][0]["enabled"] = json!(false);
        engine.call(
            &["library", "update", "--expected-revision", "1"],
            Some(&json!({"op": "store", "document": disk}).to_string()),
            true,
        );
    }
    let original = engine.show();
    let initial = engine.disk();
    let mut server = engine
        .command()
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = server.stdin.take().unwrap();
    let mut output = BufReader::new(server.stdout.take().unwrap());
    let mut id = 0;
    let mut rpc = |method: &str, mut params: Value| -> Value {
        if current {
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientCapabilities": {},
                "io.modelcontextprotocol/clientInfo": {"name": "underglow-test", "version": "1"}
            });
        }
        id += 1;
        writeln!(
            input,
            "{}",
            json!({
                "jsonrpc": "2.0", "id": id, "method": method, "params": params
            })
        )
        .unwrap();
        input.flush().unwrap();
        let mut line = String::new();
        assert!(output.read_line(&mut line).unwrap() > 0);
        let response: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(response["id"], id);
        assert!(response.get("error").is_none(), "{response}");
        if current {
            assert_eq!(response["result"]["resultType"], "complete");
        } else {
            assert!(response["result"].get("resultType").is_none());
        }
        response["result"].clone()
    };
    if !current {
        assert_eq!(
            rpc("initialize", json!({"protocolVersion": "2025-11-25"}))["protocolVersion"],
            "2025-11-25"
        );
    }
    let tools = rpc("tools/list", json!({}));
    let terminal_catalog = engine.command().args(["tools", "list"]).output().unwrap();
    assert!(terminal_catalog.status.success());
    let terminal_catalog: Value = serde_json::from_slice(&terminal_catalog.stdout).unwrap();
    assert_eq!(terminal_catalog["tools"], tools["tools"]);
    let tools = tools["tools"].as_array().unwrap();
    let delete = tools
        .iter()
        .find(|tool| tool["name"] == "delete_setup")
        .unwrap();
    assert_eq!(delete["annotations"]["readOnlyHint"], false);
    assert_eq!(delete["annotations"]["destructiveHint"], true);
    assert_eq!(delete["inputSchema"]["required"], json!(["setup_id"]));
    if current {
        let discovery = rpc("server/discover", json!({}));
        assert_eq!(discovery["supportedVersions"][0], "2026-07-28");
        assert_eq!(discovery["supportedVersions"][1], "2025-11-25");
    }
    let mut call =
        |name: &str, args: Value| rpc("tools/call", json!({"name": name, "arguments": args}));
    if current {
        let help = call(
            "inspect_engine",
            json!({"arguments": ["library", "--help"]}),
        );
        assert!(
            help["structuredContent"]["help"]
                .as_str()
                .unwrap()
                .contains("update")
        );
        let shown = call("inspect_engine", json!({"arguments": ["setup", "show"]}));
        assert_eq!(shown["structuredContent"]["setup"], original);
        let forbidden = call("inspect_engine", json!({"arguments": ["stop"]}));
        assert_eq!(forbidden["isError"], true);
        let bad_state_dir = call(
            "inspect_engine",
            json!({"arguments": ["--state-dir", "/unused", "status"]}),
        );
        assert_eq!(bad_state_dir["isError"], true);
    }
    let listed = call("list_setups", json!({}));
    let library = &listed["structuredContent"];
    let active_id = &library["current_setup_id"];
    assert_eq!(active_id, "cpu-meter");
    let entries = library["setups"].as_array().unwrap();
    assert_eq!(entries.len(), if current { 3 } else { 2 });
    let mut active = None;
    for summary in entries {
        let id = &summary["id"];
        let reply = call("get_setup", json!({"setup_id": id}));
        let inspected = &reply["structuredContent"];
        assert_eq!(&inspected["setup_id"], id, "{reply}");
        let layers = inspected["layers"].as_array().unwrap();
        assert_eq!(json!(layers.len()), summary["layers"]);
        match id.as_str().unwrap() {
            "cpu-meter" => {
                for (layer, saved) in layers.iter().zip(setup["layers"].as_array().unwrap()) {
                    assert_eq!(layer["layer_id"], saved["id"]);
                    assert_eq!(layer["name"], saved["name"]);
                    assert_eq!(layer["kind"], saved["renderer"]["kind"]);
                    assert_eq!(layer["enabled"], saved["enabled"]);
                    assert_eq!(layer["target"]["kind"], saved["target"]["kind"]);
                }
                assert_eq!(inspected["meters"].as_array().unwrap().len(), 1);
                active = Some(inspected.clone());
            }
            "layer-demo" => {
                assert_eq!(layers[0]["layer_id"], "matrix");
                assert_eq!(layers[0]["name"], "Matrix background");
                assert_eq!(layers[0]["kind"], "effect");
                assert_eq!(layers[0]["enabled"], true);
                assert_eq!(inspected["meters"], json!([]));
            }
            "disk-fkeys" => {
                assert_eq!(layers[0]["layer_id"], "meter");
                assert_eq!(layers[0]["name"], "Disk on F1–F12");
                assert_eq!(layers[0]["kind"], "gradient-meter");
                assert_eq!(layers[0]["enabled"], false);
                assert_eq!(
                    layers[0]["target"]["keys"],
                    setup["layers"][0]["target"]["keys"]
                );
                assert_eq!(inspected["meters"], json!([]));
                assert!(inspected["revision_token"].is_string(), "{reply}");
            }
            id => panic!("unexpected fixture setup {id}"),
        }
    }
    let inspected = active.expect("active setup is in the library");
    let revision = inspected["revision_token"].clone();
    assert!(revision.is_string(), "{inspected}");
    if current {
        assert_eq!(inspected["read_only_layer_groups"], setup["layer_groups"]);
        let blocked = call(
            "propose_edit",
            json!({"setup_id":"cpu-meter","revision_token":revision,
            "edits":[{"layer_id":"linked-meter","brightness":50}]}),
        );
        assert_eq!(blocked["isError"], true);
        let rule = &inspected["read_only_signal_conditions"][0];
        assert_eq!(rule["layer_id"], "alert");
        assert_eq!(rule["show_when"], setup["layers"][2]["show_when"]);
        let scale = &inspected["read_only_color_scales"][0];
        assert_eq!(scale["layer_id"], "weather-base");
        let pulse = &inspected["read_only_signal_pulses"][0];
        assert_eq!(pulse["layer_id"], "battery-arrows");
        let alert = &inspected["read_only_threshold_indicators"][0];
        assert_eq!(alert["layer_id"], "alert");
        assert_eq!(
            alert["threshold"]["bands"],
            setup["layers"][2]["renderer"]["threshold"]["bands"]
        );
        assert_eq!(scale["stops"], setup["layers"][1]["renderer"]["stops"]);
        let rejected = call(
            "propose_edit",
            json!({"setup_id":"cpu-meter","revision_token":revision,
            "edits":[{"layer_id":"weather-base","brightness":50}]}),
        );
        assert_eq!(rejected["isError"], true);
    }
    let plans = |keys: Value| {
        json!({"setup_id": "cpu-meter", "revision_token": revision, "edits": [{
            "layer_id": "meter", "keys": keys, "colors": [[120,53,15],[245,158,11],[253,230,138]],
            "brightness": 190
        }]})
    };
    let keys = json!(["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"]);
    let proposal =
        call("propose_edit", plans(keys.clone()))["structuredContent"]["proposal_id"].clone();
    assert!(proposal.is_string());
    assert_eq!(
        call("propose_edit", plans(json!(["NO_SUCH_KEY"])))["isError"],
        true
    );

    for (value, lit) in [(7500, 7), (5000, 5)] {
        let preview = call(
            "preview_setup",
            json!({
                "proposal_id": proposal, "signal_id": "load", "value_bp": value
            }),
        );
        // The read-only grouped meter still renders on F1–F12 while the
        // independently editable meter moves to the number row.
        let grouped_keys = if current { value * 12 / 10_000 } else { 0 };
        let expected = (1..=grouped_keys)
            .map(|key| format!("F{key}"))
            .chain((1..=lit).map(|key| key.to_string()))
            .collect::<Vec<_>>();
        assert_eq!(preview["structuredContent"]["lit_keys"], json!(expected));
        assert_eq!(preview["content"][1]["mimeType"], "image/png");
        let png = STANDARD
            .decode(preview["content"][1]["data"].as_str().unwrap())
            .unwrap();
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
        let mut reader = decoder.read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
    }
    assert_eq!(
        engine.disk(),
        initial,
        "inspection and preview must not write state"
    );

    let save = json!({"proposal_id": proposal, "name": "CPU Amber"});
    let saved = call("save_setup_copy", save.clone());
    assert_eq!(
        saved["structuredContent"]["already_saved"], false,
        "{saved}"
    );
    let id = saved["structuredContent"]["setup_id"].as_str().unwrap();
    let after_save = engine.disk();
    assert_eq!(
        call("save_setup_copy", save)["structuredContent"]["already_saved"],
        true
    );
    assert_eq!(
        engine.disk(),
        after_save,
        "repeating a save must not write another copy"
    );
    assert_eq!(engine.show(), original);
    let saved_doc = engine.call(&["library", "get", id], None, true)["library"]["document"].clone();
    let mut expected = original["document"].clone();
    expected["id"] = json!(id);
    expected["name"] = json!("CPU Amber");
    expected["revision"] = json!(0);
    expected["layers"][0]["target"]["keys"] = keys;
    expected["layers"][0]["brightness"] = json!(190);
    expected["layers"][0]["renderer"]["colors"] =
        json!([[120, 53, 15], [245, 158, 11], [253, 230, 138]]);
    assert_eq!(saved_doc, expected);
    assert_eq!(call("propose_edit", plans(json!(["W"])))["isError"], true);

    let current_setup = call("get_setup", json!({"setup_id": "cpu-meter"}));
    let stale = call(
        "propose_edit",
        json!({
            "setup_id": "cpu-meter", "revision_token": current_setup["structuredContent"]["revision_token"],
            "edits": [{"layer_id": "meter", "keys": ["W"]}]
        }),
    );
    let stale_id = stale["structuredContent"]["proposal_id"].as_str().unwrap();
    let fresh = call(
        "propose_edit",
        json!({
            "setup_id": "cpu-meter", "revision_token": current_setup["structuredContent"]["revision_token"],
            "edits": [{"layer_id": "meter", "keys": ["A"]}]
        }),
    );
    let saved_again = call(
        "save_setup_copy",
        json!({
            "proposal_id": fresh["structuredContent"]["proposal_id"], "name": "CPU A"
        }),
    );
    assert_eq!(saved_again["structuredContent"]["name"], "CPU A");
    let delete_id = saved_again["structuredContent"]["setup_id"]
        .as_str()
        .unwrap();
    let before_conflict = engine.disk();
    let rejected = call(
        "save_setup_copy",
        json!({"proposal_id": stale_id, "name": "CPU W"}),
    );
    assert_eq!(rejected["isError"], true, "{rejected}");
    assert!(
        rejected["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("library changed")
    );
    assert_eq!(engine.disk(), before_conflict);

    let before_delete = call("list_setups", json!({}))["structuredContent"].clone();
    let active_id = &before_delete["current_setup_id"];
    let rejected = call("delete_setup", json!({"setup_id": active_id}));
    assert_eq!(rejected["isError"], true, "{rejected}");
    assert!(
        rejected["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("active setup")
    );
    assert_eq!(engine.disk(), before_conflict);

    let deleted = call("delete_setup", json!({"setup_id": delete_id}));
    assert_eq!(
        deleted["structuredContent"],
        json!({"setup_id": delete_id, "deleted": true})
    );
    let after_delete = call("list_setups", json!({}))["structuredContent"].clone();
    assert_eq!(&after_delete["current_setup_id"], active_id);
    let remaining = before_delete["setups"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["id"] != delete_id)
        .collect::<Vec<_>>();
    assert_eq!(after_delete["setups"], json!(remaining));
    assert_eq!(engine.show(), original);

    let after_delete_bytes = engine.disk();
    let missing = call("delete_setup", json!({"setup_id": delete_id}));
    assert_eq!(missing["isError"], true, "{missing}");
    assert!(
        missing["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Unknown saved setup")
    );
    assert_eq!(engine.disk(), after_delete_bytes);

    if current {
        let library = engine.call(&["library", "list"], None, true);
        let revision = library["library"]["revision"].as_u64().unwrap();
        let rename = |revision: u64| {
            json!({
                "arguments": ["library", "update", "--expected-revision", revision.to_string()],
                "payload": {"op": "rename", "id": id, "name": "CPU Amber renamed"}
            })
        };
        let stale = call("change_engine", rename(revision - 1));
        assert_eq!(stale["isError"], true);
        assert_eq!(engine.disk(), after_delete_bytes);
        let changed = call("change_engine", rename(revision));
        assert_eq!(changed["structuredContent"]["ok"], true, "{changed}");
        expected["name"] = json!("CPU Amber renamed");
    }

    engine.stop();
    let offline = call("list_setups", json!({}));
    assert_eq!(offline["isError"], true);
    assert!(
        offline["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("engine is unavailable")
    );
    drop(input);
    assert!(server.wait().unwrap().success());
    engine.start();
    engine.call(&["library", "get", delete_id], None, false);
    assert_eq!(
        engine.call(&["library", "get", id], None, true)["library"]["document"],
        expected
    );
    assert_eq!(engine.show(), original);
    engine.stop();
}

fn write_command_fixture(file: &std::path::Path) -> Vec<u8> {
    use std::os::unix::fs::OpenOptionsExt;
    let metadata = serde_json::to_vec(&command_sources::command_store()).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(file)
        .unwrap()
        .write_all(&metadata)
        .unwrap();
    metadata
}

#[test]
fn studio_command_storage_and_mixed_v5_reopen_without_execution() {
    use std::os::unix::fs::PermissionsExt;
    use underglow::control::{self, Action, SaveMode, StudioBase};
    let mut h = Harness::new(include_str!("../examples/layers-profile.toml"));
    let dir = h.dir.join("runtime");
    let dev = |h: &Harness, args: &[&str]| {
        let out = h
            .command()
            .args(["command-dev", "--state-dir"])
            .arg(&dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{:?}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let prior = h.disk();
    let registry = fs::read(dir.join("connections.json")).unwrap();
    let file = dir.join("command-sources.json");
    let metadata = write_command_fixture(&file);
    let saved = dev(&h, &["list"]);
    assert_eq!(saved["sources"][0]["enabled"], false);
    assert_eq!(h.disk(), prior);
    let id = saved["sources"][0]["connection_id"].as_str().unwrap();
    let mut wire = dev(&h, &["setup", id]);
    assert_eq!(wire["schema_version"], 5);
    assert_eq!(
        wire["signals"][0]["field_id"],
        saved["sources"][0]["fields"][0]["field_id"]
    );
    let mut api = wire["signals"][0].clone();
    api["source"] = json!("api");
    api["id"] = json!("weather");
    let cpu: Value = serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
    wire["signals"]
        .as_array_mut()
        .unwrap()
        .extend([api, cpu["signals"][0].clone()]);
    let doc: underglow::setup::SetupDocument = serde_json::from_value(wire).unwrap();
    let guard = || {
        let info = control::discover(&dir).unwrap().studio.unwrap();
        let active = info.active_setup.unwrap();
        StudioBase {
            generation: info.generation,
            id: active.id,
            revision: active.revision,
            library_revision: info.library_revision,
            source_revision: Some(0),
            command_revision: info.command_revision,
        }
    };
    let save = |expected| {
        control::request(
            &dir,
            Action::StudioSave {
                expected,
                mode: SaveMode::Create,
                document: doc.clone(),
            },
        )
        .unwrap()
    };
    let base = guard();
    assert_eq!(base.command_revision, Some(1));
    for (api, command) in [
        (Some(0), None),
        (None, Some(1)),
        (Some(1), Some(1)),
        (Some(0), Some(0)),
    ] {
        let stale = StudioBase {
            source_revision: api,
            command_revision: command,
            ..base.clone()
        };
        assert_eq!(save(stale)["reason"], "source_changed");
        assert_eq!(h.disk(), prior);
    }
    let lock = fs::File::open(&dir).unwrap();
    lock.try_lock().unwrap();
    assert_eq!(save(base.clone())["reason"], "source_changed");
    drop(lock);
    let backup = dir.join("state.before-command-signals.json");
    fs::create_dir(&backup).unwrap();
    assert_eq!(save(base.clone())["reason"], "persistence_failed");
    assert_eq!(h.disk(), prior);
    assert_eq!(guard(), base);
    fs::remove_dir(&backup).unwrap();
    let response = save(base);
    assert_eq!(response["ok"], true, "{response}");
    let active = h.show();
    assert_eq!(
        active["document"]["signals"],
        serde_json::to_value(&doc).unwrap()["signals"]
    );
    for boundary in [
        "signals",
        "system-metrics",
        "api-signals",
        "command-signals",
    ] {
        let path = dir.join(format!("state.before-{boundary}.json"));
        assert_eq!(fs::read(&path).unwrap(), prior);
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    h.stop();
    h.start();
    assert_eq!(h.show(), active);
    assert_eq!(
        control::request(&dir, Action::StudioResume { expected: guard() }).unwrap()["reason"],
        "source_unavailable"
    );
    assert_eq!(
        h.call(&["resume"], None, false)["status"]["state"],
        "paused"
    );
    let shown = h.call(&["preview"], None, true);
    assert_eq!(shown["preview"]["meters"]["meter"]["health"], "unavailable");
    assert_eq!(fs::read(&file).unwrap(), metadata);
    assert_eq!(fs::read(dir.join("connections.json")).unwrap(), registry);
    let state = String::from_utf8(h.disk()).unwrap();
    for private in [
        "/bin/df",
        "-Pk",
        "minimal-c-v1",
        "sha256",
        "execution_revision",
    ] {
        assert!(!state.contains(private), "{private}");
    }
    assert!(!dir.join("api-sources.json").exists());
}

#[test]
fn studio_command_reviews_live_demand_and_emergency_stop_are_session_scoped() {
    use underglow::{
        control::{
            self,
            command::{self, Key, Operation},
        },
        meter::{FieldProvider, Health},
        setup::Metric,
    };
    let mut h = Harness::new(include_str!("../examples/layers-profile.toml"));
    let dir = h.dir.join("runtime");
    let dev = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_underglow"))
            .args(["command-dev", "--state-dir"])
            .arg(&dir)
            .args(args)
            .env("WOOTING_DEV_SIMULATION", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out.stderr);
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    write_command_fixture(&dir.join("command-sources.json"));
    let saved = dev(&["list"]);
    let id = saved["sources"][0]["connection_id"].as_str().unwrap();
    let info = control::discover(&dir).unwrap().studio.unwrap();
    for feature in [command::FEATURE, command::READINGS, command::FIXTURES] {
        assert!(info.features.iter().any(|v| v == feature));
    }
    assert!(info.features.iter().any(|f| f == command::ACTIVATION));
    let generation = &info.generation;
    let call = |h: &Harness, args: &[&str], ok| {
        h.call(&[&["command"][..], args].concat(), None, ok)["command"].clone()
    };
    let review = |h: &Harness, purpose| {
        call(h, &["review", id, purpose], true)["ticket"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let first = review(&h, "test");
    let doc = dev(&["setup", id]);
    let rev = h.show()["revision"].to_string();
    h.call(
        &["setup", "replace", "--expected-revision", &rev],
        Some(&doc.to_string()),
        true,
    );
    call(&h, &["confirm", &first], false);
    let initial = h.disk();
    let list = call(&h, &["list"], true);
    assert!(!list.to_string().contains("/bin/df"));
    assert_eq!(list["sources"][0]["approved"], false);
    let key = |n: usize| Key {
        provider: FieldProvider::Command,
        connection_id: id.into(),
        field_id: saved["sources"][0]["fields"][n]["field_id"]
            .as_str()
            .unwrap()
            .to_string(),
    };
    let mut collision = key(0);
    collision.provider = FieldProvider::Api;
    let keys = [key(1), collision, key(0)];
    let read = || command::readings(&dir, generation, &[Metric::CpuUsage], &keys).unwrap();
    assert_eq!(read().fields[0].reason.as_deref(), Some("review_required"));
    assert!(command::readings(&dir, generation, &[], &[key(0), key(0)]).is_err());
    call(&h, &["review", id, "live"], false);
    let stale = review(&h, "test");
    let ticket = review(&h, "test");
    call(&h, &["confirm", &stale], false);
    let result = call(&h, &["confirm", &ticket], true);
    call(&h, &["confirm", &ticket], false);
    let job = result["job"].as_str().unwrap();
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        let r = call(&h, &["result", job], true);
        if r["state"] == "ready" {
            assert_eq!(r["used_percent_milli"], 44000);
            assert_eq!(r["fixture"], true);
            break;
        }
        assert!(Instant::now() < until, "{r}");
    }
    assert_eq!(read().fields[0].value_milli, None);
    let ticket = review(&h, "live");
    assert_eq!(call(&h, &["confirm", &ticket], true)["state"], "approved");
    call(&h, &["confirm", &ticket], false);
    let preview =
        |h: &Harness| h.call(&["preview"], None, true)["preview"]["meters"]["meter"].clone();
    assert_eq!(preview(&h)["health"], "unavailable");
    let observed = command::studio_readings(&dir, generation, &[], &keys, true).unwrap();
    assert_eq!(observed.fields[2].reason.as_deref(), Some("waiting"));
    assert_eq!(observed.fields[2].sequence, "0");
    assert!(command::readings(&dir, "old", &[], &keys).is_err());
    let mut unknown = key(0);
    unknown.field_id = "missing".into();
    assert_eq!(
        command::readings(&dir, generation, &[], &[unknown])
            .unwrap()
            .fields[0]
            .reason
            .as_deref(),
        Some("missing")
    );
    assert_eq!(read().fields[0].sequence, "0");
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        std::thread::sleep(Duration::from_millis(15));
        let batch = read();
        assert!(batch.samples.contains_key(&Metric::CpuUsage));
        if batch.fields[0].health == Health::Ready {
            assert_eq!(batch.fields[0].value_milli, Some(507355));
            assert_eq!(batch.fields[1].value_milli, None);
            assert_eq!(batch.fields[2].value_milli, Some(44000));
            for index in [0, 2] {
                let f = &batch.fields[index];
                assert_eq!(f.sequence, "1");
                assert_eq!(f.age_ms, batch.fields[0].age_ms);
                assert_eq!(f.max_age_ms, 120000);
            }
            break;
        }
        assert!(Instant::now() < until);
    }
    assert_eq!(preview(&h)["lit_count"], 5);
    assert_eq!(
        h.call(&["resume"], None, false)["status"]["state"],
        "paused"
    );
    assert_eq!(initial, h.disk());
    let edit = |rev, seconds| {
        dev(&[
            "configure",
            "--connection-id",
            id,
            "--name",
            "Renamed",
            "--expected-revision",
            rev,
            "--source-revision",
            rev,
            "--interval-seconds",
            seconds,
            "--timeout-seconds",
            "3",
        ])
    };
    edit("1", "60");
    assert_eq!(read().fields[2].value_milli, Some(44000));
    edit("2", "30");
    assert_eq!(read().fields[2].reason.as_deref(), Some("changed"));
    assert_eq!(preview(&h)["health"], "unavailable");
    let ticket = review(&h, "test");
    let stop = control::Action::CommandSources {
        generation: "old".into(),
        command: Operation::Stop {
            connection_id: None,
        },
    };
    assert_eq!(control::request(&dir, stop).unwrap()["ok"], true);
    call(&h, &["confirm", &ticket], false);
    let ticket = review(&h, "test");
    h.stop();
    h.start();
    call(&h, &["confirm", &ticket], false);
    assert_eq!(
        call(&h, &["read", id], true)["fields"][0]["reason"],
        "review_required"
    );
    assert!(command::readings(&dir, generation, &[], &keys).is_err());
}

#[test]
fn studio_command_builder_binds_selections_to_reviewed_tests() {
    use underglow::control::{
        self, Action,
        command::{BUILDER, Builder, Form, Format, Operation, Purpose},
    };
    let h = Harness::new(include_str!("../examples/layers-profile.toml"));
    let dir = h.dir.join("runtime");
    let info = control::discover(&dir).unwrap().studio.unwrap();
    assert!(info.features.iter().any(|f| f == BUILDER));
    let call = |op: Operation, ok: bool| {
        let reply = control::request(
            &dir,
            Action::CommandSources {
                generation: info.generation.clone(),
                command: op,
            },
        )
        .unwrap();
        assert_eq!(reply["status"]["state"], "paused");
        assert_eq!(reply["ok"], ok, "{reply}");
        reply["command"].clone()
    };
    let build = |op, ok| {
        call(
            Operation::Build {
                request: Box::new(op),
            },
            ok,
        )
    };
    let wait = |mut get: Box<dyn FnMut() -> Value + '_>, state: &str| {
        let end = Instant::now() + Duration::from_secs(4);
        loop {
            let reply = get();
            if reply["state"] != state {
                break reply;
            }
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let store = dir.join("command-sources.json");
    let form = Form {
        name: "Sensor".into(),
        folder: None,
        program: "/opt/example/sensor".into(),
        args: vec!["a b".into(), "".into(), "$HOME".into()],
        working_dir: "/".into(),
        interval_seconds: 30,
        timeout_seconds: 2,
        format: Format::Json,
    };
    let review = |form: Form, ok| {
        build(
            Builder::Review {
                form,
                revision: "0".into(),
            },
            ok,
        )
    };
    review(
        Form {
            program: "relative".into(),
            ..form.clone()
        },
        false,
    );
    review(
        Form {
            args: vec!["x\ny".into()],
            ..form.clone()
        },
        false,
    );
    let example = build(Builder::Example { form: form.clone() }, true);
    assert_eq!(example["state"], "example");
    assert!(!store.exists());
    let start = review(form.clone(), true);
    let ticket = wait(
        Box::new(|| {
            build(
                Builder::Prepared {
                    token: start["token"].as_str().unwrap().to_owned(),
                },
                true,
            )
        }),
        "pending",
    );
    assert_eq!(ticket["args"], json!(form.args));
    assert!(ticket["fixture"].as_bool().unwrap());
    let confirm = |ticket: &Value, ok| {
        call(
            Operation::Confirm {
                ticket: ticket["ticket"].as_str().unwrap().to_owned(),
            },
            ok,
        )
    };
    let test = confirm(&ticket, true);
    confirm(&ticket, false);
    let job = test["job"].as_str().unwrap().to_owned();
    let result = wait(
        Box::new(|| call(Operation::Result { job: job.clone() }, true)),
        "running",
    );
    assert!(!store.exists());
    assert_eq!(result["state"], "ready");
    let nodes = result["nodes"].as_array().unwrap();
    let i = nodes.iter().position(|n| n["milli"] == -4500).unwrap();
    let save = |selected, ok| {
        build(
            Builder::Save {
                job: job.clone(),
                selected,
            },
            ok,
        )
    };
    save(vec![0], false);
    save(vec![i, i], false);
    save(vec![999], false);
    assert!(!store.exists());
    let saved = save(vec![i], true);
    let id = saved["saved"].as_str().unwrap().to_owned();
    assert_eq!(saved, save(vec![i], true));
    save(vec![0], false);
    let list = call(Operation::List, true);
    assert!(!list.to_string().contains("/opt/example"));
    assert_eq!(list["sources"][0]["approved"], false);
    assert_eq!(list["sources"][0]["fields"].as_array().unwrap().len(), 1);
    let disk = fs::read_to_string(&store).unwrap();
    for s in ["-4500", "approved", "ticket", "job"] {
        assert!(!disk.contains(s));
    }
    let read = || {
        call(
            Operation::Read {
                connection_id: id.clone(),
            },
            true,
        )["fields"][0]
            .clone()
    };
    assert_eq!(read()["reason"], "review_required");
    let live = call(
        Operation::Review {
            connection_id: id.clone(),
            purpose: Purpose::Live,
        },
        true,
    );
    assert_eq!(live["args"], ticket["args"]);
    confirm(&live, true);
    assert_eq!(read()["sequence"], "0");
    let until = Instant::now() + Duration::from_secs(3);
    while read()["value_milli"] != -4500 {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(20));
    }
    let delete = |revision: &str, ok| {
        build(
            Builder::Delete {
                connection_id: id.clone(),
                revision: revision.into(),
                library_revision: list["library_revision"].as_str().unwrap().into(),
            },
            ok,
        )
    };
    delete("0", false);
    assert_eq!(read()["value_milli"], -4500);
    delete("1", true);
    assert_eq!(call(Operation::List, true)["sources"], json!([]));
}

#[test]
fn studio_v6_inactive_wash_crosses_skipped_boundaries_and_recovers_after_failure() {
    use std::os::unix::fs::PermissionsExt;
    use underglow::setup::SetupDocument;
    let mut h = Harness::new(include_str!("../examples/layers-profile.toml"));
    let dir = h.dir.join("runtime");
    let wash: SetupDocument =
        serde_json::from_str(include_str!("../examples/temperature-wash.json")).unwrap();
    let mut prior = wash.clone();
    prior.id = "weather".into();
    prior.layers.clear();
    prior.schema_version = 4;
    h.call(
        &["setup", "replace", "--expected-revision", "0"],
        Some(&json!(prior).to_string()),
        true,
    );
    let v4 = h.disk();
    let selected = h.show();
    let backup = dir.join("state.before-color-scales.json");
    let command = dir.join("state.before-command-signals.json");
    let store = json!({"op":"store","document":wash}).to_string();
    let update = ["library", "update", "--expected-revision", "1"];
    fs::create_dir(&backup).unwrap();
    h.call(&update, Some(&store), false);
    assert_eq!(h.disk(), v4);
    assert_eq!(fs::read(&command).unwrap(), v4);
    fs::remove_dir(&backup).unwrap();
    h.call(&update, Some(&store), true);
    for path in [&command, &backup] {
        assert_eq!(fs::read(path).unwrap(), v4);
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    h.stop();
    h.start();
    assert_eq!(h.show(), selected);
    assert_eq!(
        h.call(&["library", "get", "temperature-wash"], None, true)["library"]["document"],
        json!(wash)
    );
    h.call(
        &["library", "update", "--expected-revision", "2"],
        Some(r#"{"op":"delete","id":"temperature-wash"}"#),
        true,
    );
    let next = h.disk();
    assert_ne!(next, v4);
    h.call(
        &["library", "update", "--expected-revision", "3"],
        Some(&store),
        true,
    );
    assert_eq!(fs::read(&backup).unwrap(), v4);
    assert!(fs::read_dir(&dir).unwrap().flatten().any(|f| {
        f.path() != backup
            && f.file_name()
                .to_string_lossy()
                .starts_with("state.before-color-scales.")
            && fs::read(f.path()).unwrap() == next
    }));
}

#[test]
fn studio_v6_mixed_save_checks_both_stores_and_reopens_paused_without_approval() {
    use underglow::control::{self, Action, SaveMode, StudioBase};
    use underglow::setup::SetupDocument;
    let mut h = Harness::new(include_str!("../examples/layers-profile.toml"));
    let dir = h.dir.join("runtime");
    let file = dir.join("command-sources.json");
    let command = write_command_fixture(&file);
    let source = &command_sources::command_store()["sources"][0];
    let mut v5: Value = serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
    v5["schema_version"] = json!(5);
    v5["signals"].as_array_mut().unwrap().push(json!({
        "id":"disk","name":"Disk","source":"command","unit":"%",
        "connection_id":source["connection_id"],"field_id":source["fields"][0]["field_id"],
        "min_milli":0,"max_milli":100000
    }));
    let mut disk = v5["layers"][0].clone();
    disk["id"] = json!("disk");
    disk["renderer"]["signal_id"] = json!("disk");
    v5["layers"].as_array_mut().unwrap().push(disk);
    h.call(
        &["setup", "replace", "--expected-revision", "0"],
        Some(&v5.to_string()),
        true,
    );
    let selected = h.show();
    let prior = h.disk();
    let mut v6: Value =
        serde_json::from_str(include_str!("../examples/temperature-wash.json")).unwrap();
    v6["signals"]
        .as_array_mut()
        .unwrap()
        .extend(v5["signals"].as_array().unwrap().clone());
    v6["layers"]
        .as_array_mut()
        .unwrap()
        .push(v5["layers"][0].clone());
    let mut disk = v5["layers"][1].clone();
    disk["renderer"] = json!({"kind":"color-scale","signal_id":"disk","stops":[
        {"value_milli":0,"color":[0,0,0]}, {"value_milli":100000,"color":[255,0,0]}]});
    v6["layers"].as_array_mut().unwrap().push(disk);
    let doc: SetupDocument = serde_json::from_value(v6).unwrap();
    let guard = || {
        let info = control::discover(&dir).unwrap().studio.unwrap();
        let active = info.active_setup.unwrap();
        StudioBase {
            generation: info.generation,
            id: active.id,
            revision: active.revision,
            library_revision: info.library_revision,
            source_revision: Some(0),
            command_revision: info.command_revision,
        }
    };
    let save = |expected| {
        control::request(
            &dir,
            Action::StudioSave {
                expected,
                mode: SaveMode::Create,
                document: doc.clone(),
            },
        )
        .unwrap()
    };
    let base = guard();
    for (api, cmd) in [
        (None, Some(1)),
        (Some(0), None),
        (Some(1), Some(1)),
        (Some(0), Some(0)),
    ] {
        assert_eq!(
            save(StudioBase {
                source_revision: api,
                command_revision: cmd,
                ..base.clone()
            })["reason"],
            "source_changed"
        );
        assert_eq!(h.disk(), prior);
    }
    let saved = save(base);
    assert_eq!(saved["ok"], true, "{saved}");
    let backup = dir.join("state.before-color-scales.json");
    assert_eq!(fs::read(&backup).unwrap(), prior);
    let active = h.show();
    assert_eq!(active["document"]["layers"], json!(doc.layers));
    h.stop();
    h.start();
    assert_eq!(h.show(), active);
    let preview = h.call(&["preview"], None, true);
    assert_eq!(preview["status"]["state"], "paused");
    assert_eq!(preview["preview"]["meters"].as_object().unwrap().len(), 1);
    assert!(preview["preview"]["meters"]["meter"].is_object());
    for (api, cmd) in [(None, Some(1)), (Some(0), None)] {
        let expected = StudioBase {
            source_revision: api,
            command_revision: cmd,
            ..guard()
        };
        assert_eq!(
            control::request(&dir, Action::StudioResume { expected }).unwrap()["reason"],
            "source_changed"
        );
    }
    assert_eq!(
        control::request(&dir, Action::StudioResume { expected: guard() }).unwrap()["reason"],
        "source_unavailable"
    );
    h.call(&["resume"], None, false);
    assert_eq!(fs::read(&file).unwrap(), command);
    assert!(!dir.join("api-sources.json").exists());
    h.stop();
    let state = dir.join("state.json");
    let preserved = dir.join("preserved-v6.json");
    fs::rename(&state, &preserved).unwrap();
    fs::copy(&backup, &state).unwrap();
    h.start();
    assert_eq!(h.show(), selected);
    h.stop();
    fs::rename(preserved, state).unwrap();
    h.start();
    assert_eq!(h.show(), active);
    assert_eq!(h.call(&["status"], None, true)["status"]["state"], "paused");
    assert_eq!(fs::read(file).unwrap(), command);
}

#[test]
fn studio_v7_preserves_a_private_v6_snapshot_and_reopens() {
    use std::os::unix::fs::PermissionsExt;
    let mut h = Harness::new(include_str!("../examples/layers-profile.toml"));
    let dir = h.dir.join("runtime");
    let mut wash: Value =
        serde_json::from_str(include_str!("../examples/temperature-wash.json")).unwrap();
    h.call(
        &["setup", "replace", "--expected-revision", "0"],
        Some(&wash.to_string()),
        true,
    );
    let before = h.disk();
    let mut alert = wash["layers"][0].clone();
    alert["id"] = json!("freeze");
    alert["target"] = json!({"kind":"selection","keys":["Escape"]});
    alert["renderer"] = json!({"kind":"threshold-indicator","signal_id":"temperature","threshold":{
        "bands":[{"value_milli":-5000,"color":[255,255,255]}]}});
    wash["layers"].as_array_mut().unwrap().push(alert);
    wash["id"] = json!("with-alert");
    wash["schema_version"] = json!(7);
    let store = json!({"op":"store","document":wash}).to_string();
    h.call(
        &["library", "update", "--expected-revision", "1"],
        Some(&store),
        true,
    );
    let backup = dir.join("state.before-thresholds.json");
    assert_eq!(fs::read(&backup).unwrap(), before);
    assert_eq!(
        fs::metadata(&backup).unwrap().permissions().mode() & 0o777,
        0o600
    );
    h.stop();
    h.start();
    let doc = &h.call(&["library", "get", "with-alert"], None, true)["library"]["document"];
    assert_eq!(doc["schema_version"], 7);
    assert_eq!(
        doc["layers"][1]["renderer"]["threshold"]["bands"][0]["value_milli"],
        -5000
    );
}

#[test]
fn studio_v8_reopens_pulse_and_preserves_private_v7_library() {
    use std::os::unix::fs::PermissionsExt;
    let mut h = Harness::new(include_str!("../examples/layers-profile.toml"));
    let dir = h.dir.join("runtime");
    let pulse: Value =
        serde_json::from_str(include_str!("../examples/battery-pulse.json")).unwrap();
    let mut old = pulse.clone();
    old["id"] = json!("old");
    old["schema_version"] = json!(7);
    old["layers"][0]["renderer"] = json!({"kind":"threshold-indicator","signal_id":"charge",
        "threshold":{"bands":[{"value_milli":80000,"color":[10,20,30]}]}});
    h.call(
        &["setup", "replace", "--expected-revision", "0"],
        Some(&old.to_string()),
        true,
    );
    let before = h.disk();
    let update = json!({"op":"store","document":pulse}).to_string();
    h.call(
        &["library", "update", "--expected-revision", "1"],
        Some(&update),
        true,
    );
    let backup = dir.join("state.before-signal-pulses.json");
    assert_eq!(fs::read(&backup).unwrap(), before);
    assert_eq!(
        fs::metadata(&backup).unwrap().permissions().mode() & 0o777,
        0o600
    );
    h.stop();
    h.start();
    let doc = &h.call(&["library", "get", "battery-pulse"], None, true)["library"]["document"];
    assert_eq!(doc["schema_version"], 8);
    assert_eq!(doc["layers"][0]["renderer"], pulse["layers"][0]["renderer"]);
    assert_eq!(h.show()["document"]["schema_version"], 7);
}

#[test]
fn studio_v9_inactive_upgrade_blocks_on_failed_backup_and_restores_v8() {
    use std::os::unix::fs::PermissionsExt;
    let mut h = Harness::new(include_str!("../examples/layers-profile.toml"));
    let dir = h.dir.join("runtime");
    h.call(
        &["setup", "replace", "--expected-revision", "0"],
        Some(include_str!("../examples/battery-pulse.json")),
        true,
    );
    let selected = h.show();
    let before = h.disk();
    let mut context: Value =
        serde_json::from_str(include_str!("../examples/battery-context.json")).unwrap();
    for layer in context["layers"].as_array_mut().unwrap() {
        layer["enabled"] = json!(false);
    }
    let update = json!({"op":"store","document":context}).to_string();
    let backup = dir.join("state.before-signal-conditions.json");
    fs::create_dir(&backup).unwrap();
    let args = ["library", "update", "--expected-revision", "1"];
    h.call(&args, Some(&update), false);
    assert_eq!(h.disk(), before);
    fs::remove_dir(&backup).unwrap();
    h.call(&args, Some(&update), true);
    assert_eq!(fs::read(&backup).unwrap(), before);
    assert_eq!(
        fs::metadata(&backup).unwrap().permissions().mode() & 0o777,
        0o600
    );
    h.stop();
    h.start();
    let doc = &h.call(&["library", "get", "battery-context"], None, true)["library"]["document"];
    assert_eq!(doc["schema_version"], 9);
    assert_eq!(
        doc["layers"][0]["show_when"],
        context["layers"][0]["show_when"]
    );
    assert_eq!(h.show(), selected);
    h.stop();
    fs::copy(backup, dir.join("state.json")).unwrap();
    h.start();
    assert_eq!(h.show(), selected);
    h.call(&["library", "get", "battery-context"], None, false);
    assert_eq!(h.call(&["status"], None, true)["status"]["state"], "paused");
}

#[test]
fn studio_v9_condition_only_providers_require_review_even_behind_a_false_rule() {
    condition_only_providers(false);
}

#[test]
fn studio_v10_grouped_condition_only_providers_require_review() {
    condition_only_providers(true);
}

fn condition_only_providers(grouped: bool) {
    use underglow::control::{self, Action, SaveMode, StudioBase};
    use underglow::setup::SetupDocument;
    for provider in ["command", "api"] {
        let mut h = Harness::new(include_str!("../examples/layers-profile.toml"));
        let dir = h.dir.join("runtime");
        let path = dir.join("command-sources.json");
        let command = write_command_fixture(&path);
        let source = &command_sources::command_store()["sources"][0];
        let mut doc: Value =
            serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
        doc["schema_version"] = json!(9);
        doc["signals"].as_array_mut().unwrap().push(json!({
            "id":"gate","name":"Gate only","source":provider,"unit":"%",
            "connection_id":source["connection_id"],"field_id":source["fields"][0]["field_id"],
            "min_milli":0,"max_milli":100000
        }));
        doc["layers"][0]["show_when"] = json!({"match":"all","conditions":[
            {"signal_id":doc["signals"][0]["id"],"op":"lt","value_milli":0},
            {"signal_id":"gate","op":"gte","value_milli":-1000}
        ]});
        if grouped {
            let mut other = doc["layers"][0].clone();
            other["id"] = json!("other");
            doc["layers"].as_array_mut().unwrap().push(other);
            doc["layer_groups"] = json!([{"kind":"custom", "id":"pair", "name":"Pair",
                "members":["meter","other"], "parameters":[{"id":"linked","name":"Same gate",
                    "signal_id":"gate","comparisons":[{"layer_id":"meter","op":"gte"},{"layer_id":"other","op":"gte"}]}]}]);
            doc["schema_version"] = json!(10);
        }
        let document: SetupDocument = serde_json::from_value(doc).unwrap();
        let guard = || {
            let info = control::discover(&dir).unwrap().studio.unwrap();
            assert!(info.supports_signal_conditions());
            let active = info.active_setup.unwrap();
            StudioBase {
                generation: info.generation,
                id: active.id,
                revision: active.revision,
                library_revision: info.library_revision,
                source_revision: (provider == "api").then_some(0),
                command_revision: (provider == "command").then_some(1),
            }
        };
        if grouped {
            use underglow::control::visualizations::Operation;
            let item = underglow::visualizations::Item::capture(
                &document,
                "pair",
                "saved".into(),
                "Warnings".into(),
            )
            .unwrap();
            let catalog = |command| {
                control::request(
                    &dir,
                    Action::Visualizations {
                        generation: guard().generation,
                        command,
                    },
                )
                .unwrap()
            };
            assert_eq!(
                catalog(Operation::Create {
                    revision: 0,
                    item: Box::new(item.clone())
                })["ok"],
                true
            );
            let reviewed = catalog(Operation::Get {
                id: item.id.clone(),
            });
            assert_eq!(reviewed["visualizations"]["item"], json!(item));
            let encoded = fs::read_to_string(dir.join("visualizations.json")).unwrap();
            assert!(!encoded.contains("connection_id") && !encoded.contains("field_id"));
            assert_eq!(fs::read(&path).unwrap(), command);
            assert!(!dir.join("api-sources.json").exists());
        }
        let before = h.disk();
        let mut stale = guard();
        stale.source_revision = None;
        stale.command_revision = None;
        let save = |expected| {
            control::request(
                &dir,
                Action::StudioSave {
                    expected,
                    mode: SaveMode::Create,
                    document: document.clone(),
                },
            )
            .unwrap()
        };
        assert_eq!(save(stale)["reason"], "source_changed");
        assert_eq!(h.disk(), before);
        let saved = save(guard());
        assert_eq!(saved["ok"], true, "{saved}");
        let snapshot = dir.join("state.before-layer-groups.json");
        if grouped {
            assert_eq!(fs::read(snapshot).unwrap(), before);
        } else {
            assert!(!snapshot.exists());
        }
        for name in ["signals", "signal-pulses", "signal-conditions"] {
            assert_eq!(
                fs::read(dir.join(format!("state.before-{name}.json"))).unwrap(),
                before
            );
        }
        h.stop();
        h.start();
        let frame = h.call(&["preview"], None, true);
        let gate = &frame["preview"]["visualizations"]["meter"]["show_when"];
        assert_eq!(gate["rows"][1]["signal_id"], "gate", "{frame}");
        assert_eq!(gate["rows"][1]["result"], "unknown");
        assert_eq!(gate["rows"][1]["value_milli"], Value::Null);
        let mut expired = guard();
        if provider == "command" {
            expired.command_revision = Some(0);
        } else {
            expired.source_revision = Some(1);
        }
        let resume = |expected| control::request(&dir, Action::StudioResume { expected }).unwrap();
        assert_eq!(resume(expired)["reason"], "source_changed");
        assert_eq!(resume(guard())["reason"], "source_unavailable");
        if provider == "command" {
            // Simulation serves recorded output. Only the reviewed test and
            // explicit preview demand may produce a reading.
            let id = source["connection_id"].as_str().unwrap();
            let confirm = |purpose: &str| {
                let review = h.call(&["command", "review", id, purpose], None, true);
                let ticket = review["command"]["ticket"].as_str().unwrap();
                h.call(&["command", "confirm", ticket], None, true)["command"].clone()
            };
            let job = confirm("test");
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                let result = h.call(
                    &["command", "result", job["job"].as_str().unwrap()],
                    None,
                    true,
                );
                if result["command"]["state"] == "ready" {
                    assert_eq!(result["command"]["fixture"], true);
                    break;
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(15));
            }
            assert_eq!(confirm("live")["state"], "approved");
            let key = control::command::Key {
                provider: underglow::meter::FieldProvider::Command,
                connection_id: id.into(),
                field_id: source["fields"][0]["field_id"].as_str().unwrap().into(),
            };
            let generation = guard().generation;
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                let batch =
                    control::command::readings(&dir, &generation, &[], std::slice::from_ref(&key))
                        .unwrap();
                if batch.fields[0].value_milli == Some(44000) {
                    break;
                }
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(15));
            }
            let preview = h.call(&["preview"], None, true);
            let meter = &preview["preview"]["visualizations"]["meter"];
            assert_eq!(meter["show_when"]["rows"][1]["value_milli"], 44000);
            assert_eq!(meter["show_when"]["rows"][1]["result"], "pass");
            assert_eq!(meter["active"], false);
            assert_eq!(resume(guard())["reason"], "hardware_disabled");
            h.stop();
            h.start();
            assert_eq!(resume(guard())["reason"], "source_unavailable");
        }
        h.call(&["resume"], None, false);
        assert_eq!(fs::read(&path).unwrap(), command);
        assert!(!dir.join("api-sources.json").exists());
    }
}

#[test]
fn studio_v10_inactive_group_snapshot_and_v9_restore() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let mut h = Harness::new(include_str!("../examples/layers-profile.toml"));
    let dir = h.dir.join("runtime");
    h.call(
        &["setup", "replace", "--expected-revision", "0"],
        Some(include_str!("../examples/battery-context.json")),
        true,
    );
    let before = h.disk();
    let selected = h.show();
    let mut grouped: Value =
        serde_json::from_str(include_str!("../docs/phase-12/battery-status.v10.json")).unwrap();
    grouped["id"] = json!("disabled-group");
    for layer in grouped["layers"].as_array_mut().unwrap() {
        layer["enabled"] = json!(false);
    }
    let args = ["library", "update", "--expected-revision", "1"];
    let store = |document: &Value| json!({"op":"store","document":document}).to_string();
    let backup = dir.join("state.before-layer-groups.json");
    let mut bad = grouped.clone();
    bad["layer_groups"][0]["members"]["critical"] = json!("gone");
    h.call(&args, Some(&store(&bad)), false);
    assert!(!backup.exists());
    assert_eq!(h.disk(), before);
    symlink(dir.join("state.json"), &backup).unwrap();
    h.call(&args, Some(&store(&grouped)), false);
    assert_eq!(h.disk(), before);
    fs::remove_file(&backup).unwrap();
    fs::write(&backup, &before).unwrap();
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o644)).unwrap();
    h.call(&args, Some(&store(&grouped)), false);
    assert_eq!(h.disk(), before);
    // Retry a state commit after its private backup was already published.
    fs::set_permissions(&backup, fs::Permissions::from_mode(0o600)).unwrap();
    h.call(&args, Some(&store(&grouped)), true);
    assert_eq!(fs::read(&backup).unwrap(), before);
    let saved = h.disk();
    h.stop();
    h.start();
    assert_eq!(h.show(), selected);
    let entry = h.call(&["library", "get", "disabled-group"], None, true);
    assert_eq!(
        entry["library"]["document"]["layer_groups"],
        grouped["layer_groups"]
    );
    assert_eq!(h.disk(), saved);
    h.stop();
    fs::copy(backup, dir.join("state.json")).unwrap();
    h.start();
    assert_eq!(h.show(), selected);
    h.call(&["library", "get", "disabled-group"], None, false);
    assert_eq!(h.disk(), before);
}

#[test]
fn studio_v10_active_group_save_restart_and_invalid_replacement() {
    use std::os::unix::fs::PermissionsExt;
    use underglow::control::{self, Action, SaveMode, StudioBase};
    let mut h = Harness::new(include_str!("../examples/layers-profile.toml"));
    let dir = h.dir.join("runtime");
    h.call(
        &["setup", "replace", "--expected-revision", "0"],
        Some(include_str!("../examples/battery-context.json")),
        true,
    );
    let before = h.disk();
    let info = control::discover(&dir).unwrap().studio.unwrap();
    let active = info.active_setup.unwrap();
    let expected = StudioBase {
        generation: info.generation,
        id: active.id,
        revision: active.revision,
        library_revision: info.library_revision,
        source_revision: None,
        command_revision: None,
    };
    let document: underglow::setup::SetupDocument =
        serde_json::from_str(include_str!("../docs/phase-12/battery-status.v10.json")).unwrap();
    let save = |document| {
        control::request(
            &dir,
            Action::StudioSave {
                mode: SaveMode::Active,
                expected: expected.clone(),
                document,
            },
        )
        .unwrap()
    };
    let mut invalid = document.clone();
    invalid.layers.swap(0, 1);
    assert_eq!(save(invalid)["reason"], "invalid_document");
    assert_eq!(h.disk(), before);
    let reply = save(document.clone());
    assert_eq!(reply["ok"], true, "{reply}");
    let path = dir.join("state.before-layer-groups.json");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let saved = h.disk();
    assert_eq!(save(document.clone())["reason"], "conflict");
    assert_eq!(h.disk(), saved);
    h.stop();
    h.start();
    assert_eq!(h.call(&["status"], None, true)["status"]["state"], "paused");
    let mut expected = document;
    expected.revision = 2;
    assert_eq!(h.show()["document"], json!(expected));
    assert_eq!(
        h.call(&["library", "get", "battery-context"], None, true)["library"]["document"],
        json!(expected)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn visualization_catalog_is_private_revision_checked_and_independent_of_setup_state() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    use underglow::{
        control::{
            self, Action,
            visualizations::{FEATURE, Operation::*},
        },
        visualizations::Item,
    };
    let mut h = Harness::new(include_str!("../examples/layers-profile.toml"));
    let dir = h.dir.join("runtime");
    let path = dir.join("visualizations.json");
    let info = control::discover(&dir).unwrap().studio.unwrap();
    assert!(info.features.iter().any(|f| f == FEATURE));
    let before = h.disk();
    let send = |generation: &str, command| {
        control::request(
            &dir,
            Action::Visualizations {
                generation: generation.into(),
                command,
            },
        )
        .unwrap()
    };
    let session = &info.generation;
    let list = send(session, List);
    assert_eq!(list["visualizations"], json!({"revision":0,"items":[]}));
    assert!(!path.exists());
    let doc =
        serde_json::from_str(include_str!("../docs/phase-12/battery-status.v10.json")).unwrap();
    let item = Item::capture(
        &doc,
        "battery-status",
        "travel".into(),
        "Travel battery".into(),
    )
    .unwrap();
    let create = |revision, id: &str| {
        let mut v = item.clone();
        v.id = id.into();
        Create {
            revision,
            item: Box::new(v),
        }
    };
    for (n, id) in ["travel", "second"].into_iter().enumerate() {
        let reply = send(session, create(n as u64, id));
        assert_eq!(reply["ok"], true, "{reply}");
        assert!(reply["visualizations"].get("item").is_none());
        assert_eq!(
            reply["visualizations"]["items"][n]["name"],
            "Travel battery"
        );
        assert_eq!(reply["visualizations"]["revision"], n + 1);
        assert_eq!(reply["status"]["state"], "paused");
    }
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let saved = fs::read(&path).unwrap();
    for op in [
        create(2, "second"),
        create(1, "third"),
        Delete {
            revision: 2,
            id: "travel".into(),
            confirmed: false,
        },
        Rename {
            revision: 1,
            id: "travel".into(),
            name: "outdated".into(),
        },
    ] {
        assert_eq!(send(session, op)["ok"], false);
        assert_eq!(fs::read(&path).unwrap(), saved);
    }
    assert_eq!(h.disk(), before);
    h.stop();
    h.start();
    assert_eq!(send(session, create(2, "stale"))["ok"], false);
    let current = control::discover(&dir).unwrap().studio.unwrap().generation;
    let get = || {
        send(
            &current,
            Get {
                id: "travel".into(),
            },
        )
    };
    assert_eq!(get()["visualizations"]["item"], json!(item));
    assert_eq!(
        send(
            &current,
            Rename {
                revision: 2,
                id: "travel".into(),
                name: "Commute".into()
            }
        )["ok"],
        true
    );
    assert_eq!(get()["visualizations"]["item"]["name"], "Commute");
    assert_eq!(
        send(
            &current,
            Delete {
                revision: 3,
                id: "travel".into(),
                confirmed: true
            }
        )["ok"],
        true
    );
    assert!(get()["visualizations"].get("item").is_none());
    assert_eq!(
        send(&current, List)["visualizations"]["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // A full catalog can still be read. A rejected addition leaves its bytes intact.
    let items: Vec<_> = (0..underglow::visualizations::MAX_ITEMS)
        .map(|n| {
            let mut v = item.clone();
            v.id = format!("item-{n}");
            v
        })
        .collect();
    let full =
        serde_json::to_vec(&json!({"schema_version":1,"revision":64,"items":items})).unwrap();
    fs::write(&path, &full).unwrap();
    assert_eq!(
        send(&current, List)["visualizations"]["items"]
            .as_array()
            .unwrap()
            .len(),
        64
    );
    assert_eq!(send(&current, create(64, "overflow"))["ok"], false);
    assert_eq!(fs::read(&path).unwrap(), full);
    // A competing source writer holds the same runtime lock.
    let guard = fs::File::open(&dir).unwrap();
    guard.try_lock().unwrap();
    assert_eq!(
        send(
            &current,
            Delete {
                revision: 64,
                id: "item-0".into(),
                confirmed: true
            }
        )["ok"],
        false
    );
    assert_eq!(fs::read(&path).unwrap(), full);
    drop(guard);
    for bytes in [
        b"{".to_vec(),
        br#"{"schema_version":2,"revision":0,"items":[]}"#.to_vec(),
        vec![b' '; underglow::visualizations::MAX_BYTES + 1],
    ] {
        fs::write(&path, &bytes).unwrap();
        assert_eq!(send(&current, List)["ok"], false);
        assert_eq!(send(&current, create(0, "another"))["ok"], false);
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    h.stop();
    h.start();
    let current = control::discover(&dir).unwrap().studio.unwrap().generation;
    assert_eq!(send(&current, List)["ok"], false);
    assert!(h.show()["document"].is_object());
    let backup = dir.join("backup.json");
    fs::rename(&path, &backup).unwrap();
    fs::write(&backup, &saved).unwrap();
    symlink(&backup, &path).unwrap();
    assert_eq!(send(&current, List)["ok"], false);
    assert_eq!(send(&current, create(2, "unsafe"))["ok"], false);
    assert_eq!(fs::read(&backup).unwrap(), saved);
    assert!(fs::symlink_metadata(&path).unwrap().is_symlink());
}

#[test]
fn studio_v10_two_insertions_reopen_without_the_original_preset() {
    use underglow::{
        control::{self, Action, SaveMode, StudioBase, visualizations::Operation},
        layer_groups::thresholds,
        setup::{SetupDocument, Target},
        visualizations::Item,
    };
    let mut h = Harness::new(include_str!("../examples/layers-profile.toml"));
    let dir = h.dir.join("runtime");
    let info = control::discover(&dir).unwrap().studio.unwrap();
    let active = info.active_setup.unwrap();
    let catalog = |command| {
        control::request(
            &dir,
            Action::Visualizations {
                generation: info.generation.clone(),
                command,
            },
        )
        .unwrap()
    };
    let mut battery: SetupDocument =
        serde_json::from_str(include_str!("../docs/phase-12/battery-status.v10.json")).unwrap();
    thresholds::battery(&mut battery, "battery-status", 20_000, 35_000, None).unwrap();
    let item = Item::capture(
        &battery,
        "battery-status",
        "travel".into(),
        "Travel battery".into(),
    )
    .unwrap();
    assert_eq!(
        catalog(Operation::Create {
            revision: 0,
            item: Box::new(item)
        })["ok"],
        true
    );
    let get = catalog(Operation::Get {
        id: "travel".into(),
    });
    let saved: Item = serde_json::from_value(get["visualizations"]["item"].clone()).unwrap();
    let cpu: SetupDocument =
        serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
    let mut first = saved.insert(&cpu, &Default::default(), None).unwrap();
    let group = first.layer_groups[0].id().to_owned();
    thresholds::battery(&mut first, &group, 24_000, 35_000, None).unwrap();
    let bar: Target =
        serde_json::from_value(json!({"kind":"selection","keys":["LightBar"]})).unwrap();
    let both = saved
        .insert(&first, &Default::default(), Some(&bar))
        .unwrap();
    let reply = control::request(
        &dir,
        Action::StudioSave {
            mode: SaveMode::Create,
            expected: StudioBase {
                generation: info.generation.clone(),
                id: active.id,
                revision: active.revision,
                library_revision: info.library_revision,
                source_revision: None,
                command_revision: None,
            },
            document: both.clone(),
        },
    )
    .unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    let before = h.disk();
    assert_eq!(
        catalog(Operation::Delete {
            revision: 1,
            id: "travel".into(),
            confirmed: true
        })["ok"],
        true
    );
    assert_eq!(h.disk(), before);
    h.stop();
    h.start();
    let reopened: SetupDocument = serde_json::from_value(h.show()["document"].clone()).unwrap();
    assert_eq!(reopened.layers, both.layers);
    assert_eq!(reopened.signals, both.signals);
    assert_eq!(reopened.layer_groups, both.layer_groups);
    assert_eq!(reopened.layers[0], cpu.layers[0]);
    for (index, cutoff) in [(1, 24_000), (4, 20_000)] {
        assert_eq!(
            json!(reopened.layers[index])["show_when"]["conditions"][1]["value_milli"],
            cutoff
        );
    }
}
