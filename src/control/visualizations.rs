//! The catalog is independent of the setup library and lighting state.
use crate::visualizations::Item;
use serde::{Deserialize, Serialize};

pub const FEATURE: &str = "studio-visualization-presets-v1";

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Operation {
    List,
    Get {
        id: String,
    },
    Create {
        revision: u64,
        item: Box<Item>,
    },
    Rename {
        revision: u64,
        id: String,
        name: String,
    },
    Delete {
        revision: u64,
        id: String,
        confirmed: bool,
    },
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Summary {
    pub id: String,
    pub name: String,
    pub layers: usize,
    pub inputs: usize,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Reply {
    pub revision: u64,
    pub items: Vec<Summary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<Item>,
}
