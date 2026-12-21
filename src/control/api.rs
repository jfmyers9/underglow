//! Public-only source operations. No method, headers, credentials, arbitrary
//! file paths, producer commands or caller-provided response data cross IPC.
use serde::{Deserialize, Serialize};

pub const FEATURE: &str = "api-sources-v1";
pub const FIXTURES: &str = "api-source-fixtures-v1";
pub const PAGE: usize = 100;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Form {
    pub name: String,
    pub endpoint: String,
    pub query: Vec<(String, String)>,
    pub interval_seconds: u64,
    pub weather: bool,
}
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Segment {
    Key { key: String },
    Index { index: usize },
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Session {
    pub editor: String,
    pub revision: u32,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ticket {
    pub session: Session,
    pub job: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Guard {
    pub id: String,
    pub revision: String,
    pub library_revision: String,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Command {
    List,
    Details {
        id: String,
    },
    TestStart {
        session: Session,
        form: Form,
        host: String,
    },
    TestResult {
        ticket: Ticket,
        page: usize,
    },
    TestCancel {
        ticket: Ticket,
    },
    Save {
        ticket: Ticket,
        store_revision: String,
        selected: Vec<usize>,
    },
    Enable {
        guard: Guard,
        host: String,
    },
    Disable {
        guard: Guard,
    },
    Delete {
        guard: Guard,
        store_revision: String,
    },
}

#[derive(Serialize, Deserialize)]
pub struct Summary {
    pub id: String,
    pub name: String,
    pub host: String,
    pub revision: String,
    pub interval_seconds: u64,
    pub enabled: bool,
    pub field_count: usize,
    pub weather: bool,
    pub references: Vec<String>,
}
#[derive(Serialize, Deserialize)]
pub struct SavedField {
    pub id: String,
    pub path: Vec<Segment>,
    pub unit: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Node {
    pub path: Vec<Segment>,
    pub kind: String,
    pub milli: Option<i64>,
    pub rounded: bool,
    pub selectable: bool,
    pub unit: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Reply {
    List {
        sources: Vec<Summary>,
        store_revision: String,
        library_revision: String,
        saved: Option<String>,
    },
    Details {
        form: Form,
        fields: Vec<SavedField>,
        revision: String,
    },
    Started {
        ticket: Ticket,
    },
    Pending,
    Cancelled,
    Page {
        nodes: Vec<Node>,
        more: bool,
        truncated: bool,
        elapsed_ms: u64,
    },
}
