//! Exercise the developer entry point with recorded output only.
use std::process::Command;
use underglow::render::{Color, Frame};

fn preview(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_underglow"))
        .env("WOOTING_DEV_SIMULATION", "1")
        .arg("disk-dev")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn rendered_bytes_match_physical_function_row_including_gaps() {
    for (fixture, usage, available, count) in [
        ("macos-data", 44_000, 507_355, 5),
        ("macos-root", 3_000, 507_355, 0),
        ("linux-root", 12_000, 12_721, 1),
    ] {
        let output = preview(&["--fixture", fixture, "--format", "json"]);
        assert!(output.status.success(), "{:?}", output.stderr);
        let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(data["meter"]["value_milli"], usage);
        assert_eq!(data["meter"]["lit_count"], count);
        assert_eq!(data["meter"]["unit"], "%");
        assert_eq!(data["available_gib_milli"], available);
        assert_eq!(data["live"], false);
        assert_eq!(
            data["mount"],
            if fixture == "macos-data" {
                "/System/Volumes/Data"
            } else {
                "/"
            }
        );
        assert_eq!(data["columns"], 21);
        let mut expected = Frame::black();
        let ramp = [
            [56, 151, 255],
            [90, 157, 220],
            [125, 164, 185],
            [162, 171, 149],
            [197, 178, 114],
        ];
        for (i, &[r, g, b]) in ramp.iter().take(count).enumerate() {
            expected.set(0, i + 1, Color::new(r, g, b));
        }
        assert_eq!(data["rgb"], serde_json::json!(expected.as_bytes()));
    }
}

#[test]
fn no_implicit_runs_or_unreviewed_arguments() {
    for args in [
        &[][..],
        &["--live"],
        &["--live", "--fixture", "macos-data"],
        &["--fixture", "/tmp/foo"],
        &["--live", "--path", "/"],
        &["--live", "--command", "df"],
    ] {
        let output = preview(args);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    }
    let output = Command::new(env!("CARGO_BIN_EXE_underglow"))
        .env_remove("WOOTING_DEV_SIMULATION")
        .env("CI", "true")
        .args(["disk-dev", "--live"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("disabled"));
}
