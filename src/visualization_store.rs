//! Read only on demand. An unusable catalog must never prevent engine startup.
use crate::source_store as store;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};
use underglow::{
    control::visualizations::{Operation, Reply, Summary},
    visualizations::{Item, MAX_BYTES, MAX_ITEMS},
};

const FILE: &str = "visualizations.json";
const RECOVER: &str = "Cannot safely read visualizations.json. Preserve the file and restore a valid private backup or update the engine. Your setups are unaffected.";
const CONFLICT: &str = "My visualizations changed. Refresh the list and review again.";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    schema_version: u32,
    revision: u64,
    items: Vec<Item>,
}

impl Catalog {
    fn load(dir: &Path) -> Result<Self, String> {
        let Some(bytes) = store::read_bounded(dir, FILE, MAX_BYTES).map_err(|_| RECOVER)? else {
            return Ok(Self {
                schema_version: 1,
                revision: 0,
                items: vec![],
            });
        };
        let catalog: Self = serde_json::from_slice(&bytes).map_err(|_| RECOVER)?;
        let mut ids = BTreeSet::new();
        if catalog.schema_version != 1
            || catalog.items.len() > MAX_ITEMS
            || catalog
                .items
                .iter()
                .any(|item| !ids.insert(&item.id) || item.validate().is_err())
        {
            return Err(RECOVER.into());
        }
        Ok(catalog)
    }
}

pub fn handle(dir: &Path, op: Operation) -> Result<Reply, String> {
    let expected = match &op {
        Operation::List | Operation::Get { .. } => None,
        Operation::Create { revision, .. }
        | Operation::Rename { revision, .. }
        | Operation::Delete { revision, .. } => Some(*revision),
    };
    let _guard = expected
        .map(|_| store::lock(dir))
        .transpose()
        .map_err(|_| "Visualization storage is unavailable or busy. Try again.")?;
    let mut catalog = Catalog::load(dir)?;
    if expected.is_some_and(|r| r != catalog.revision) {
        return Err(CONFLICT.into());
    }
    let mut item = None;
    match op {
        Operation::List => {}
        Operation::Get { id } => item = catalog.items.iter().find(|v| v.id == id).cloned(),
        Operation::Create { item: created, .. } => {
            if catalog.items.len() >= MAX_ITEMS {
                return Err(
                    "My visualizations is full (64 items). Delete a saved visualization first."
                        .into(),
                );
            }
            if catalog.items.iter().any(|v| v.id == created.id) {
                return Err(CONFLICT.into());
            }
            created.validate()?;
            catalog.items.push(*created);
        }
        Operation::Rename { id, name, .. } => {
            let v = catalog
                .items
                .iter_mut()
                .find(|v| v.id == id)
                .ok_or(CONFLICT)?;
            v.name = name;
            v.validate()?;
        }
        Operation::Delete { id, confirmed, .. } => {
            if !confirmed {
                return Err("Confirm deletion of this visualization.".into());
            }
            let i = catalog
                .items
                .iter()
                .position(|v| v.id == id)
                .ok_or(CONFLICT)?;
            catalog.items.remove(i);
        }
    }
    if expected.is_some() {
        catalog.revision = catalog.revision.checked_add(1).ok_or(RECOVER)?;
        store::write_bounded(dir, FILE, &catalog, MAX_BYTES).map_err(|e| match e {
            store::Error::Definition => {
                "My visualizations exceeds 768 KiB. Delete a saved visualization first."
            }
            _ => "Could not write visualizations.json. Check permissions and free space.",
        })?;
    }
    let items = catalog
        .items
        .into_iter()
        .map(|i| Summary {
            id: i.id,
            name: i.name,
            layers: i.layers.len(),
            inputs: i.slots.len(),
        })
        .collect();
    Ok(Reply {
        revision: catalog.revision,
        items,
        item,
    })
}
