//! Engine-owned public HTTPS sources. The webview never receives a network client.
mod fields;
mod live;
mod studio;
pub(crate) use live::{Live, authorization, required, revision};
pub(crate) use studio::{Builder, simulation};
mod harness;
mod scheduler;
mod store;
mod transport;

use fields::{Document, Path};
pub use harness::{Options, preview_color_scale, run};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const BODY_LIMIT: usize = 512 * 1024;
const DEADLINE: Duration = Duration::from_secs(10);
type Result<T> = std::result::Result<T, Error>;

/// Never embed request data, error pages, DNS details or transport errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
enum Error {
    #[error("Use a public HTTPS destination without credentials on port 443")]
    Destination,
    #[error("Invalid source definition or field selection")]
    Definition,
    #[error("API sources unavailable. Repair the private source store")]
    Store,
    #[error("The source or library changed. Review it again")]
    Conflict,
    #[error("Approve the current source settings before polling")]
    Disabled,
    #[error("API request timed out")]
    Timeout,
    #[error("Cannot reach the API securely")]
    Offline,
    #[error("HTTP {0}")]
    Http(u16, Option<Duration>),
    #[error("Expected a bounded, uncompressed JSON response")]
    Response,
    #[error("Invalid, ambiguous or oversized JSON")]
    Json,
    #[error("Weather observation time is invalid or stale")]
    WeatherTime,
    #[error("Please wait {0} seconds before contacting this source again")]
    Cooldown(u64),
    #[error("No HTTP worker is available")]
    Busy,
    #[error("This test expired or changed. Test the connection again.")]
    Expired,
    #[error("Remove this source from all setups before deleting it.")]
    Referenced,
    #[error("Simulation supports the weather and sensor examples only.")]
    Fixture,
    #[error("Request cancelled")]
    Cancelled,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    endpoint: String,
    #[serde(default)]
    query: Vec<(String, String)>,
    interval_seconds: u64,
    #[serde(default)]
    auth: Authentication,
    #[serde(default)]
    weather: bool,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Authentication {
    #[default]
    None,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    path: Path,
    #[serde(default)]
    unit: Option<Unit>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Unit {
    path: Path,
    expected: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Field {
    #[serde(default)]
    kind: FieldKind,
    field_id: String,
    selection: Selection,
}

#[cfg(test)]
mod tests;

#[derive(Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum FieldKind {
    #[default]
    Number,
}

// Use the same bounded parser, redaction and key/index paths as the API browser.
pub(crate) fn command_json(
    bytes: &[u8],
    selected: &[Path],
) -> Option<(Vec<underglow::control::api::Node>, bool)> {
    let doc = Document::parse(bytes).ok()?;
    if selected.is_empty() {
        let tree = doc.browser(false, 100);
        return Some((tree.nodes, tree.truncated));
    }
    let nodes = selected
        .iter()
        .map(|path| {
            let selection = Selection {
                path: path.clone(),
                unit: None,
            };
            selection.validate(false).ok()?;
            let sample = doc.sample(&selection, false);
            let milli = if let underglow::meter::FieldSample::Ready(value) = sample {
                Some(value.get())
            } else {
                None
            };
            Some(underglow::control::api::Node {
                path: path.clone(),
                unit: None,
                kind: "number".into(),
                rounded: false,
                milli,
                selectable: milli.is_some(),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some((nodes, false))
}

pub(crate) fn command_path(path: Path) -> bool {
    Selection { path, unit: None }.validate(false).is_ok()
}
