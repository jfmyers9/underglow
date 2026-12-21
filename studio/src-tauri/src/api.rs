//! The host keeps the engine ticket private. The WebView supplies form data
//! and selected row indices, never a response, API permission or arbitrary IPC.
use std::sync::{Arc, Mutex};
use underglow::control::{
    self, Action,
    api::{Command, Form, Guard, Reply, Session, Ticket},
};

#[derive(Clone, Default)]
pub struct Tests(Arc<Mutex<Option<(String, Ticket)>>>);
type State<'a> = tauri::State<'a, Tests>;
type Result<T> = std::result::Result<T, String>;

fn send(generation: String, command: Command) -> Result<Reply> {
    let dir = control::state_dir().map_err(|_| "Engine state unavailable.")?;
    let mut reply = control::request(
        &dir,
        Action::Api {
            generation,
            command: Box::new(command),
        },
    )
    .map_err(|_| "Could not confirm the request. Refresh Sources before retrying.")?;
    if reply["ok"] != true {
        return Err(reply["error"]
            .as_str()
            .unwrap_or("Update the engine to use API sources.")
            .into());
    }
    serde_json::from_value(reply["api"].take())
        .map_err(|_| "The engine returned an incompatible source response.".into())
}
async fn request(generation: String, command: Command) -> Result<Reply> {
    tauri::async_runtime::spawn_blocking(move || send(generation, command))
        .await
        .map_err(|_| "API request interrupted.")?
}

#[tauri::command]
pub async fn api_list(generation: String) -> Result<Reply> {
    request(generation, Command::List).await
}

#[tauri::command]
pub async fn api_details(generation: String, id: String) -> Result<Reply> {
    request(generation, Command::Details { id }).await
}

#[tauri::command]
pub async fn api_test_start(
    tests: State<'_>,
    generation: String,
    session: Session,
    form: Form,
    host: String,
) -> Result<()> {
    let state = tests.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut held = state
            .0
            .lock()
            .map_err(|_| "Cannot access the test session.")?;
        if let Some((old, ticket)) = held.take() {
            let _ = send(old, Command::TestCancel { ticket });
        }
        let Reply::Started { ticket } = send(
            generation.clone(),
            Command::TestStart {
                session: session.clone(),
                form,
                host,
            },
        )?
        else {
            return Err("Could not start the test.".into());
        };
        if ticket.session != session {
            return Err("Test session changed.".into());
        }
        *held = Some((generation, ticket));
        Ok(())
    })
    .await
    .map_err(|_| "Test interrupted.")?
}

impl Tests {
    fn ticket(&self, generation: &str, session: &Session, remove: bool) -> Result<Ticket> {
        let mut held = self
            .0
            .lock()
            .map_err(|_| "Cannot access the test session.")?;
        let ticket = held
            .as_ref()
            .filter(|(g, t)| g == generation && &t.session == session)
            .map(|(_, t)| t.clone())
            .ok_or("Please test this connection again.")?;
        if remove {
            held.take();
        }
        Ok(ticket)
    }
}
#[tauri::command]
pub async fn api_test_result(
    tests: State<'_>,
    generation: String,
    session: Session,
    page: usize,
) -> Result<Reply> {
    let ticket = tests.ticket(&generation, &session, false)?;
    request(generation, Command::TestResult { ticket, page }).await
}
#[tauri::command]
pub async fn api_test_cancel(
    tests: State<'_>,
    generation: String,
    session: Session,
) -> Result<Reply> {
    let ticket = tests.ticket(&generation, &session, true)?;
    request(generation, Command::TestCancel { ticket }).await
}
#[tauri::command]
pub async fn api_save(
    tests: State<'_>,
    generation: String,
    session: Session,
    store_revision: String,
    selected: Vec<usize>,
) -> Result<Reply> {
    let ticket = tests.ticket(&generation, &session, false)?;
    request(
        generation,
        Command::Save {
            ticket,
            store_revision,
            selected,
        },
    )
    .await
}
#[tauri::command]
pub async fn api_enable(generation: String, guard: Guard, host: String) -> Result<Reply> {
    request(generation, Command::Enable { guard, host }).await
}
#[tauri::command]
pub async fn api_disable(generation: String, guard: Guard) -> Result<Reply> {
    request(generation, Command::Disable { guard }).await
}
#[tauri::command]
pub async fn api_delete(generation: String, guard: Guard, store_revision: String) -> Result<Reply> {
    request(
        generation,
        Command::Delete {
            guard,
            store_revision,
        },
    )
    .await
}

#[tauri::command]
pub async fn api_configure(
    generation: String,
    guard: Guard,
    name: String,
    interval_seconds: u64,
) -> Result<Reply> {
    request(
        generation,
        Command::Configure {
            guard,
            name,
            interval_seconds,
        },
    )
    .await
}
