//! Engine-only development surface. Never contact the internet or a keyboard.
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    process::Command,
};

#[test]
fn public_source_review_save_enable_poll_reopen_and_revoke() {
    let dir = std::env::temp_dir().join(format!("api-dev-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let file = dir.join("api-sources.json");
    let run = |args: &[&str], ok: bool| {
        let out = Command::new(env!("CARGO_BIN_EXE_underglow"))
            .env("WOOTING_DEV_SIMULATION", "1")
            .arg("api-dev")
            .arg("--state-dir")
            .arg(&dir)
            .args(["--fixture", "tests/fixtures/api-series.json"])
            .args(args)
            .output()
            .unwrap();
        for stream in [&out.stdout, &out.stderr] {
            let text = String::from_utf8_lossy(stream);
            for marker in ["studio-canary-8", "api_key", "827365"] {
                assert!(
                    !text.contains(marker),
                    "fixture data leaked through API command"
                );
            }
        }
        assert_eq!(
            out.status.success(),
            ok,
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let draft = "examples/api-series.json";
    run(&["review", draft], true);
    run(
        &["test", draft, "--send-to", "wrong.org", "--save-at", "0"],
        false,
    );
    assert!(!file.exists());
    let one = run(&["test", draft, "--send-to", "example.org"], true);
    assert!(one.contains("-3501"));
    assert!(!file.exists());
    run(
        &["test", draft, "--send-to", "example.org", "--save-at", "0"],
        true,
    );
    let recovered = run(
        &["test", draft, "--send-to", "example.org", "--save-at", "0"],
        true,
    );
    assert!(!recovered.contains("nodes"));
    let state = || serde_json::from_str::<Value>(&fs::read_to_string(&file).unwrap()).unwrap();
    let first = state();
    assert_eq!(first["sources"][0]["enabled"], false);
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(!first.to_string().contains("-3501"));
    let id = first["sources"][0]["connection_id"].as_str().unwrap();
    let field = &first["sources"][0]["fields"][0]["field_id"];
    let setup = dir.join("setup.json");
    fs::write(&setup,json!({"schema_version":4,"id":"demo","name":"Demo",
        "signals":[{"id":"wind","name":"Wind","source":"api","connection_id":id,
        "field_id":field,"unit":"m/s","min_milli":-5000,"max_milli":0}],
        "layers":[{"id":"meter","name":"Meter","target":{"kind":"selection","keys":["F1","F2","F3","F4"]},
        "renderer":{"kind":"gradient-meter","signal_id":"wind","colors":[[0,0,0],[127,127,127],[255,255,255]]}}]}).to_string()).unwrap();
    let watch = [
        "watch",
        id,
        "--host",
        "example.org",
        "--seconds",
        "1",
        "--setup",
        setup.to_str().unwrap(),
    ];
    run(&watch, false);
    run(&["enable", id, "1", "--host", "wrong.org"], false);
    run(&["enable", id, "1", "--host", "example.org"], true);
    run(&["disable", id, "1"], false);
    assert!(run(&watch, true).contains("\"lit_counts\":[1]"));
    run(&["rename", id, "2", "Wind"], true);
    assert_eq!(state()["sources"][0]["approved_revision"], 3);
    run(&["interval", id, "3", "900"], true);
    run(&watch, false);
    run(&["enable", id, "4", "--host", "example.org"], true);
    run(&["disable", id, "5"], true);
    run(&watch, false);
    assert_eq!(state()["sources"][0]["fields"][0]["field_id"], *field);
    assert!(!run(&["list"], true).contains("speed.m/s"));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    fs::remove_dir_all(&dir).unwrap();
}
