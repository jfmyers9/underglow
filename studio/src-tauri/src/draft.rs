//! The desktop host owns the full setup. Only editable fields cross into the window.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};
use underglow::control::{self, Action, SaveMode, StudioBase, StudioInfo};
use underglow::meter::MetricSample;
use underglow::setup::{
    Layer, Metric, Renderer, SCHEMA_VERSION, SetupDocument, SignalDefinition, SignalSource, Target,
};

const HISTORY: usize = 40;
pub type Stops = [[u8; 3]; 3];

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Edit {
    New,
    Dashboard,
    Undo,
    Discard,
    Rename {
        name: String,
    },
    Add {
        signal: String,
        keys: Vec<String>,
    },
    Simulate {
        id: String,
        value_bp: Option<u16>,
    },
    AllLive,
    CreateSignal {
        metric: Metric,
        name: String,
        min_bp: u16,
        max_bp: u16,
        destination: Destination,
    },
    Signal {
        id: String,
        metric: Metric,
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
pub enum Destination {
    Standalone,
    Meter { keys: Vec<String> },
    Bind { layer: String },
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

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Origin {
    generation: String,
    id: String,
    revision: String,
    library_revision: String,
}

impl Origin {
    pub fn from_info(info: StudioInfo) -> Result<Self, String> {
        let setup = info
            .active_setup
            .ok_or("Adopt a setup in the companion app first.")?;
        Ok(Self {
            generation: info.generation,
            id: setup.id,
            revision: setup.revision.to_string(),
            library_revision: info.library_revision.to_string(),
        })
    }

    pub fn guard(&self) -> Result<StudioBase, String> {
        Ok(StudioBase {
            generation: self.generation.clone(),
            id: self.id.clone(),
            revision: self.revision.parse().map_err(|_| "Invalid revision.")?,
            library_revision: self
                .library_revision
                .parse()
                .map_err(|_| "Invalid library revision.")?,
        })
    }
}

pub const CONFLICT: &str = "The engine or setup changed. Load active or save a new copy.";
pub fn current(dir: &std::path::Path) -> Result<Origin, String> {
    let info = control::discover(dir)
        .ok()
        .and_then(|d| d.studio)
        .ok_or("Cannot read the active engine. Your draft is unchanged.")?;
    Origin::from_info(info)
}

pub fn load(
    dir: &std::path::Path,
    selected: Option<(Origin, String)>,
) -> Result<(Origin, SetupDocument), String> {
    let before = current(dir)?;
    let id = if let Some((expected, id)) = selected {
        if before != expected {
            return Err(CONFLICT.into());
        }
        id
    } else {
        before.id.clone()
    };
    let active = id == before.id;
    let action = if active {
        Action::SetupShow
    } else {
        Action::LibraryGet { id: id.clone() }
    };
    let mut reply =
        control::request(dir, action).map_err(|_| "Could not load the selected setup.")?;
    if reply["ok"] != true {
        return Err("This setup is unavailable. Refresh the library.".into());
    }
    let section = if active { "setup" } else { "library" };
    let doc: SetupDocument = serde_json::from_value(reply[section]["document"].take())
        .map_err(|_| "This setup requires a newer Studio version.")?;
    if !doc.api_signals.is_empty() {
        return Err("This setup requires a Studio version with API editing.".into());
    }
    if doc.id != id
        || (active && doc.revision.to_string() != before.revision)
        || (!active && reply["library"]["revision"] != before.guard()?.library_revision)
        || current(dir)? != before
    {
        return Err(CONFLICT.into());
    }
    Ok((before, doc))
}

#[derive(Serialize)]
pub struct View {
    schema_version: u32,
    pub generation: String,
    name: String,
    dirty: bool,
    selected: bool,
    stored: bool,
    undo: bool,
    origin: Option<Origin>,
    signals: Vec<SignalDefinition>,
    overrides: BTreeMap<String, u16>,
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
    overrides: BTreeMap<String, MetricSample>,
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
        id: format!("studio-{stamp:x}"),
        name: "Untitled setup".into(),
        layers: vec![],
        signals: vec![],
        api_signals: vec![],
        groups: Default::default(),
    }
}

fn meter_template() -> Result<SetupDocument, String> {
    serde_json::from_str(include_str!("../../../examples/system-dashboard.json"))
        .map_err(|_| "Meter template is invalid.".into())
}

fn dashboard() -> Result<SetupDocument, String> {
    let mut doc = meter_template()?;
    doc.id = blank().id;
    doc.revision = 0;
    for signal in &mut doc.signals {
        signal.id = format!("{}-{}", doc.id, signal.id);
    }
    for layer in &mut doc.layers {
        layer.id = format!("{}-{}", doc.id, layer.id);
        if let Renderer::GradientMeter { signal_id, .. } = &mut layer.renderer {
            *signal_id = format!("{}-{signal_id}", doc.id);
        }
    }
    Ok(doc)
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
            overrides: BTreeMap::new(),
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
            schema_version: self.doc.schema_version,
            generation: self.generation.to_string(),
            name: self.doc.name.clone(),
            dirty: self.doc != self.base,
            selected: self.origin.as_ref().is_some_and(|o| o.id == self.doc.id),
            stored: self.origin.is_some() && self.doc.id == self.base.id,
            undo: !self.history.is_empty(),
            origin: self.origin.clone(),
            signals: self.doc.signals.clone(),
            overrides: self
                .overrides
                .iter()
                .filter_map(|(id, s)| Some((id.clone(), s.value_bp()?)))
                .collect(),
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

    pub fn sample(&self, id: &str) -> Option<MetricSample> {
        self.overrides.get(id).copied()
    }

    pub fn live(&self) -> bool {
        self.overrides.is_empty()
    }

    // Share the frame generation with document edits, but keep preview inputs
    // out of setup serialization, dirty checks and undo snapshots.
    pub fn preview_edit(&mut self, edit: &Edit) -> Result<bool, String> {
        match edit {
            Edit::Simulate { id, value_bp } => {
                let signal = self
                    .doc
                    .signals
                    .iter()
                    .find(|s| s.id == *id)
                    .ok_or("Signal no longer exists.")?;
                if let Some(bp) = value_bp {
                    if signal.metric == Metric::BatteryCharging && !matches!(bp, 0 | 10000) {
                        return Err("Charging must be on or off.".into());
                    }
                    self.overrides.insert(id.clone(), MetricSample::ready(*bp)?);
                } else {
                    self.overrides.remove(id);
                }
            }
            Edit::AllLive => self.overrides.clear(),
            _ => return Ok(false),
        }
        self.generation += 1;
        Ok(true)
    }

    fn retain_compatible(&mut self, next: &SetupDocument) {
        self.overrides.retain(|id, _| {
            self.doc.signals.iter().any(|old| {
                old.id == *id
                    && next
                        .signals
                        .iter()
                        .any(|s| s.id == *id && s.metric == old.metric)
            })
        });
    }

    pub fn resume_base(&self, expected: &Origin) -> Result<StudioBase, String> {
        if !self.live() {
            return Err("Return all signals to Live before resuming lighting.".into());
        }
        if self.origin.as_ref() != Some(expected)
            || self.base != self.doc
            || self.doc.id != expected.id
            || self.doc.revision.to_string() != expected.revision
        {
            return Err("Save this draft or load the active setup before resuming.".into());
        }
        expected.guard()
    }

    pub fn prepare_save(
        &self,
        expected: &Origin,
        copy: Option<String>,
    ) -> Result<(SaveMode, SetupDocument), String> {
        let mut doc = self.doc.clone();
        let mode = if let Some(name) = copy {
            doc.id = blank().id;
            doc.name = name.trim().into();
            SaveMode::Create
        } else if self.origin.as_ref().is_some_and(|base| base != expected) {
            return Err(CONFLICT.into());
        } else if self.origin.is_none() || doc.id != self.base.id {
            SaveMode::Create
        } else if doc.id == expected.id {
            SaveMode::Active
        } else {
            SaveMode::Library
        };
        doc.validate()?;
        Ok((mode, doc))
    }

    pub fn replace(&mut self, origin: Origin, doc: SetupDocument) {
        self.overrides.clear();
        self.saved(origin, doc);
    }

    pub fn saved(&mut self, origin: Origin, doc: SetupDocument) {
        self.retain_compatible(&doc);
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
            Edit::Dashboard => return dashboard(),
            Edit::Undo => {
                return self
                    .history
                    .back()
                    .cloned()
                    .ok_or_else(|| "No earlier edit.".into());
            }
            Edit::Discard => return Ok(self.base.clone()),
            Edit::Rename { name } => doc.name = name.trim().into(),
            Edit::Simulate { .. } | Edit::AllLive => {
                return Err("Preview inputs cannot edit a setup.".into());
            }
            Edit::Add { signal, keys } => add_meter(&mut doc, signal, keys)?,
            Edit::CreateSignal {
                metric,
                name,
                min_bp,
                max_bp,
                destination,
            } => {
                let (id, _) = fresh("signal", |id| doc.signals.iter().any(|s| s.id == id));
                doc.signals.push(SignalDefinition {
                    id: id.clone(),
                    name: name.trim().into(),
                    source: SignalSource::System,
                    metric: *metric,
                    min_bp: *min_bp,
                    max_bp: *max_bp,
                });
                match destination {
                    Destination::Standalone => (),
                    Destination::Meter { keys } => add_meter(&mut doc, &id, keys)?,
                    Destination::Bind { layer } => {
                        edit_meter(&mut doc, layer, &Change::Bind { signal: id })?
                    }
                }
            }
            Edit::Signal {
                id,
                metric,
                name,
                min_bp,
                max_bp,
            } => {
                let signal = doc
                    .signals
                    .iter_mut()
                    .find(|s| s.id == *id)
                    .ok_or("Signal no longer exists.")?;
                signal.metric = *metric;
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
            }
            Edit::Meter { id, change } => edit_meter(&mut doc, id, change)?,
        }
        doc.schema_version = doc.minimum_schema_version();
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
        if self.doc.id != doc.id {
            self.overrides.clear();
        } else {
            self.retain_compatible(&doc);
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

fn add_meter(doc: &mut SetupDocument, id: &str, keys: &[String]) -> Result<(), String> {
    let signal = doc
        .signals
        .iter()
        .find(|signal| signal.id == id)
        .ok_or("Signal no longer exists.")?;
    let template = meter_template()?;
    let metric = if signal.metric == Metric::BatteryCharging {
        if keys.len() != 1 {
            return Err("Choose one key for the charging indicator.".into());
        }
        Metric::BatteryLevel
    } else {
        signal.metric
    };
    let source = template
        .signals
        .iter()
        .find(|s| s.metric == metric)
        .ok_or("This source is unavailable.")?;
    let mut layer = template.layers.into_iter().find(|layer| {
        matches!(&layer.renderer, Renderer::GradientMeter { signal_id, .. } if signal_id == &source.id)
    }).ok_or("Missing meter template.")?;
    let (layer_id, index) = fresh("meter", |id| doc.layers.iter().any(|l| l.id == id));
    layer.id = layer_id;
    layer.name = if doc.layers.iter().any(|l| l.name == signal.name) {
        format!("Gradient meter {index}")
    } else {
        signal.name.clone()
    };
    layer.target = Target::Selection {
        keys: keys.to_vec(),
        groups: vec![],
        zones: vec![],
    };
    if let Renderer::GradientMeter { signal_id, .. } = &mut layer.renderer {
        signal_id.clone_from(&signal.id);
    }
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
    fn resume_requires_an_acknowledged_clean_current_draft_and_copy_rekeys_conflicts() {
        let mut draft = Draft::new();
        let doc: SetupDocument =
            serde_json::from_str(include_str!("../../../examples/cpu-meter.json")).unwrap();
        let base = Origin {
            id: doc.id.clone(),
            generation: "g".into(),
            revision: "0".into(),
            library_revision: "2".into(),
        };
        let new = Origin {
            generation: "restarted".into(),
            ..base.clone()
        };
        draft.replace(base.clone(), doc.clone());
        assert!(draft.resume_base(&base).is_ok());
        assert!(draft.resume_base(&new).is_err());
        draft.doc.name = "Edited".into();
        assert!(draft.resume_base(&base).is_err());
        assert!(draft.prepare_save(&new, None).is_err());
        let (mode, copy) = draft.prepare_save(&new, Some("Recovered".into())).unwrap();
        assert!(matches!(mode, SaveMode::Create));
        assert_ne!(copy.id, doc.id);
        assert_eq!(copy.name, "Recovered");
        assert_eq!(copy.signals, doc.signals);
        assert_eq!(copy.layers, doc.layers);
        draft.replace(
            Origin {
                id: "other".into(),
                ..base.clone()
            },
            doc,
        );
        assert!(draft.resume_base(draft.origin.as_ref().unwrap()).is_err());
        assert!(matches!(
            draft
                .prepare_save(draft.origin.as_ref().unwrap(), None)
                .unwrap()
                .0,
            SaveMode::Library
        ));
    }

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
        let add = Edit::CreateSignal {
            metric: Metric::CpuUsage,
            name: "CPU usage".into(),
            min_bp: 0,
            max_bp: 10000,
            destination: Destination::Meter {
                keys: vec!["F1".into()],
            },
        };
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
