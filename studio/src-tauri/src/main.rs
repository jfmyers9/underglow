mod api;
mod command;
mod draft;
mod operations;
mod preview;
mod smoke;
use smoke::SmokeTest;

use serde::Serialize;
use underglow::control::{self, ControlError, Discovery};
use underglow::setup::Metric;

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum Connection {
    Connected {
        state: String,
        brightness: u8,
        has_error: bool,
        mode: String,
        protocol: u32,
        studio: Option<Box<Details>>,
    },
    Offline,
    Incompatible,
    Failed,
}

#[derive(Serialize)]
struct Details {
    weather_wait: Option<control::WeatherWait>,
    live_metrics: Vec<Metric>,
    batch: bool,
    command_builder: bool,
    command_activation: bool,
    command_fixtures: bool,
    api_sources: bool,
    api_readings: bool,
    api_activation: bool,
    api_fixtures: bool,
    color_scale: bool,
    threshold_indicator: bool,
    signal_pulse: bool,
    signal_conditions: bool,
    layer_groups: bool,
    visualizations: bool,
    gradient_meter: bool,
    can_save: bool,
    can_resume: bool,
    generation: String,
    setup_versions: Vec<u32>,
    library_revision: String,
    command_revision: Option<String>,
    active_setup: Option<Setup>,
}

#[derive(Serialize)]
struct Setup {
    id: String,
    name: String,
    revision: String,
}

impl From<Result<Discovery, ControlError>> for Connection {
    fn from(result: Result<Discovery, ControlError>) -> Self {
        match result {
            Ok(Discovery { status, studio }) => Self::Connected {
                state: status.state,
                brightness: status.brightness,
                has_error: status.last_error.is_some(),
                mode: status.mode,
                protocol: status.schema_version,
                studio: studio.map(|info| {
                    Box::new(Details {
                        api_activation: info.features.iter().any(|f| f == control::api::ACTIVATION),
                        api_readings: info.features.iter().any(|f| f == control::api::READINGS),
                        command_activation: [
                            control::command::FEATURE,
                            control::command::ACTIVATION,
                            control::command::READINGS,
                        ]
                        .iter()
                        .all(|feature| info.features.iter().any(|f| f == feature)),
                        command_fixtures: info
                            .features
                            .iter()
                            .any(|f| f == control::command::FIXTURES),
                        command_builder: info
                            .features
                            .iter()
                            .any(|f| f == control::command::BUILDER),
                        api_sources: info.features.iter().any(|f| f == control::api::FEATURE),
                        api_fixtures: info.features.iter().any(|f| f == control::api::FIXTURES),
                        color_scale: info.supports_color_scale(),
                        threshold_indicator: info.supports_threshold(),
                        signal_pulse: info.supports_signal_pulse(),
                        signal_conditions: info.supports_signal_conditions(),
                        layer_groups: info.supports_layer_groups(),
                        visualizations: info.supports_layer_groups()
                            && info
                                .features
                                .iter()
                                .any(|f| f == control::visualizations::FEATURE),
                        gradient_meter: info.features.iter().any(|f| f == "gradient-meter"),
                        can_save: info.features.iter().any(|f| f == "studio-save"),
                        can_resume: info.features.iter().any(|f| f == "studio-resume"),
                        live_metrics: info.live_metrics(),
                        batch: info.features.iter().any(|f| f == control::SAMPLES_FEATURE),
                        weather_wait: info.weather_wait,
                        generation: info.generation,
                        setup_versions: info.setup_versions,
                        library_revision: info.library_revision.to_string(),
                        command_revision: info.command_revision.map(|n| n.to_string()),
                        active_setup: info.active_setup.map(|setup| Setup {
                            id: setup.id,
                            name: setup.name,
                            revision: setup.revision.to_string(),
                        }),
                    })
                }),
            },
            Err(ControlError::Unavailable(_)) => Self::Offline,
            Err(ControlError::Incompatible) => Self::Incompatible,
            Err(_) => Self::Failed,
        }
    }
}

// The window cannot choose a path or send an arbitrary engine command.
#[tauri::command]
async fn engine_status() -> Connection {
    tauri::async_runtime::spawn_blocking(|| match control::state_dir() {
        Ok(dir) => control::discover(&dir).into(),
        Err(_) => Connection::Failed,
    })
    .await
    .unwrap_or(Connection::Failed)
}

// Only bounded system keys and saved field identities cross into the engine.
#[tauri::command]
async fn live_samples(
    smoke: tauri::State<'_, SmokeTest>,
    editor: tauri::State<'_, std::sync::Mutex<preview::Editor>>,
    generation: String,
    fields: Vec<control::command::Key>,
    observe_commands: bool,
    metrics: Vec<Metric>,
    legacy: bool,
) -> Result<control::SampleBatch, ()> {
    if fields.is_empty() {
        control::requested_metrics(&metrics).map_err(|_| ())?;
    } else {
        control::command::validate_keys(&metrics, &fields).map_err(|_| ())?;
        if legacy || !editor.lock().map_err(|_| ())?.accepts(&fields) {
            return Err(());
        }
    }
    let start = std::time::Instant::now();
    let mut batch = tauri::async_runtime::spawn_blocking(move || {
        let dir = control::state_dir().map_err(|_| ())?;
        if fields
            .iter()
            .any(|k| k.provider == underglow::meter::FieldProvider::Command)
        {
            control::command::studio_readings(
                &dir,
                &generation,
                &metrics,
                &fields,
                observe_commands,
            )
            .map_err(|_| ())
        } else if !fields.is_empty() {
            // Keep API-only drafts compatible with v1 engines.
            let keys: Vec<_> = fields.iter().map(control::command::Key::field).collect();
            control::api::readings(&dir, &generation, &metrics, &keys).map_err(|_| ())
        } else if legacy {
            if metrics != [Metric::CpuUsage] {
                return Err(());
            }
            control::cpu_sample(&dir)
                .map(control::SampleBatch::from_cpu)
                .map_err(|_| ())
        } else {
            control::studio_samples(&dir, &metrics).map_err(|_| ())
        }
    })
    .await
    .map_err(|_| ())??;
    batch.advance(start.elapsed());
    smoke.sample(&mut batch)?;
    editor.lock().map_err(|_| ())?.cache(&batch);
    Ok(batch)
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    let smoke = args.next().is_some_and(|arg| arg == "--smoke-test");
    let mode = args.next();
    let is_mode = |name: &str| smoke && mode.as_deref().is_some_and(|arg| arg == name);
    let dashboard_flow = is_mode("dashboard-flow") || is_mode("dashboard-pause");
    if smoke {
        let has = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
        let allowed = if dashboard_flow {
            cfg!(feature = "fixture-smoke")
                && std::env::var_os("WOOTING_DEV_SIMULATION").is_none()
                && has("WOOTING_RGB_SDK_PATH")
                && has("WOOTING_ANALOG_SDK_PATH")
                && has("UNDERGLOW_TEST_RGB_LOG")
        } else {
            std::env::var("WOOTING_DEV_SIMULATION").as_deref() == Ok("1")
        };
        if !has("WOOTING_STATE_DIR") || !allowed {
            eprintln!("Smoke testing requires isolated state and simulation or a fixture package.");
            std::process::exit(2);
        }
    }
    let command_smoke = is_mode("command");
    let api_smoke = is_mode("api");
    let scale_smoke = is_mode("scale");
    let groups_smoke = is_mode("groups");
    let conditions_smoke = is_mode("conditions");
    let wash_smoke = is_mode("wash");
    let pause_only = is_mode("dashboard-pause");
    tauri::Builder::default()
        .on_page_load(move |view, load| {
            if view.label() != "main"
                || !matches!(load.event(), tauri::webview::PageLoadEvent::Finished)
            {
                return;
            }
            if smoke {
                // A fully occluded WebKit view pauses live samples and frame requests.
                #[cfg(target_os = "macos")]
                if groups_smoke || conditions_smoke {
                    let _ = view.window().set_always_on_top(true);
                }
                let _ = view.window().show();
                let _ = view.window().set_focus();
                // Hidden WebKit windows can suspend JS timers entirely.
                // Diagnose that condition without bypassing visibility checks.
                let probe = view.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(8));
                    let _ = probe.eval(r#"if (document.hidden) {
                        window.__TAURI_INTERNALS__.invoke("smoke_presented",{keys:["simulator window hidden"]});
                    }"#);
                });
            }
            if api_smoke || command_smoke || scale_smoke || conditions_smoke || groups_smoke || wash_smoke {
                view.window()
                    .set_size(tauri::LogicalSize::new(600., 525.))
                    .expect("test compact layout");
                view.eval(if command_smoke {
                    include_str!("../../tests/command-smoke.js")
                } else if groups_smoke {
                    include_str!("../../tests/groups-smoke.js")
                } else if conditions_smoke {
                    include_str!("../../tests/conditions-smoke.js")
                } else if scale_smoke {
                    include_str!("../../tests/scale-smoke.js")
                } else if wash_smoke {
                    include_str!("../../tests/wash-smoke.js")
                } else {
                    include_str!("../../tests/api-smoke.js")
                })
                .expect("load simulation check");
            }
            if dashboard_flow {
                let script = include_str!("../../tests/dashboard-smoke.js");
                view.eval(format!("({script})({pause_only});"))
                    .expect("load dashboard flow check");
            }
        })
        .manage(if !smoke {
            SmokeTest::Off
        } else if command_smoke {
            SmokeTest::Command(Default::default())
        } else if api_smoke {
            SmokeTest::Api
        } else if groups_smoke {
            SmokeTest::Groups
        } else if conditions_smoke {
            SmokeTest::Conditions
        } else if scale_smoke {
            SmokeTest::Scale
        } else if wash_smoke {
            SmokeTest::Wash
        } else if is_mode("wash-rgb") {
            SmokeTest::WashRgb(Default::default())
        } else if dashboard_flow {
            SmokeTest::DashboardFlow
        } else if is_mode("weather") {
            SmokeTest::Weather(Default::default())
        } else if is_mode("dashboard") {
            SmokeTest::Dashboard(Default::default())
        } else {
            SmokeTest::Live
        })
        .manage(std::sync::Mutex::new(
            preview::Editor::new().expect("initialize editor"),
        ))
        .manage(api::Tests::default())
        .manage(command::Tests::default())
        .on_window_event(|window, event| {
            use tauri::Manager;
            if matches!(event, tauri::WindowEvent::Destroyed) && window.label() == "main" {
                window.state::<command::Tests>().close();
            }
        })
        .invoke_handler(tauri::generate_handler![
            command::command_pick,
            command::command_list,
            command::command_details,
            command::command_example,
            command::command_test,
            command::command_result,
            command::command_cancel,
            command::command_save,
            command::command_allow,
            command::command_stop,
            command::command_read,
            command::command_delete,
            api::api_list,
            api::api_details,
            api::api_test_start,
            api::api_test_result,
            api::api_test_cancel,
            api::api_save,
            api::api_enable,
            api::api_disable,
            api::api_configure,
            api::api_delete,
            engine_status,
            live_samples,
            smoke::smoke_presented,
            preview::presets::visualizations,
            preview::presets::insert_visualization,
            preview::open_editor,
            preview::edit_draft,
            preview::load_active,
            operations::list_setups,
            operations::start_engine,
            preview::save_setup,
            preview::resume_lighting,
            preview::pause_lighting,
            preview::preview_frame
        ])
        .run(tauri::generate_context!())
        .expect("run Underglow Studio");
}

#[cfg(test)]
mod tests {
    use super::*;
    use control::{ActiveSetup, LightingStatus, StudioInfo};

    #[test]
    fn revisions_reach_javascript_without_precision_loss() {
        let discovery = Discovery {
            status: LightingStatus {
                schema_version: 1,
                state: "paused".into(),
                mode: "setup".into(),
                brightness: 120,
                last_error: None,
            },
            studio: Some(StudioInfo {
                weather_wait: None,
                generation: "test".into(),
                features: vec![],
                setup_versions: vec![1],
                command_revision: Some(u64::MAX - 2),
                supported_metrics: vec![],
                library_revision: u64::MAX,
                active_setup: Some(ActiveSetup {
                    id: "setup".into(),
                    name: "Studio".into(),
                    revision: u64::MAX - 1,
                }),
            }),
        };
        let Connection::Connected {
            studio: Some(info), ..
        } = Connection::from(Ok(discovery))
        else {
            panic!("expected connection details");
        };
        assert_eq!(
            info.command_revision.as_deref(),
            Some("18446744073709551613")
        );
        assert_eq!(info.library_revision, "18446744073709551615");
        assert_eq!(info.active_setup.unwrap().revision, "18446744073709551614");
    }

    #[test]
    fn offline_incompatible_and_invalid_have_distinct_states() {
        let absent = ControlError::Unavailable(std::io::ErrorKind::NotFound.into());
        assert!(matches!(Connection::from(Err(absent)), Connection::Offline));
        assert!(matches!(
            Connection::from(Err(ControlError::Incompatible)),
            Connection::Incompatible
        ));
        assert!(matches!(
            Connection::from(Err(ControlError::Invalid)),
            Connection::Failed
        ));
    }
}
