//! Catalog reads never enter the live-sample or setup activation paths.
use super::*;
use serde::Deserialize;
use underglow::{
    control::{
        self, Action,
        visualizations::{Operation, Reply, Summary},
    },
    layer_groups::LayerGroup,
    setup::Target,
    visualizations::{Item, Slot},
};

const STALE: &str = "The visualization changed. Refresh My visualizations and review again.";
const LOST: &str =
    "Could not verify the catalog update. Refresh My visualizations before trying again.";

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Request {
    List,
    Review {
        revision: String,
        id: String,
    },
    Save {
        revision: String,
        group: String,
        name: String,
    },
    Rename {
        revision: String,
        id: String,
        name: String,
    },
    Delete {
        revision: String,
        id: String,
        confirmed: bool,
    },
}

#[derive(Serialize)]
pub struct Catalog {
    revision: String,
    items: Vec<Summary>,
    review: Option<Review>,
}

#[derive(Serialize)]
struct Review {
    id: String,
    name: String,
    group: LayerGroup,
    layers: Vec<draft::LayerView>,
    slots: Vec<Slot>,
    candidates: BTreeMap<String, Vec<String>>,
}

pub(super) struct Reviewed {
    engine: String,
    generation: String,
    revision: u64,
    item: Item,
}

fn request(engine: &str, command: Operation) -> Result<Reply, String> {
    let dir = operations::dir()?;
    let mut reply = control::request(
        &dir,
        Action::Visualizations {
            generation: engine.into(),
            command,
        },
    )
    .map_err(|_| LOST)?;
    if reply["status"]["schema_version"] != control::SCHEMA_VERSION {
        return Err(LOST.into());
    }
    if reply["ok"] != true {
        return Err(reply["error"]
            .as_str()
            .unwrap_or("Update the engine to use My visualizations.")
            .to_owned());
    }
    serde_json::from_value(reply["visualizations"].take()).map_err(|_| LOST.into())
}

// A disconnected client cannot know whether rename(2) already succeeded.
// Read back the exact item and revision. Never replay a mutation.
fn update(
    command: Operation,
    mut send: impl FnMut(Operation) -> Result<Reply, String>,
) -> Result<Reply, String> {
    let (revision, id, expected) = match &command {
        Operation::Create { revision, item } => {
            (*revision, item.id.clone(), Some(item.as_ref().clone()))
        }
        Operation::Rename { revision, id, name } => {
            let reply = send(Operation::Get { id: id.clone() })?;
            if reply.revision != *revision {
                return Err(STALE.into());
            }
            let mut item = reply.item.ok_or(STALE)?;
            item.name = name.clone();
            (*revision, id.clone(), Some(item))
        }
        Operation::Delete { revision, id, .. } => (*revision, id.clone(), None),
        _ => return send(command),
    };
    match send(command) {
        Err(e) if e == LOST => {
            let reply = send(Operation::Get { id }).map_err(|_| LOST)?;
            if Some(reply.revision) == revision.checked_add(1) && reply.item == expected {
                Ok(reply)
            } else {
                Err(LOST.into())
            }
        }
        result => result,
    }
}

fn number(revision: &str) -> Result<u64, String> {
    revision.parse().map_err(|_| STALE.into())
}

#[tauri::command]
pub async fn visualizations(
    editor: State<'_>,
    engine: String,
    generation: String,
    action: Request,
) -> Result<Catalog, String> {
    let mut review = None;
    let (_reservation, command) = {
        let mut editor = editor.lock().map_err(|_| "Editor unavailable.")?;
        let token = editor.reserve(&generation)?;
        let command = match action {
            Request::List => Operation::List,
            Request::Review { revision, id } => {
                review = Some((number(&revision)?, id.clone()));
                Operation::Get { id }
            }
            Request::Save {
                revision,
                group,
                name,
            } => Operation::Create {
                revision: number(&revision)?,
                item: Box::new(Item::capture(
                    &editor.draft.doc,
                    &group,
                    Item::fresh_id()?,
                    name.trim().into(),
                )?),
            },
            Request::Rename { revision, id, name } => Operation::Rename {
                revision: number(&revision)?,
                id,
                name: name.trim().into(),
            },
            Request::Delete {
                revision,
                id,
                confirmed,
            } => Operation::Delete {
                revision: number(&revision)?,
                id,
                confirmed,
            },
        };
        (token, command)
    };
    let session = engine.clone();
    let reply = operations::background(move || update(command, |op| request(&session, op))).await?;
    let mut editor = editor.lock().map_err(|_| "Editor unavailable.")?;
    editor.draft.check(&generation)?;
    editor.reviewed = None;
    let mut catalog = Catalog {
        revision: reply.revision.to_string(),
        items: reply.items,
        review: None,
    };
    if let Some((revision, id)) = review {
        let item = reply
            .item
            .filter(|i| i.id == id && revision == reply.revision)
            .ok_or(STALE)?;
        item.validate()?;
        catalog.review = Some(Review {
            id,
            name: item.name.clone(),
            group: item.group.clone(),
            layers: item
                .layers
                .iter()
                .rev()
                .map(draft::LayerView::from)
                .collect(),
            slots: item.slots.clone(),
            candidates: item
                .slots
                .iter()
                .map(|s| (s.id.clone(), s.candidates(&editor.draft.doc)))
                .collect(),
        });
        editor.reviewed = Some(Reviewed {
            engine,
            generation,
            revision,
            item,
        });
    }
    Ok(catalog)
}

#[tauri::command]
pub async fn insert_visualization(
    editor: State<'_>,
    engine: String,
    generation: String,
    id: String,
    revision: String,
    choices: BTreeMap<String, String>,
    target: Option<Target>,
) -> Result<View, String> {
    let revision = number(&revision)?;
    let token = editor
        .lock()
        .map_err(|_| "Editor unavailable.")?
        .reserve(&generation)?;
    let session = engine.clone();
    let key = id.clone();
    let reply =
        operations::background(move || request(&session, Operation::Get { id: key })).await?;
    let mut editor = editor.lock().map_err(|_| "Editor unavailable.")?;
    let item = reply.item.ok_or(STALE)?;
    let reviewed = editor.reviewed.as_ref().ok_or(STALE)?;
    if reviewed.engine != engine
        || reviewed.generation != generation
        || reviewed.revision != revision
        || revision != reply.revision
        || item.id != id
        || item != reviewed.item
    {
        return Err(STALE.into());
    }
    drop(token);
    let view = editor.edit(
        &generation,
        Edit::InsertVisualization {
            item: Box::new(item),
            choices,
            target,
        },
        None,
    )?;
    editor.reviewed = None;
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery() -> Item {
        let doc = serde_json::from_str(include_str!(
            "../../../../docs/phase-12/battery-status.v10.json"
        ))
        .unwrap();
        Item::capture(&doc, "battery-status", "travel".into(), "Travel".into()).unwrap()
    }

    #[test]
    fn lost_create_reply_is_checked_once_by_id_and_content() {
        for changed in [false, true] {
            let mut calls = 0;
            let result = update(
                Operation::Create {
                    revision: 7,
                    item: Box::new(battery()),
                },
                |op| {
                    calls += 1;
                    match (calls, op) {
                        (1, Operation::Create { .. }) => Err(LOST.into()),
                        (2, Operation::Get { id }) => {
                            assert_eq!(id, "travel");
                            let mut item = battery();
                            if changed {
                                item.layers[0].enabled = false;
                            }
                            Ok(Reply {
                                revision: 8,
                                items: vec![],
                                item: Some(item),
                            })
                        }
                        _ => panic!("unexpected retry"),
                    }
                },
            );
            assert_eq!(calls, 2);
            assert_eq!(result.is_err(), changed);
        }
    }

    #[test]
    fn insert_is_one_edit_and_cannot_bypass_review_through_generic_ipc() {
        let mut editor = Editor::new().unwrap();
        let before = editor.draft.doc.clone();
        let generation = editor.draft.view().generation;
        let insert = || Edit::InsertVisualization {
            item: Box::new(battery()),
            choices: Default::default(),
            target: None,
        };
        let next = editor.edit(&generation, insert(), None).unwrap();
        assert_eq!(editor.draft.doc.layers.len(), before.layers.len() + 3);
        assert!(editor.edit(&generation, insert(), None).is_err());
        assert!(
            serde_json::from_value::<Edit>(serde_json::json!({"kind":"insert-visualization",
            "item":battery(),"choices":{},"target":null}))
            .is_err()
        );
        editor.edit(&next.generation, Edit::Undo, None).unwrap();
        assert_eq!(editor.draft.doc, before);
    }
}
