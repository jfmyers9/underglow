//! Only the host talks to the private engine socket. A write is never retried.
use crate::draft::{self, CONFLICT, Origin};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use underglow::control::{self, Action, ControlError, SaveMode, StudioReason};
use underglow::setup::SetupDocument;
use underglow::setup_library::SetupSummary;

pub fn dir() -> Result<std::path::PathBuf, String> {
    control::state_dir().map_err(|_| "Engine state is unavailable.".into())
}

pub async fn background<T: Send + 'static>(
    op: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(op)
        .await
        .map_err(|_| "Could not complete the engine request.")?
}

#[tauri::command]
pub async fn list_setups(expected: Origin) -> Result<Vec<SetupSummary>, String> {
    background(move || {
        let dir = dir()?;
        let mut reply =
            control::request(&dir, Action::LibraryList).map_err(|_| "Library unavailable.")?;
        if reply["ok"] != true
            || reply["library"]["revision"] != expected.guard()?.library_revision
            || draft::current(&dir)? != expected
        {
            return Err(CONFLICT.into());
        }
        serde_json::from_value(reply["library"]["setups"].take())
            .map_err(|_| "Cannot read the setup list.".into())
    })
    .await
}

fn rejection(reply: &serde_json::Value) -> String {
    use StudioReason::*;
    let message = match serde_json::from_value(reply["reason"].clone()).ok() {
        Some(Conflict) => CONFLICT,
        Some(SourceChanged) => "Source settings changed. Review them again before continuing.",
        Some(SourceUnavailable) => {
            "Review the sources used by enabled layers. Disable layers whose sources are unavailable."
        }
        Some(PauseRequired) => "The engine has not confirmed a clean pause. Pause lighting first.",
        Some(InvalidDocument) => "Check the setup and library size limits. Your draft is intact.",
        Some(PersistenceFailed) => {
            "Could not save. Check state directory permissions, backup and storage limits."
        }
        Some(HardwareDisabled) => "Keyboard access is disabled in the demo.",
        Some(ActivationFailed) => {
            "Check your RGB SDK and keyboard connection. The engine may be retrying."
        }
        Some(ReleaseFailed) => "Release failed. Check the keyboard and restart the engine.",
        _ => "The engine rejected this operation. Check that Studio and the engine are up to date.",
    };
    message.into()
}

pub fn lighting(dir: &Path, action: Action) -> Result<(), String> {
    let reply = control::request(dir, action)
        .map_err(|_| "Lighting request unconfirmed. Check engine status before trying again.")?;
    if reply["ok"] != true {
        return Err(rejection(&reply));
    }
    Ok(())
}

fn check_visualization_support(info: &control::StudioInfo, version: u32) -> Result<(), String> {
    if version == underglow::setup::SIGNAL_PULSE_SCHEMA_VERSION && !info.supports_signal_pulse() {
        return Err("Update the engine to use signal pulses. Lighting is unchanged.".into());
    }
    if version == underglow::setup::THRESHOLD_SCHEMA_VERSION && !info.supports_threshold() {
        return Err("Update the engine to use threshold indicators. Lighting is unchanged.".into());
    }
    if version == underglow::setup::COLOR_SCALE_SCHEMA_VERSION && !info.supports_color_scale() {
        return Err("Update the engine to use color scales. Lighting is unchanged.".into());
    }
    Ok(())
}

// The schema is a minimum reader version, not a list of renderer capabilities.
// Groups can include any mix of conditional and unconditional renderers.
fn check_setup_support(info: &control::StudioInfo, doc: &SetupDocument) -> Result<(), String> {
    use underglow::{
        meter::FieldProvider,
        setup::{self, Renderer},
    };
    let has = |feature: &str| info.features.iter().any(|f| f == feature);
    let grouped = !doc.layer_groups.is_empty();
    if grouped && !info.supports_layer_groups() {
        return Err("Update the engine to use layer groups. Lighting is unchanged.".into());
    }
    let conditional = doc.layers.iter().any(|layer| layer.show_when.is_some());
    let review_inputs = conditional || grouped;
    if conditional && !info.supports_signal_conditions() {
        return Err("Update the engine to use layer conditions. Lighting is unchanged.".into());
    }
    for layer in &doc.layers {
        match layer.renderer {
            Renderer::ColorScale { .. } => {
                check_visualization_support(info, setup::COLOR_SCALE_SCHEMA_VERSION)?
            }
            Renderer::ThresholdIndicator { .. } => {
                check_visualization_support(info, setup::THRESHOLD_SCHEMA_VERSION)?
            }
            Renderer::SignalPulse { .. } => {
                check_visualization_support(info, setup::SIGNAL_PULSE_SCHEMA_VERSION)?
            }
            Renderer::GradientMeter { .. } if review_inputs && !has("gradient-meter") => {
                return Err(
                    "Update the engine to use gradient meters. Lighting is unchanged.".into(),
                );
            }
            _ => (),
        }
    }
    if !info.setup_versions.contains(&doc.schema_version)
        || (doc.has_fields(FieldProvider::Api)
            && (!has(control::api::ACTIVATION)
                || (review_inputs
                    && (!has(control::api::FEATURE) || !has(control::api::READINGS)))))
        || (review_inputs
            && doc.has_fields(FieldProvider::Command)
            && ![
                control::command::FEATURE,
                control::command::BUILDER,
                control::command::ACTIVATION,
                control::command::READINGS,
            ]
            .into_iter()
            .all(has))
    {
        return Err(format!(
            "Update the engine to use setup v{} and its sources. Lighting is unchanged.",
            doc.schema_version
        ));
    }
    let supported = info.live_metrics();
    if doc.signals.iter().any(|s| !supported.contains(&s.metric)) {
        return Err(
            "This engine cannot sample every signal in the setup. Lighting is unchanged.".into(),
        );
    }
    Ok(())
}

pub fn resume(
    dir: &Path,
    expected: control::StudioBase,
    doc: &SetupDocument,
) -> Result<(), String> {
    if doc.schema_version >= underglow::setup::COLOR_SCALE_SCHEMA_VERSION {
        let info = control::discover(dir)
            .ok()
            .and_then(|reply| reply.studio)
            .ok_or("Cannot verify visualization support. Lighting is unchanged.")?;
        check_setup_support(&info, doc)?;
        if !info
            .features
            .iter()
            .any(|feature| feature == "studio-resume")
        {
            return Err("Keyboard output is unavailable.".into());
        }
    }
    lighting(dir, Action::StudioResume { expected })
}

pub fn save(
    dir: &Path,
    expected: Origin,
    mode: SaveMode,
    doc: SetupDocument,
    pause: bool,
    source_revision: Option<String>,
    command_revision: Option<String>,
) -> Result<(Origin, SetupDocument), String> {
    doc.validate()?;
    let mut base = expected.guard()?;
    if doc.has_fields(underglow::meter::FieldProvider::Api) {
        base.source_revision = Some(
            source_revision
                .ok_or("Review API sources before saving.")?
                .parse()
                .map_err(|_| "Invalid source revision.")?,
        );
    }
    // Recheck the running engine before a potentially disruptive pause. The
    // engine still checks both revisions atomically on every mutation.
    let info = control::discover(dir)
        .ok()
        .and_then(|reply| reply.studio)
        .ok_or("Cannot verify engine compatibility. Your draft is unchanged.")?;
    check_setup_support(&info, &doc)?;
    if !info.features.iter().any(|f| f == "studio-save")
        || (pause && !info.features.iter().any(|f| f == "studio-pause"))
    {
        return Err(format!(
            "Update the engine to save setup v{}. Lighting is unchanged.",
            doc.schema_version
        ));
    }
    if doc.has_fields(underglow::meter::FieldProvider::Command) {
        let reviewed = command_revision
            .ok_or("Review command sources before saving.")?
            .parse()
            .map_err(|_| "Invalid command source revision.")?;
        if Some(reviewed) != info.command_revision {
            return Err(
                "Command sources changed. Review them again. Lighting is unchanged.".into(),
            );
        }
        base.command_revision = Some(reviewed);
    }
    if Origin::from_info(info)? != expected {
        return Err(CONFLICT.into());
    }
    if pause {
        lighting(
            dir,
            Action::StudioPause {
                expected: base.clone(),
            },
        )?;
    }
    let action = Action::StudioSave {
        expected: base.clone(),
        mode,
        document: doc.clone(),
    };
    let verify = |origin: &Origin, saved: &SetupDocument| {
        let Ok(now) = origin.guard() else {
            return false;
        };
        now.generation == base.generation
            && now.id == doc.id
            && now.revision == saved.revision
            && base.revision.checked_add(1) == Some(now.revision)
            && base.library_revision.checked_add(1) == Some(now.library_revision)
            && underglow::setup_library::same_content(&doc, saved)
    };
    if let Ok(mut reply) = control::request(dir, action) {
        if reply["ok"] == false && reply["reason"] != "response_too_large" {
            return Err(rejection(&reply));
        }
        if reply["ok"] == true
            && reply["status"]["state"] == "paused"
            && let Ok(info) = serde_json::from_value(reply["studio"].take())
            && let Ok(origin) = Origin::from_info(info)
            && let Ok(saved) = serde_json::from_value(reply["setup"]["document"].take())
            && verify(&origin, &saved)
        {
            return Ok((origin, saved));
        }
    }
    // The rename may already have committed even if the connection closed.
    if let Ok((origin, saved)) = draft::load(dir, None)
        && verify(&origin, &saved)
    {
        return Ok((origin, saved));
    }
    Err(
        "Save unconfirmed. Check the active setup before trying again. Your draft is intact."
            .into(),
    )
}

#[tauri::command]
pub async fn start_engine() -> Result<(), String> {
    background(launch_paused).await
}

fn launch_paused() -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    if std::env::var_os("WOOTING_DEV_SUPERVISED").is_some()
        || std::env::var_os("WOOTING_DEV_SIMULATION").is_some()
    {
        return Err("Start the engine through the development launcher.".into());
    }
    let dir = dir()?;
    match control::discover(&dir) {
        Ok(_) => return Ok(()),
        Err(ControlError::Unavailable(_)) => (),
        _ => return Err("An engine may already be running. Check its status.".into()),
    }
    let sibling = std::env::current_exe()
        .map_err(|_| "Cannot locate the Studio executable.")?
        .with_file_name("underglow");
    #[cfg(debug_assertions)]
    let sibling = if sibling.is_file() {
        sibling
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/underglow")
    };
    let mut child = Command::new(sibling)
        .args(["engine", "--paused"])
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Cannot launch the companion underglow binary.")?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if child
            .try_wait()
            .map_err(|_| "Cannot read engine status.")?
            .is_some()
        {
            return Err(
                "Engine exited. Check for another running engine or an incompatible state file."
                    .into(),
            );
        }
        if control::discover(&dir).is_ok() || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    control::discover(&dir)
        .map(|_| ())
        .map_err(|_| "Engine startup unconfirmed. Check the Engine tab.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;

    fn origin() -> Origin {
        serde_json::from_value(
            json!({"id":"cpu-meter", "generation":"test", "revision":"3","library_revision":"8"}),
        )
        .unwrap()
    }

    #[test]
    fn changed_command_revision_blocks_save_before_pause() {
        let dir = std::env::temp_dir().join(format!("ug-v5-guard-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let listener = UnixListener::bind(dir.join("control.sock")).unwrap();
        let doc: SetupDocument = serde_json::from_value(json!({
            "schema_version":5,"id":"disk","name":"Disk","layers":[],
            "signals":[{"id":"used","source":"command","name":"Disk","unit":"%",
                "connection_id":"local","field_id":"used","min_milli":0,"max_milli":100000}]
        }))
        .unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&request).unwrap()["action"],
                "studio-info"
            );
            let reply = json!({"ok":true,"status":{"schema_version":1,"mode":"setup","state":"active","brightness":255},
                "studio":{"generation":"test","setup_versions":[1,2,3,4,5],"features":["studio-save","studio-pause"],
                "active_setup":{"id":"cpu-meter","name":"CPU meter","revision":3},"library_revision":8,"command_revision":2}});
            writeln!(stream, "{reply}").unwrap();
        });
        let err = save(
            &dir,
            origin(),
            SaveMode::Create,
            doc,
            true,
            None,
            Some("1".into()),
        )
        .unwrap_err();
        assert!(err.contains("Command sources changed"), "{err}");
        server.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn threshold_requires_both_schema_and_feature_even_on_a_scale_capable_engine() {
        let mut info: control::StudioInfo = serde_json::from_value(json!({
            "generation":"test","setup_versions":[1,2,3,4,5,6],
            "features":[control::COLOR_SCALE_FEATURE,control::THRESHOLD_FEATURE],
            "library_revision":1
        }))
        .unwrap();
        assert!(check_visualization_support(&info, 6).is_ok());
        assert!(check_visualization_support(&info, 7).is_err());
        info.setup_versions.push(7);
        assert!(check_visualization_support(&info, 7).is_ok());
        assert!(check_visualization_support(&info, 8).is_err());
        info.setup_versions.push(8);
        assert!(check_visualization_support(&info, 8).is_err());
        info.features.push(control::SIGNAL_PULSE_FEATURE.into());
        assert!(check_visualization_support(&info, 8).is_ok());
        info.setup_versions.pop();
        assert!(check_visualization_support(&info, 8).is_err());
        info.features.truncate(1);
        assert!(check_visualization_support(&info, 7).is_err());
    }

    #[test]
    fn scale_feature_and_version_are_required_before_pause_or_resume() {
        let dir = std::env::temp_dir().join(format!("ug-v6-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let listener = UnixListener::bind(dir.join("control.sock")).unwrap();
        let doc: SetupDocument =
            serde_json::from_str(include_str!("../../../examples/temperature-wash.json")).unwrap();
        let server = std::thread::spawn(move || {
            for version in [6, 6, 5, 5] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = String::new();
                BufReader::new(&stream).read_line(&mut request).unwrap();
                assert_eq!(
                    serde_json::from_str::<serde_json::Value>(&request).unwrap()["action"],
                    "studio-info"
                );
                let mut features = vec![
                    "studio-save",
                    "studio-pause",
                    "studio-resume",
                    control::api::ACTIVATION,
                ];
                if version == 5 {
                    features.push(control::COLOR_SCALE_FEATURE);
                }
                let reply = json!({"ok":true,"status":{"schema_version":1,"mode":"setup","state":"active","brightness":255},
                    "studio":{"generation":"test","setup_versions":[1,2,3,4,version],"features":features,
                    "active_setup":{"id":"cpu-meter","name":"CPU meter","revision":3},"library_revision":8}});
                writeln!(stream, "{reply}").unwrap();
            }
        });
        for _ in 0..2 {
            let err = save(
                &dir,
                origin(),
                SaveMode::Create,
                doc.clone(),
                true,
                Some("0".into()),
                None,
            )
            .unwrap_err();
            assert!(err.contains("color scales"), "{err}");
            let err = resume(&dir, origin().guard().unwrap(), &doc).unwrap_err();
            assert!(err.contains("color scales"), "{err}");
        }
        server.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn v9_and_v10_check_each_capability_before_pause_and_resume() {
        let dir = std::env::temp_dir().join(format!("ug-v9-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let listener = UnixListener::bind(dir.join("control.sock")).unwrap();
        let doc: SetupDocument =
            serde_json::from_str(include_str!("../../../examples/battery-context.json")).unwrap();
        let grouped: SetupDocument = serde_json::from_str(include_str!(
            "../../../docs/phase-12/battery-status.v10.json"
        ))
        .unwrap();
        let cases = [
            (9, control::SIGNAL_CONDITIONS_FEATURE, "layer conditions"),
            (9, control::SIGNAL_PULSE_FEATURE, "signal pulses"),
            (9, control::COLOR_SCALE_FEATURE, "color scales"),
            (9, "v9", "layer conditions"),
            (10, "v10", "layer groups"),
            (10, control::LAYER_GROUPS_FEATURE, "layer groups"),
            (10, control::SIGNAL_CONDITIONS_FEATURE, "layer conditions"),
            (10, control::SIGNAL_PULSE_FEATURE, "signal pulses"),
            (10, control::COLOR_SCALE_FEATURE, "color scales"),
        ];
        let server = std::thread::spawn(move || {
            for (version, missing, _) in cases {
                for _ in 0..2 {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut request = String::new();
                    BufReader::new(&stream).read_line(&mut request).unwrap();
                    assert_eq!(
                        serde_json::from_str::<serde_json::Value>(&request).unwrap()["action"],
                        "studio-info"
                    );
                    let mut features = vec![
                        "studio-save",
                        "studio-pause",
                        "studio-resume",
                        control::SAMPLES_FEATURE,
                        control::LAYER_GROUPS_FEATURE,
                        control::SIGNAL_CONDITIONS_FEATURE,
                        control::SIGNAL_PULSE_FEATURE,
                        control::COLOR_SCALE_FEATURE,
                    ];
                    features.retain(|feature| *feature != missing);
                    let max = if matches!(missing, "v9" | "v10") {
                        version - 1
                    } else {
                        version
                    };
                    let versions: Vec<_> = (1..=max).collect();
                    let reply = json!({"ok":true,"status":{"schema_version":1,"mode":"setup","state":"active","brightness":255},
                        "studio":{"generation":"test","setup_versions":versions,"features":features,
                        "supported_metrics":["battery.level","battery.charging"],
                        "active_setup":{"id":"cpu-meter","name":"CPU meter","revision":3},"library_revision":8}});
                    writeln!(stream, "{reply}").unwrap();
                }
            }
        });
        for (version, _, reason) in cases {
            let doc = if version == 10 { &grouped } else { &doc };
            let err = save(
                &dir,
                origin(),
                SaveMode::Create,
                doc.clone(),
                true,
                None,
                None,
            )
            .unwrap_err();
            assert!(err.contains(reason), "{err}");
            let err = resume(&dir, origin().guard().unwrap(), doc).unwrap_err();
            assert!(err.contains(reason), "{err}");
        }
        server.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn older_engine_is_rejected_before_requesting_a_pause_for_v3() {
        let dir = std::env::temp_dir().join(format!("ug-v3-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let listener = UnixListener::bind(dir.join("control.sock")).unwrap();
        let doc: SetupDocument =
            serde_json::from_str(include_str!("../../../examples/system-dashboard.json")).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&request).unwrap()["action"],
                "studio-info"
            );
            let reply = json!({"ok":true,"status":{"schema_version":1,"mode":"setup","state":"active","brightness":255},
                "studio":{"generation":"test","setup_versions":[1,2],"features":["studio-save","studio-pause"],
                "active_setup":{"id":"cpu-meter","name":"CPU meter","revision":3},"library_revision":8}});
            writeln!(stream, "{reply}").unwrap();
        });
        let error = save(&dir, origin(), SaveMode::Create, doc, true, None, None).unwrap_err();
        assert!(error.contains("Update the engine"), "{error}");
        server.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn lost_save_reply_is_reconciled_by_reading_without_repeating_the_write() {
        let dir = std::env::temp_dir().join(format!("ug-ack-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let listener = UnixListener::bind(dir.join("control.sock")).unwrap();
        let mut doc: SetupDocument =
            serde_json::from_str(include_str!("../../../examples/cpu-meter.json")).unwrap();
        doc.revision = 3;
        let mut acknowledged = doc.clone();
        acknowledged.revision += 1;
        let server = std::thread::spawn(move || {
            let mut committed = false;
            for action in [
                "studio-info",
                "studio-save",
                "studio-info",
                "setup-show",
                "studio-info",
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = String::new();
                BufReader::new(&stream).read_line(&mut request).unwrap();
                assert_eq!(
                    serde_json::from_str::<serde_json::Value>(&request).unwrap()["action"],
                    action
                );
                if action == "studio-save" {
                    committed = true;
                    continue;
                }
                let reply = json!({"ok":true,"status":{"schema_version":1,"mode":"setup","state":"paused","brightness":255},
                    "studio":{"generation":"test","setup_versions":[1,2],"features":["studio-save","studio-sample"],
                    "active_setup":{"id":"cpu-meter","name":"CPU meter","revision":if committed {4} else {3}},"library_revision":if committed {9} else {8}},
                    "setup":{"document":acknowledged,"revision":4}});
                writeln!(stream, "{reply}").unwrap();
            }
        });
        let (ack, saved) = save(&dir, origin(), SaveMode::Active, doc, false, None, None).unwrap();
        assert_eq!(saved.revision, 4);
        assert_eq!(ack.guard().unwrap().library_revision, 9);
        server.join().unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
