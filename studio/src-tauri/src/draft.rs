//! The desktop host owns the full setup. Only editable fields cross into the window.
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{SystemTime, UNIX_EPOCH};
use underglow::control::{self, Action};
use underglow::setup::{
    Layer, Renderer, SCHEMA_VERSION, SIGNAL_SCHEMA_VERSION, SetupDocument, SignalDefinition, Target,
};

const HISTORY: usize = 40;
pub type Stops = [[u8; 3]; 3];

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Edit {
    New,
    Undo,
    Discard,
    Rename {
        name: String,
    },
    Add {
        signal: Option<String>,
    },
    Signal {
        id: String,
        name: String,
        min_bp: u16,
        max_bp: u16,
    },
    DeleteSignal {
        id: String,
    },
    Meter {
        id: String,
        change: Change,
    },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Change {
    Name { name: String },
    Bind { signal: String },
    Colors { colors: Stops },
    Brightness { brightness: u8 },
    Target { keys: Vec<String> },
    Enable { enabled: bool },
    Move { up: bool },
    Remove,
}

#[derive(Serialize, Clone, PartialEq)]
pub struct Origin {
    generation: String,
    id: String,
    revision: String,
    library_revision: String,
}

fn current(dir: &std::path::Path) -> Result<Origin, String> {
    let info = control::discover(dir)
        .ok()
        .and_then(|d| d.studio)
        .ok_or("Cannot read the active engine. Your draft is unchanged.")?;
    let setup = info
        .active_setup
        .ok_or("This engine has no active setup.")?;
    Ok(Origin {
        generation: info.generation,
        id: setup.id,
        revision: setup.revision.to_string(),
        library_revision: info.library_revision.to_string(),
    })
}

pub fn load() -> Result<(Origin, SetupDocument), String> {
    let dir = control::state_dir().map_err(|_| "Engine state is unavailable.")?;
    let before = current(&dir)?;
    let mut reply = control::request(&dir, Action::SetupShow)
        .map_err(|_| "Could not load the active setup.")?;
    if reply["ok"] != true {
        return Err("The engine could not share this setup.".into());
    }
    let document: SetupDocument = serde_json::from_value(reply["setup"]["document"].take())
        .map_err(|_| "This setup requires a newer Studio version.")?;
    if document.id != before.id
        || document.revision.to_string() != before.revision
        || current(&dir)? != before
    {
        return Err("The active setup changed while loading. Try again.".into());
    }
    Ok((before, document))
}

#[derive(Serialize)]
pub struct View {
    pub generation: String,
    name: String,
    dirty: bool,
    undo: bool,
    origin: Option<Origin>,
    signals: Vec<SignalDefinition>,
    layers: Vec<LayerView>,
    animated: bool,
}

#[derive(Serialize)]
struct LayerView {
    id: String,
    name: String,
    enabled: bool,
    brightness: u8,
    meter: Option<MeterView>,
}

#[derive(Serialize)]
struct MeterView {
    signal: String,
    colors: Stops,
    keys: Vec<String>,
}

pub struct Draft {
    base: SetupDocument,
    origin: Option<Origin>,
    pub doc: SetupDocument,
    generation: u64,
    history: VecDeque<SetupDocument>,
    group: Option<String>,
}

fn blank() -> SetupDocument {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    SetupDocument {
        schema_version: SCHEMA_VERSION,
        revision: 0,
        id: format!("cpu-{stamp:x}"),
        name: "CPU meter".into(),
        layers: vec![],
        signals: vec![],
        groups: Default::default(),
    }
}

impl Draft {
    pub fn new() -> Self {
        let doc = blank();
        Self {
            base: doc.clone(),
            doc,
            origin: None,
            generation: 0,
            history: VecDeque::new(),
            group: None,
        }
    }

    pub fn check(&self, generation: &str) -> Result<(), String> {
        if self.generation.to_string() != generation {
            return Err("Draft changed. Try this edit again.".into());
        }
        Ok(())
    }

    pub fn view(&self) -> View {
        let layers = self
            .doc
            .layers
            .iter()
            .rev()
            .map(|layer| {
                let meter = match (&layer.renderer, &layer.target) {
                    (
                        Renderer::GradientMeter { signal_id, colors },
                        Target::Selection { keys, .. },
                    ) => Some(MeterView {
                        signal: signal_id.clone(),
                        colors: *colors,
                        keys: keys.clone(),
                    }),
                    _ => None,
                };
                LayerView {
                    id: layer.id.clone(),
                    name: layer.name.clone(),
                    enabled: layer.enabled,
                    brightness: layer.brightness,
                    meter,
                }
            })
            .collect();
        View {
            generation: self.generation.to_string(),
            name: self.doc.name.clone(),
            dirty: self.doc != self.base,
            undo: !self.history.is_empty(),
            origin: self.origin.clone(),
            signals: self.doc.signals.clone(),
            layers,
            animated: self.doc.layers.iter().any(|l| {
                l.enabled
                    && !matches!(
                        l.renderer,
                        Renderer::GradientMeter { .. } | Renderer::Solid { .. }
                    )
            }),
        }
    }

    pub fn replace(&mut self, origin: Origin, doc: SetupDocument) {
        self.base = doc.clone();
        self.doc = doc;
        self.origin = Some(origin);
        self.history.clear();
        self.group = None;
        self.generation += 1;
    }

    // Build on a copy. The caller must compile and validate before committing.
    pub fn candidate(&self, edit: &Edit) -> Result<SetupDocument, String> {
        let mut doc = self.doc.clone();
        match edit {
            Edit::New => return Ok(blank()),
            Edit::Undo => {
                return self
                    .history
                    .back()
                    .cloned()
                    .ok_or_else(|| "No earlier edit.".into());
            }
            Edit::Discard => return Ok(self.base.clone()),
            Edit::Rename { name } => doc.name = name.trim().into(),
            Edit::Add { signal } => add_meter(&mut doc, signal.as_deref())?,
            Edit::Signal {
                id,
                name,
                min_bp,
                max_bp,
            } => {
                let signal = doc
                    .signals
                    .iter_mut()
                    .find(|s| s.id == *id)
                    .ok_or("Signal no longer exists.")?;
                signal.name = name.trim().into();
                signal.min_bp = *min_bp;
                signal.max_bp = *max_bp;
            }
            Edit::DeleteSignal { id } => {
                if doc.layers.iter().any(|l| matches!(&l.renderer, Renderer::GradientMeter {signal_id,..} if signal_id == id)) {
                    return Err("Remove or reassign layers using this signal first.".into());
                }
                let index = doc
                    .signals
                    .iter()
                    .position(|s| s.id == *id)
                    .ok_or("Signal no longer exists.")?;
                doc.signals.remove(index);
                if doc.signals.is_empty() {
                    doc.schema_version = SCHEMA_VERSION;
                }
            }
            Edit::Meter { id, change } => edit_meter(&mut doc, id, change)?,
        }
        Ok(doc)
    }

    pub fn commit(&mut self, doc: SetupDocument, edit: &Edit, group: Option<String>) {
        match edit {
            Edit::Undo => {
                self.history.pop_back();
            }
            Edit::Discard => self.history.clear(),
            _ if group.is_some() && self.group == group => {}
            _ => {
                if self.history.len() == HISTORY {
                    self.history.pop_front();
                }
                self.history.push_back(self.doc.clone());
            }
        }
        self.group = group;
        self.doc = doc;
        self.generation += 1;
    }
}

fn fresh(prefix: &str, mut taken: impl FnMut(&str) -> bool) -> (String, usize) {
    (1..)
        .map(|i| (format!("{prefix}-{i}"), i))
        .find(|(id, _)| !taken(id))
        .unwrap()
}

fn add_meter(doc: &mut SetupDocument, shared: Option<&str>) -> Result<(), String> {
    let mut template: SetupDocument =
        serde_json::from_str(include_str!("../../../examples/cpu-meter.json"))
            .map_err(|_| "CPU template is invalid.")?;
    let mut layer = template.layers.remove(0);
    let (id, index) = fresh("meter", |id| doc.layers.iter().any(|l| l.id == id));
    layer.id = id;
    layer.name = if index == 1 {
        "Gradient meter".into()
    } else {
        format!("Gradient meter {index}")
    };
    let signal = if let Some(id) = shared {
        id.to_owned()
    } else {
        let mut signal = template.signals.remove(0);
        let (id, index) = fresh("cpu", |id| doc.signals.iter().any(|s| s.id == id));
        signal.id.clone_from(&id);
        if index != 1 || doc.signals.iter().any(|s| s.name == signal.name) {
            signal.name = format!("CPU usage {}", index.max(doc.signals.len() + 1));
        }
        doc.signals.push(signal);
        id
    };
    if let Renderer::GradientMeter { signal_id, .. } = &mut layer.renderer {
        *signal_id = signal;
    }
    doc.schema_version = SIGNAL_SCHEMA_VERSION;
    doc.layers.push(layer);
    Ok(())
}

fn edit_meter(doc: &mut SetupDocument, id: &str, change: &Change) -> Result<(), String> {
    let i = doc
        .layers
        .iter()
        .position(|l| l.id == id)
        .ok_or("Layer no longer exists.")?;
    let Layer {
        renderer: Renderer::GradientMeter { signal_id, colors },
        target,
        brightness,
        enabled,
        name,
        ..
    } = &mut doc.layers[i]
    else {
        return Err("Only gradient meters are editable.".into());
    };
    match change {
        Change::Name { name: next } => *name = next.trim().into(),
        Change::Bind { signal } => signal_id.clone_from(signal),
        Change::Colors { colors: next } => *colors = *next,
        Change::Brightness { brightness: next } => *brightness = *next,
        Change::Target { keys } => {
            *target = Target::Selection {
                keys: keys.clone(),
                groups: vec![],
                zones: vec![],
            }
        }
        Change::Enable { enabled: next } => *enabled = *next,
        Change::Remove => {
            doc.layers.remove(i);
        }
        Change::Move { up } => {
            let j = if *up {
                i + 1
            } else {
                i.checked_sub(1).ok_or("Already at bottom.")?
            };
            if j >= doc.layers.len() {
                return Err("Already at top.".into());
            }
            doc.layers.swap(i, j);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserve_active_setup_order_groups_identity_and_private_fields() {
        let doc =
            SetupDocument::from_toml(include_str!("../../../examples/layer-setup.toml")).unwrap();
        let origin = Origin {
            id: doc.id.clone(),
            revision: doc.revision.to_string(),
            generation: "engine".into(),
            library_revision: "9".into(),
        };
        let mut draft = Draft::new();
        draft.replace(origin, doc.clone());
        let add = Edit::Add { signal: None };
        let next = draft.candidate(&add).unwrap();
        next.validate().unwrap();
        assert_eq!(next.layers[..doc.layers.len()], doc.layers);
        assert_eq!(next.groups, doc.groups);
        assert_eq!(next.revision, doc.revision);
        assert_eq!(next.id, doc.id);
        draft.commit(next, &add, None);
        let view = draft.view();
        assert!(view.dirty && view.undo);
        assert!(view.layers[0].meter.is_some());
        assert!(view.layers[1].meter.is_none());
        assert_eq!(view.origin.as_ref().unwrap().generation, "engine");
        assert!(!serde_json::to_string(&view).unwrap().contains("activation"));
        assert_eq!(draft.candidate(&Edit::Discard).unwrap(), doc);
        for n in 0..HISTORY + 5 {
            let edit = Edit::Rename {
                name: format!("Setup {n}"),
            };
            draft.commit(draft.candidate(&edit).unwrap(), &edit, None);
        }
        assert_eq!(draft.history.len(), HISTORY);
    }
}
