//! Only the native host can exchange an engine review ticket for execution.
//! A webview request can present a review, never accept it.
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use underglow::control::{
    self, Action,
    command::{Builder, Form, Operation, Purpose},
};

type Result<T> = std::result::Result<T, String>;
type State<'a> = tauri::State<'a, Tests>;
#[derive(Default, Clone)]
pub struct Tests(Arc<Mutex<Option<Test>>>);
struct Test {
    generation: String,
    session: String,
    job: Option<String>,
}
impl Tests {
    fn current(&self, g: &str, s: &str) -> Result<Option<String>> {
        self.0
            .lock()
            .map_err(|_| "Test interrupted")?
            .as_ref()
            .filter(|t| t.generation == g && t.session == s)
            .map(|t| t.job.clone())
            .ok_or_else(|| "Test cancelled or expired.".into())
    }
    fn job(&self, g: &str, s: &str) -> Result<String> {
        self.current(g, s)?
            .ok_or_else(|| "Test not started.".into())
    }
}
fn send(generation: &str, command: Operation) -> Result<Value> {
    let dir = control::state_dir().map_err(|_| "Engine unavailable.")?;
    let mut reply = control::request(
        &dir,
        Action::CommandSources {
            generation: generation.into(),
            command,
        },
    )
    .map_err(|_| "Request interrupted. Refresh Sources to check its status.")?;
    if reply["ok"] != true {
        return Err(reply["error"]
            .as_str()
            .unwrap_or("Update the engine to manage commands.")
            .into());
    }
    Ok(reply["command"].take())
}
fn build(request: Builder) -> Operation {
    Operation::Build {
        request: Box::new(request),
    }
}
async fn task(f: impl FnOnce() -> Result<Value> + Send + 'static) -> Result<Value> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|_| "Command request interrupted.")?
}
async fn request(generation: String, op: Operation) -> Result<Value> {
    task(move || send(&generation, op)).await
}

fn string(v: &Value, k: &str) -> Result<String> {
    v[k].as_str()
        .map(str::to_owned)
        .ok_or_else(|| "Invalid review response.".into())
}
fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        if c == ' ' {
            out.push(' ')
        } else {
            out.extend(c.escape_default())
        }
    }
    out.push('"');
    out
}
fn review_text(review: &Value, purpose: Purpose) -> Result<String> {
    if review["purpose"] != json!(purpose) || review["environment"] != "minimal-c-v1" {
        return Err("Unexpected review. Reopen Sources.".into());
    }
    let mut lines = vec![];
    if review["fixture"] == true {
        lines.push("Example data only. No program will run.".into())
    } else {
        lines.push(
            "This program runs as you. It can read or change files and access the network.".into(),
        );
    }
    lines.push(format!("Program  {}", quoted(&string(review, "program")?)));
    for (n, arg) in review["args"]
        .as_array()
        .ok_or("Missing arguments")?
        .iter()
        .enumerate()
    {
        lines.push(format!(
            "Argument {}  {}",
            n + 1,
            quoted(arg.as_str().ok_or("Invalid argument")?)
        ));
    }
    lines.push(format!(
        "Folder  {}",
        quoted(&string(review, "working_dir")?)
    ));
    if let Some(mount) = review["mount"].as_str() {
        lines.push(format!("Mount  {}", quoted(mount)));
    }
    lines.push("Only PATH=/usr/bin:/bin, LANG=C and LC_ALL=C are set.".into());
    let output = match serde_json::from_value::<control::command::Format>(review["format"].clone())
        .map_err(|_| "Unknown reader")?
    {
        control::command::Format::Disk => "Disk usage".into(),
        control::command::Format::Lines { header } => if header {
            "Nonblank lines after header"
        } else {
            "Nonblank lines"
        }
        .into(),
        control::command::Format::Number { suffix } => {
            format!("Number with suffix {}", quoted(&suffix))
        }
        control::command::Format::Table {
            tabs,
            header,
            keyed,
        } => format!(
            "Table, {}, {}, {}",
            if tabs { "tabs" } else { "whitespace" },
            if header { "header" } else { "no header" },
            if keyed {
                "first-column keys"
            } else {
                "row positions"
            }
        ),
        control::command::Format::Json => "Numeric JSON fields".into(),
    };
    lines.push(format!(
        "Output  {output}   ·   Timeout {} s",
        review["timeout_seconds"]
    ));
    if purpose == Purpose::Live {
        lines.push(format!(
            "Every {} s while requested by a preview or active keyboard. Lighting can keep this program running after Studio closes. Approval ends when the engine stops.",
            review["interval_seconds"]
        ));
        for field in review["fields"].as_array().ok_or("Missing fields")? {
            lines.push(format!("Field  {}", quoted(&string(field, "selector")?)))
        }
        if let Some(refs) = review["references"].as_array().filter(|r| !r.is_empty()) {
            lines.push(format!(
                "Saved setups  {}",
                refs.iter()
                    .filter_map(Value::as_str)
                    .map(quoted)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    } else {
        lines.push(format!(
            "One run only. Proposed live interval {} s.",
            review["interval_seconds"]
        ));
    }
    Ok(lines.join("\n"))
}

#[cfg(target_os = "macos")]
fn prompt(action: &str, body: &str) -> bool {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSAlert;
    use objc2_foundation::NSString;
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(&format!("{action}?")));
    alert.setInformativeText(&NSString::from_str(body));
    let _ = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    let _ = alert.addButtonWithTitle(&NSString::from_str(action));
    alert.runModal() == 1001
}
#[cfg(target_os = "linux")]
fn prompt(action: &str, body: &str) -> bool {
    use gtk::{ButtonsType, DialogFlags, MessageDialog, MessageType, ResponseType, prelude::*};
    let dialog = MessageDialog::new(
        None::<&gtk::Window>,
        DialogFlags::MODAL,
        MessageType::Warning,
        ButtonsType::None,
        &format!("{action}?"),
    );
    dialog.set_secondary_text(Some(body));
    dialog.add_button("Cancel", ResponseType::Cancel);
    dialog.add_button(action, ResponseType::Accept);
    dialog.set_default_response(ResponseType::Cancel);
    let ok = dialog.run() == ResponseType::Accept;
    dialog.close();
    ok
}

// Long invocations need more than one native panel. Preserve all characters,
// and only offer execution on the last page of the same frozen review.
fn pages(body: &str) -> Vec<String> {
    let mut pages = Vec::new();
    let mut current = String::new();
    let mut rows = 0;
    for line in body.split_inclusive('\n') {
        for chunk in line.chars().collect::<Vec<_>>().chunks(540) {
            let height = chunk.len().div_ceil(45);
            if rows + height > 15 {
                pages.push(std::mem::take(&mut current));
                rows = 0;
            }
            rows += height;
            current.extend(chunk);
        }
    }
    if !current.is_empty() {
        pages.push(current)
    }
    pages
}

fn confirm(app: &tauri::AppHandle, review: &Value, purpose: Purpose) -> Result<()> {
    let body = review_text(review, purpose)?;
    if review["fixture"] == true
        && std::env::var_os("WOOTING_DEV_SIMULATION").is_some()
        && std::env::args_os()
            .nth(1)
            .is_some_and(|a| a == "--smoke-test")
    {
        return Ok(());
    }
    let action = if purpose == Purpose::Test {
        "Run once"
    } else {
        "Allow live runs"
    };
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let parts = pages(&body);
        let accepted = !parts.is_empty()
            && parts.iter().enumerate().all(|(i, part)| {
                if parts.len() == 1 {
                    return prompt(action, part);
                }
                let label = if i + 1 == parts.len() {
                    action
                } else {
                    "Continue"
                };
                prompt(
                    label,
                    &format!("Review {} of {}\n\n{}", i + 1, parts.len(), part),
                )
            });
        let _ = tx.send(accepted);
    })
    .map_err(|_| "Cannot open review.")?;
    if rx.recv_timeout(Duration::from_secs(60)) != Ok(true) {
        return Err("Review cancelled or expired.".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn command_list(generation: String) -> Result<Value> {
    request(generation, Operation::List).await
}
#[tauri::command]
pub async fn command_details(generation: String, id: String) -> Result<Value> {
    request(generation, build(Builder::Details { connection_id: id })).await
}
#[tauri::command]
pub async fn command_example(generation: String, form: Form) -> Result<Value> {
    request(generation, build(Builder::Example { form })).await
}
#[tauri::command]
pub async fn command_test(
    app: tauri::AppHandle,
    tests: State<'_>,
    generation: String,
    session: String,
    form: Option<Form>,
    id: Option<String>,
    revision: String,
) -> Result<Value> {
    let tests = tests.inner().clone();
    task(move || {
        let old = tests
            .0
            .lock()
            .map_err(|_| "Test interrupted")?
            .replace(Test {
                generation: generation.clone(),
                session: session.clone(),
                job: None,
            });
        if let Some(Test {
            job: Some(job),
            generation: g,
            ..
        }) = old
        {
            let _ = send(&g, Operation::Cancel { job });
        }
        let review = match (form, id) {
            (Some(form), None) => {
                let start = send(&generation, build(Builder::Review { form, revision }))?;
                let token = string(&start, "token")?;
                loop {
                    let reply = send(
                        &generation,
                        build(Builder::Prepared {
                            token: token.clone(),
                        }),
                    )?;
                    if reply["state"] != "pending" {
                        break reply;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            (None, Some(connection_id)) => send(
                &generation,
                Operation::Review {
                    connection_id,
                    purpose: Purpose::Test,
                },
            )?,
            _ => return Err("Select a command.".into()),
        };
        tests.current(&generation, &session)?;
        confirm(&app, &review, Purpose::Test)?;
        let mut state = tests.0.lock().map_err(|_| "Test interrupted")?;
        let t = state
            .as_mut()
            .filter(|t| t.generation == generation && t.session == session)
            .ok_or("Test cancelled.")?;
        let result = send(
            &generation,
            Operation::Confirm {
                ticket: string(&review, "ticket")?,
            },
        )?;
        t.job = Some(string(&result, "job")?);
        Ok(json!({"state":"running"}))
    })
    .await
}
#[tauri::command]
pub async fn command_result(
    tests: State<'_>,
    generation: String,
    session: String,
) -> Result<Value> {
    let job = tests.job(&generation, &session)?;
    request(generation, Operation::Result { job }).await
}
#[tauri::command]
pub async fn command_cancel(
    tests: State<'_>,
    generation: String,
    session: String,
) -> Result<Value> {
    let job = {
        let mut state = tests.0.lock().map_err(|_| "Test interrupted")?;
        state
            .take_if(|t| t.session == session && t.generation == generation)
            .and_then(|t| t.job)
    };
    if let Some(job) = job {
        return request(generation, Operation::Cancel { job }).await;
    }
    Ok(Value::Null)
}
#[tauri::command]
pub async fn command_save(
    tests: State<'_>,
    generation: String,
    session: String,
    selected: Vec<usize>,
) -> Result<Value> {
    let job = tests.job(&generation, &session)?;
    let reply = request(generation.clone(), build(Builder::Save { job, selected })).await?;
    tests
        .0
        .lock()
        .map_err(|_| "Test interrupted")?
        .take_if(|t| t.session == session && t.generation == generation);
    Ok(reply)
}
#[tauri::command]
pub async fn command_allow(app: tauri::AppHandle, generation: String, id: String) -> Result<Value> {
    task(move || {
        let review = send(
            &generation,
            Operation::Review {
                connection_id: id,
                purpose: Purpose::Live,
            },
        )?;
        confirm(&app, &review, Purpose::Live)?;
        send(
            &generation,
            Operation::Confirm {
                ticket: string(&review, "ticket")?,
            },
        )
    })
    .await
}
#[tauri::command]
pub async fn command_stop(generation: String, id: String) -> Result<Value> {
    request(
        generation,
        Operation::Stop {
            connection_id: Some(id),
        },
    )
    .await
}
#[tauri::command]
pub async fn command_read(generation: String, id: String) -> Result<Value> {
    request(generation, Operation::Read { connection_id: id }).await
}
#[tauri::command]
pub async fn command_delete(
    generation: String,
    id: String,
    revision: String,
    library_revision: String,
) -> Result<Value> {
    request(
        generation,
        build(Builder::Delete {
            connection_id: id,
            revision,
            library_revision,
        }),
    )
    .await
}

#[cfg(target_os = "macos")]
fn pick(folder: bool) -> Option<String> {
    let panel = objc2_app_kit::NSOpenPanel::openPanel(objc2::MainThreadMarker::new()?);
    panel.setCanChooseDirectories(folder);
    panel.setCanChooseFiles(!folder);
    panel.setAllowsMultipleSelection(false);
    if panel.runModal() != 1 {
        return None;
    }
    Some(panel.URL()?.path()?.to_string())
}

#[cfg(target_os = "linux")]
fn pick(folder: bool) -> Option<String> {
    use gtk::{FileChooserAction, FileChooserDialog, ResponseType, prelude::*};
    let action = if folder {
        FileChooserAction::SelectFolder
    } else {
        FileChooserAction::Open
    };
    let dialog = FileChooserDialog::with_buttons(
        Some(if folder {
            "Choose folder"
        } else {
            "Choose program"
        }),
        None::<&gtk::Window>,
        action,
        &[
            ("Cancel", ResponseType::Cancel),
            ("Choose", ResponseType::Accept),
        ],
    );
    let path = if dialog.run() == ResponseType::Accept {
        dialog.filename()
    } else {
        None
    };
    dialog.close();
    path?.into_os_string().into_string().ok()
}

// The only path returned to Studio is the item selected by the user.
#[tauri::command]
pub fn command_pick(folder: bool) -> Option<String> {
    pick(folder)
}

impl Tests {
    pub fn close(&self) {
        let test = self.0.lock().ok().and_then(|mut t| t.take());
        if let Some(Test {
            job: Some(job),
            generation,
            ..
        }) = test
        {
            let _ = send(&generation, Operation::Cancel { job });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_pages_preserve_arguments_without_truncation() {
        let review = format!(
            "Program name\n{}\n{}",
            "argument\n".repeat(64),
            "a".repeat(4096)
        );
        assert!(pages(&review).len() > 1);
        assert_eq!(pages(&review).concat(), review);
    }

    #[test]
    fn review_keeps_literal_arguments_separate_and_never_shows_tickets() {
        let mut review = json!({"purpose":"test","ticket":"private-ticket","program":"/path with space/example","args":["one two","","$HOME","\u{202e}evil"],"working_dir":"/","environment":"minimal-c-v1","timeout_seconds":3,"interval_seconds":60,"format":{"kind":"number","suffix":"%"},"fields":[],"references":[]});
        let text = review_text(&review, Purpose::Test).unwrap();
        for word in [
            "Argument 1  \"one two\"",
            "Argument 2  \"\"",
            "Argument 3  \"$HOME\"",
            "\\u{202e}",
            "60 s",
            "3 s",
            "One run only",
        ] {
            assert!(text.contains(word), "{word}");
        }
        assert!(!text.contains("private-ticket"));
        assert!(review_text(&review, Purpose::Live).is_err());
        review["purpose"] = json!("live");
        assert!(
            review_text(&review, Purpose::Live)
                .unwrap()
                .contains("while requested")
        );
        review["environment"] = json!("inherit");
        assert!(review_text(&review, Purpose::Live).is_err());
    }
}
