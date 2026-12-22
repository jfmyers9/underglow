//! The desktop host owns the full setup. Only editable fields cross into the window.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};
use underglow::control::api::FieldKey;
use underglow::control::{self, Action, SaveMode, StudioBase, StudioInfo};
use underglow::layer_groups::{
    LayerGroup,
    edit::{self as groups, Direction, GroupChange},
    thresholds,
};
use underglow::meter::{
    FieldProvider, FieldSample, FieldSignal, MetricSample, Milli, NumericRange, ReadingSample,
};
use underglow::setup::{
    Layer, Metric, Renderer, SCHEMA_VERSION, SetupDocument, SignalDefinition, SignalSource, Target,
};

mod battery_status;
mod visualization;
use underglow::color_scale::ColorScale;
use underglow::signal_condition::ConditionGroup;
use underglow::signal_pulse::SignalPulse;
use underglow::threshold::Threshold;
use visualization::{Kind, LayerTarget, StopPolicy, Visualization, add_scale};

const HISTORY: usize = 40;
const BERLIN_EXAMPLE: &str = "example:berlin";
pub type Stops = [[u8; 3]; 3];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewInput {
    id: String,
    value: PreviewValue,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum PreviewValue {
    System { value_bp: u16 },
    Field { value_milli: i64 },
    Unavailable {},
    Live {},
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Edit {
    // Only the desktop host can supply the rechecked catalog item.
    #[serde(skip)]
    InsertVisualization {
        item: Box<underglow::visualizations::Item>,
        choices: BTreeMap<String, String>,
        target: Option<Target>,
    },
    #[serde(rename = "edit-battery-status")]
    BatteryCutoffs {
        id: String,
        critical_milli: i64,
        warning_milli: i64,
        target: Option<LayerTarget>,
    },
    ResolveLayer {
        id: String,
        group_id: String,
        unlink: Vec<String>,
        convert_battery: bool,
        change: Change,
    },
    GroupBatteryStatus {
        name: String,
        members: Vec<String>,
        custom_id: Option<String>,
    },
    CreateGroup {
        name: String,
        members: Vec<String>,
    },
    Group {
        id: String,
        change: GroupChange,
    },
    New,
    Dashboard,
    LightBarDashboard,
    AddSolid {
        keys: Vec<String>,
        color: [u8; 3],
    },
    BatteryStatus {
        new_setup: bool,
        level: Option<String>,
        charging: Option<String>,
        replace: Option<String>,
    },
    TemperatureWash {
        connection_id: String,
        field: WeatherField,
    },
    AddPulse {
        signal: String,
        target: LayerTarget,
    },
    AddThreshold {
        signal: String,
        target: LayerTarget,
    },
    AddScale {
        signal: String,
        target: LayerTarget,
        stops: Option<ColorScale>,
        #[serde(default)]
        temperature: bool,
    },
    Layer {
        id: String,
        change: Change,
    },
    WeatherDashboard {
        connection_id: String,
        fields: [WeatherField; 3],
    },
    RelinkCommandField {
        unit: Option<String>,
        policy: Option<StopPolicy>,
        id: String,
        key: FieldKey,
    },
    RelinkField {
        unit: Option<String>,
        policy: Option<StopPolicy>,
        id: String,
        key: FieldKey,
    },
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
    SimulateBatch {
        inputs: Vec<PreviewInput>,
    },
    AllLive,
    SimulateField {
        id: String,
        value_milli: Option<i64>,
    },
    CreateCommandField {
        key: FieldKey,
        settings: FieldSettings,
        destination: Destination,
    },
    CreateField {
        key: FieldKey,
        settings: FieldSettings,
        destination: Destination,
    },
    UpdateField {
        id: String,
        settings: FieldSettings,
        #[serde(default)]
        keep_stops: bool,
        policy: Option<StopPolicy>,
    },
    CreateSignal {
        metric: Metric,
        name: String,
        min_bp: u16,
        max_bp: u16,
        destination: Destination,
    },
    Signal {
        policy: Option<StopPolicy>,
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
    SignalPulse {
        target: LayerTarget,
    },
    ThresholdIndicator {
        target: LayerTarget,
    },
    ColorScale {
        target: LayerTarget,
        stops: Option<ColorScale>,
        #[serde(default)]
        temperature: bool,
    },
    Meter {
        keys: Vec<String>,
    },
    Bind {
        layer: String,
        policy: Option<StopPolicy>,
    },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Change {
    SetSolid {
        color: [u8; 3],
    },
    SetConditions {
        group: ConditionGroup,
        #[serde(default)]
        create: Vec<NewSystemInput>,
    },
    ClearCondition,
    SetPulse {
        pulse: SignalPulse,
    },
    SetThreshold {
        threshold: Threshold,
    },
    SetTarget {
        target: LayerTarget,
    },
    InsertStop {
        after: usize,
    },
    MoveToBottom,
    BindResettingStops {
        signal: String,
    },
    SetStops {
        stops: ColorScale,
    },
    Convert {
        visualization: Kind,
        target: Option<LayerTarget>,
    },
    BindKeepingStops {
        signal: String,
    },
    Name {
        name: String,
    },
    Bind {
        signal: String,
    },
    Colors {
        colors: Stops,
    },
    Brightness {
        brightness: u8,
    },
    Target {
        keys: Vec<String>,
    },
    Enable {
        enabled: bool,
    },
    Move {
        up: bool,
    },
    Remove,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewSystemInput {
    id: String,
    metric: Metric,
    name: String,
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
            command_revision: None,
            source_revision: None,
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
    if doc.id != id
        || (active && doc.revision.to_string() != before.revision)
        || (!active && reply["library"]["revision"] != before.guard()?.library_revision)
        || current(dir)? != before
    {
        return Err(CONFLICT.into());
    }
    Ok((before, doc))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FieldSettings {
    name: String,
    unit: String,
    min_milli: i64,
    max_milli: i64,
}

impl FieldSettings {
    fn range(&self) -> Result<NumericRange, String> {
        Ok(NumericRange::new(
            Milli::new(self.min_milli)?,
            Milli::new(self.max_milli)?,
        )?)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeatherField {
    field_id: String,
    unit: String,
    example: Option<i64>,
}

#[derive(Serialize)]
struct CommandView {
    key: FieldKey,
    id: String,
    #[serde(flatten)]
    settings: FieldSettings,
}

impl From<&FieldSignal> for FieldSettings {
    fn from(s: &FieldSignal) -> Self {
        Self {
            name: s.name.clone(),
            unit: s.unit.clone(),
            min_milli: s.range.min().get(),
            max_milli: s.range.max().get(),
        }
    }
}
#[derive(Serialize)]
struct FieldView {
    offline: bool,
    example: bool,
    id: String,
    key: FieldKey,
    #[serde(flatten)]
    settings: FieldSettings,
}
#[derive(Serialize)]
pub struct View {
    api_signals: Vec<FieldView>,
    command_signals: Vec<CommandView>,
    schema_version: u32,
    pub generation: String,
    name: String,
    dirty: bool,
    selected: bool,
    stored: bool,
    undo: bool,
    origin: Option<Origin>,
    signals: Vec<SignalDefinition>,
    // Absent means Live, null is a simulated unavailable observation.
    overrides: BTreeMap<String, Option<i64>>,
    layers: Vec<LayerView>,
    layer_groups: Vec<LayerGroup>,
    battery_candidates: Vec<battery_status::Candidate>,
    animated: bool,
}

#[derive(Serialize)]
pub(crate) struct LayerView {
    #[serde(skip_serializing_if = "Option::is_none")]
    show_when: Option<ConditionGroup>,
    #[serde(skip_serializing_if = "Option::is_none")]
    external_activation: Option<underglow::setup::Activation>,
    id: String,
    name: String,
    enabled: bool,
    brightness: u8,
    opaque: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    solid: Option<[u8; 3]>,
    visualization: Option<Visualization>,
    target: Option<LayerTarget>,
}

pub struct Draft {
    base: SetupDocument,
    origin: Option<Origin>,
    pub doc: SetupDocument,
    generation: u64,
    history: VecDeque<SetupDocument>,
    overrides: BTreeMap<String, ReadingSample>,
    examples: std::collections::BTreeSet<String>,
    group: Option<String>,
}

fn blank() -> SetupDocument {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    SetupDocument {
        layer_groups: vec![],
        schema_version: SCHEMA_VERSION,
        revision: 0,
        id: format!("studio-{stamp:x}"),
        name: "Untitled setup".into(),
        layers: vec![],
        signals: vec![],
        field_signals: vec![],
        groups: Default::default(),
    }
}

fn meter_template() -> Result<SetupDocument, String> {
    serde_json::from_str(include_str!("../../../examples/system-dashboard.json"))
        .map_err(|_| "Meter template is invalid.".into())
}

fn dashboard(mut doc: SetupDocument) -> Result<SetupDocument, String> {
    doc.id = blank().id;
    doc.revision = 0;
    for signal in &mut doc.signals {
        signal.id = format!("{}-{}", doc.id, signal.id);
    }
    for layer in &mut doc.layers {
        layer.id = format!("{}-{}", doc.id, layer.id);
        let signal_id = match &mut layer.renderer {
            Renderer::GradientMeter { signal_id, .. }
            | Renderer::ThresholdIndicator { signal_id, .. } => signal_id,
            _ => return Err("Unsupported dashboard layer.".into()),
        };
        *signal_id = format!("{}-{signal_id}", doc.id);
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
            examples: Default::default(),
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
        let layers = self.doc.layers.iter().rev().map(LayerView::from).collect();
        View {
            schema_version: self.doc.schema_version,
            layer_groups: self.doc.layer_groups.clone(),
            battery_candidates: battery_status::candidates(&self.doc),
            generation: self.generation.to_string(),
            name: self.doc.name.clone(),
            dirty: self.doc != self.base,
            selected: self.origin.as_ref().is_some_and(|o| o.id == self.doc.id),
            stored: self.origin.is_some() && self.doc.id == self.base.id,
            undo: !self.history.is_empty(),
            origin: self.origin.clone(),
            signals: self.doc.signals.clone(),
            command_signals: self
                .doc
                .fields_for(FieldProvider::Command)
                .map(|s| CommandView {
                    key: FieldKey {
                        connection_id: s.connection_id.clone(),
                        field_id: s.field_id.clone(),
                    },
                    id: s.id.clone(),
                    settings: s.into(),
                })
                .collect(),
            api_signals: self
                .doc
                .fields_for(FieldProvider::Api)
                .map(|s| FieldView {
                    offline: s.connection_id == BERLIN_EXAMPLE,
                    example: self.examples.contains(&s.id),
                    id: s.id.clone(),
                    key: FieldKey {
                        connection_id: s.connection_id.clone(),
                        field_id: s.field_id.clone(),
                    },
                    settings: s.into(),
                })
                .collect(),
            overrides: self
                .overrides
                .iter()
                .map(|(id, sample)| {
                    let value = match sample {
                        ReadingSample::System(v) => v.value_bp().map(i64::from),
                        ReadingSample::Field(FieldSample::Ready(v)) => Some(v.get()),
                        ReadingSample::Field(_) => None,
                    };
                    (id.clone(), value)
                })
                .collect(),
            layers,
            // Pulse scheduling depends on the current frame and preview preference.
            animated: self.doc.layers.iter().any(|l| {
                l.enabled
                    && !matches!(
                        l.renderer,
                        Renderer::GradientMeter { .. }
                            | Renderer::SignalPulse { .. }
                            | Renderer::ThresholdIndicator { .. }
                            | Renderer::ColorScale { .. }
                            | Renderer::Solid { .. }
                    )
            }),
        }
    }

    pub fn sample(&self, id: &str) -> Option<ReadingSample> {
        self.overrides.get(id).copied()
    }

    pub fn live(&self) -> bool {
        self.overrides.is_empty()
    }

    fn preview_value(
        &self,
        id: &str,
        value: PreviewValue,
    ) -> Result<Option<ReadingSample>, String> {
        let system = self.doc.signals.iter().find(|s| s.id == id);
        if system.is_none() && !self.doc.field_signals.iter().any(|s| s.id == id) {
            return Err("Signal no longer exists.".into());
        }
        let sample = match (system, value) {
            (_, PreviewValue::Live {}) => return Ok(None),
            (Some(s), PreviewValue::System { value_bp }) => {
                if s.metric == Metric::BatteryCharging && !matches!(value_bp, 0 | 10000) {
                    return Err("Charging must be on or off.".into());
                }
                ReadingSample::System(MetricSample::ready(value_bp)?)
            }
            (None, PreviewValue::Field { value_milli }) => {
                ReadingSample::Field(FieldSample::Ready(Milli::new(value_milli)?))
            }
            (Some(_), PreviewValue::Unavailable {}) => {
                ReadingSample::System(MetricSample::UNAVAILABLE)
            }
            (None, PreviewValue::Unavailable {}) => ReadingSample::Field(FieldSample::Unavailable(
                underglow::meter::UnavailableReason::MissingField,
            )),
            _ => return Err("Simulation type does not match this signal.".into()),
        };
        Ok(Some(sample))
    }

    // Validate every ID and value before publishing any override. The editor
    // syncs the full set to the renderer once, under the same generation lock.
    pub fn preview_edit(&mut self, edit: &Edit) -> Result<bool, String> {
        let mut changes = BTreeMap::new();
        match edit {
            Edit::Simulate { id, value_bp } => {
                if !self.doc.signals.iter().any(|s| s.id == *id) {
                    return Err("Signal no longer exists.".into());
                }
                let value = value_bp.map_or(PreviewValue::Live {}, |value_bp| {
                    PreviewValue::System { value_bp }
                });
                changes.insert(id, self.preview_value(id, value)?);
            }
            Edit::SimulateField { id, value_milli } => {
                if !self.doc.field_signals.iter().any(|s| s.id == *id) {
                    return Err("Field signal no longer exists.".into());
                }
                let value = value_milli.map_or(PreviewValue::Live {}, |value_milli| {
                    PreviewValue::Field { value_milli }
                });
                changes.insert(id, self.preview_value(id, value)?);
            }
            Edit::SimulateBatch { inputs } => {
                if inputs.is_empty() || inputs.len() > underglow::setup::MAX_SIGNALS {
                    return Err("Choose between 1 and 16 preview inputs.".into());
                }
                for input in inputs {
                    let sample = self.preview_value(&input.id, input.value)?;
                    if changes.insert(&input.id, sample).is_some() {
                        return Err("Choose each signal only once.".into());
                    }
                }
            }
            Edit::AllLive => {
                self.overrides.clear();
                self.examples.clear();
            }
            _ => return Ok(false),
        }
        for (id, sample) in changes {
            self.examples.remove(id);
            if let Some(sample) = sample {
                self.overrides.insert(id.clone(), sample);
            } else {
                self.overrides.remove(id);
            }
        }
        self.restore_offline_example();
        self.generation += 1;
        Ok(true)
    }

    // Undo restores only the document. An unlinked starter has no live
    // provider to refill its preview, so replay the bundled observation.
    fn restore_offline_example(&mut self) {
        for signal in self.doc.fields_for(FieldProvider::Api) {
            if signal.connection_id != BERLIN_EXAMPLE || self.overrides.contains_key(&signal.id) {
                continue;
            }
            let recording: serde_json::Value = serde_json::from_str(include_str!(
                "../../../tests/fixtures/open_meteo_current.json"
            ))
            .expect("bundled weather recording");
            let value = Milli::parse_json(&recording["current"]["temperature_2m"].to_string())
                .expect("bundled temperature")
                .value;
            self.examples.insert(signal.id.clone());
            self.overrides.insert(
                signal.id.clone(),
                ReadingSample::Field(FieldSample::Ready(value)),
            );
        }
    }

    fn retain_compatible(&mut self, next: &SetupDocument) {
        self.overrides.retain(|id, _| {
            self.doc.field_signals.iter().any(|old| {
                old.id == *id
                    && next.field_signals.iter().any(|s| {
                        s.id == *id
                            && s.provider == old.provider
                            && s.connection_id == old.connection_id
                            && s.field_id == old.field_id
                    })
            }) || self.doc.signals.iter().any(|old| {
                old.id == *id
                    && next
                        .signals
                        .iter()
                        .any(|s| s.id == *id && s.metric == old.metric)
            })
        });
        self.examples.retain(|id| self.overrides.contains_key(id));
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
        if doc
            .fields_for(FieldProvider::Api)
            .any(|s| s.connection_id == BERLIN_EXAMPLE)
        {
            return Err("Link the Berlin example to a saved weather field before saving.".into());
        }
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
            Edit::InsertVisualization {
                item,
                choices,
                target,
            } => return item.insert(&doc, choices, target.as_ref()),
            Edit::New => return Ok(blank()),
            Edit::Dashboard => return dashboard(meter_template()?),
            Edit::LightBarDashboard => {
                return dashboard(
                    serde_json::from_str(include_str!(
                        "../../../examples/light-bar-dashboard.json"
                    ))
                    .map_err(|_| "Invalid light bar dashboard.")?,
                );
            }
            Edit::AddSolid { keys, color } => {
                let (id, index) = fresh("solid", |id| doc.layers.iter().any(|l| l.id == id));
                doc.layers.push(Layer {
                    id,
                    name: format!("Solid color {index}"),
                    enabled: true,
                    brightness: 255,
                    opacity: 255,
                    blend: Default::default(),
                    target: LayerTarget::Selection { keys: keys.clone() }.target(),
                    renderer: Renderer::Solid { color: *color },
                    activation: Default::default(),
                    show_when: None,
                    variants: vec![],
                    transition: Default::default(),
                });
            }
            Edit::BatteryStatus {
                new_setup,
                level,
                charging,
                replace,
            } => {
                if *new_setup {
                    doc = blank();
                    doc.name = "Battery status".into();
                }
                battery_status::insert(
                    &mut doc,
                    level.as_deref(),
                    charging.as_deref(),
                    replace.as_deref(),
                )?;
            }
            Edit::TemperatureWash {
                connection_id,
                field,
            } => return visualization::temperature_wash(connection_id, field),
            Edit::AddPulse { signal, target } => {
                visualization::add_pulse(&mut doc, signal, target)?
            }
            Edit::AddThreshold { signal, target } => {
                visualization::add_threshold(&mut doc, signal, target)?
            }
            Edit::AddScale {
                signal,
                target,
                stops,
                temperature,
            } => add_scale(&mut doc, signal, target, stops.clone(), *temperature)?,
            Edit::BatteryCutoffs {
                id,
                critical_milli,
                warning_milli,
                target,
            } => {
                thresholds::battery(
                    &mut doc,
                    id,
                    *critical_milli,
                    *warning_milli,
                    target.as_ref().map(LayerTarget::target).as_ref(),
                )?;
            }
            Edit::ResolveLayer {
                id,
                group_id,
                unlink,
                convert_battery,
                change,
            } => {
                let next = match change {
                    Change::SetConditions { group, .. } => Some(group),
                    Change::ClearCondition | Change::Remove => None,
                    _ => return Err("Review a condition edit or layer removal.".into()),
                };
                thresholds::prepare_member_edit(
                    &mut doc,
                    id,
                    group_id,
                    next,
                    unlink,
                    *convert_battery,
                )?;
                edit_layer(&mut doc, id, change)?;
            }
            Edit::GroupBatteryStatus {
                name,
                members,
                custom_id,
            } => groups::group_battery(&mut doc, name, members, custom_id.as_deref())?,
            Edit::CreateGroup { name, members } => groups::create(&mut doc, name, members)?,
            Edit::Group { id, change } => groups::change(&mut doc, id, change)?,
            Edit::Layer { id, change } => edit_layer(&mut doc, id, change)?,
            Edit::WeatherDashboard {
                connection_id,
                fields,
            } => return weather_dashboard(connection_id, fields),
            Edit::RelinkCommandField {
                id,
                key,
                unit,
                policy,
            }
            | Edit::RelinkField {
                id,
                key,
                unit,
                policy,
            } => {
                let provider = if matches!(edit, Edit::RelinkCommandField { .. }) {
                    FieldProvider::Command
                } else {
                    FieldProvider::Api
                };
                let signal = doc
                    .field_signals
                    .iter_mut()
                    .find(|s| s.provider == provider && s.id == *id)
                    .ok_or("Signal no longer exists.")?;
                signal.connection_id.clone_from(&key.connection_id);
                signal.field_id.clone_from(&key.field_id);
                if let Some(unit) = unit {
                    let old = std::mem::replace(&mut signal.unit, unit.trim().into());
                    visualization::review_units(&mut doc, id, &old, *policy)?;
                }
            }
            Edit::Undo => {
                return self
                    .history
                    .back()
                    .cloned()
                    .ok_or_else(|| "No earlier edit.".into());
            }
            Edit::Discard => return Ok(self.base.clone()),
            Edit::Rename { name } => doc.name = name.trim().into(),
            Edit::Simulate { .. }
            | Edit::SimulateField { .. }
            | Edit::SimulateBatch { .. }
            | Edit::AllLive => {
                return Err("Preview inputs cannot edit a setup.".into());
            }
            Edit::Add { signal, keys } => add_meter(&mut doc, signal, keys)?,
            Edit::CreateCommandField {
                key,
                settings,
                destination,
            }
            | Edit::CreateField {
                key,
                settings,
                destination,
            } => {
                let id = fresh_signal(&doc);
                doc.field_signals.push(FieldSignal {
                    provider: if matches!(edit, Edit::CreateCommandField { .. }) {
                        FieldProvider::Command
                    } else {
                        FieldProvider::Api
                    },
                    id: id.clone(),
                    connection_id: key.connection_id.clone(),
                    field_id: key.field_id.clone(),
                    name: settings.name.trim().into(),
                    unit: settings.unit.trim().into(),
                    range: settings.range()?,
                });
                connect(&mut doc, id, destination)?;
            }
            Edit::UpdateField {
                id,
                settings,
                keep_stops,
                policy,
            } => {
                let s = doc
                    .field_signals
                    .iter_mut()
                    .find(|s| s.id == *id)
                    .ok_or("Field signal no longer exists.")?;
                let old = s.unit.clone();
                s.name = settings.name.trim().into();
                s.unit = settings.unit.trim().into();
                s.range = settings.range()?;
                visualization::review_units(
                    &mut doc,
                    id,
                    &old,
                    policy.or(keep_stops.then_some(StopPolicy::Keep)),
                )?;
            }
            Edit::CreateSignal {
                metric,
                name,
                min_bp,
                max_bp,
                destination,
            } => {
                let id = fresh_signal(&doc);
                doc.signals.push(SignalDefinition {
                    id: id.clone(),
                    name: name.trim().into(),
                    source: SignalSource::System,
                    metric: *metric,
                    min_bp: *min_bp,
                    max_bp: *max_bp,
                });
                connect(&mut doc, id, destination)?;
            }
            Edit::Signal {
                policy,
                id,
                metric,
                name,
                min_bp,
                max_bp,
            } => {
                let old = visualization::unit(&doc, id).to_owned();
                let signal = doc
                    .signals
                    .iter_mut()
                    .find(|s| s.id == *id)
                    .ok_or("Signal no longer exists.")?;
                signal.metric = *metric;
                signal.name = name.trim().into();
                signal.min_bp = *min_bp;
                signal.max_bp = *max_bp;
                visualization::review_units(&mut doc, id, &old, *policy)?;
            }
            Edit::DeleteSignal { id } => {
                if doc
                    .layers
                    .iter()
                    .any(|l| l.signal_ids().any(|input| input == id))
                {
                    return Err("Remove or reassign layers using this signal first.".into());
                }
                let count = doc.signals.len() + doc.field_signals.len();
                doc.signals.retain(|s| s.id != *id);
                doc.field_signals.retain(|s| s.id != *id);
                if count == doc.signals.len() + doc.field_signals.len() {
                    return Err("Signal no longer exists.".into());
                }
            }
            Edit::Meter { id, change } => {
                if !doc
                    .layers
                    .iter()
                    .any(|l| l.id == *id && matches!(l.renderer, Renderer::GradientMeter { .. }))
                {
                    return Err("Choose a gradient meter.".into());
                }
                edit_layer(&mut doc, id, change)?;
            }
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
            self.examples.clear();
            let examples: &[WeatherField] = match edit {
                Edit::WeatherDashboard { fields, .. } => fields,
                Edit::TemperatureWash { field, .. } => std::slice::from_ref(field),
                _ => &[],
            };
            for (signal, field) in doc.field_signals.iter().zip(examples) {
                if let Some(value) = field.example.and_then(|m| Milli::new(m).ok()) {
                    self.examples.insert(signal.id.clone());
                    self.overrides.insert(
                        signal.id.clone(),
                        ReadingSample::Field(FieldSample::Ready(value)),
                    );
                }
            }
        } else {
            self.retain_compatible(&doc);
        }
        self.group = group;
        self.doc = doc;
        if matches!(edit, Edit::Undo | Edit::TemperatureWash { .. }) {
            self.restore_offline_example();
        }
        self.generation += 1;
    }
}

fn fresh(prefix: &str, mut taken: impl FnMut(&str) -> bool) -> (String, usize) {
    (1..)
        .map(|i| (format!("{prefix}-{i}"), i))
        .find(|(id, _)| !taken(id))
        .unwrap()
}

// One compiled candidate and one undo entry, with no connection settings
// or test readings in the document.
fn weather_dashboard(
    connection: &str,
    fields: &[WeatherField; 3],
) -> Result<SetupDocument, String> {
    let mut doc = blank();
    doc.name = "Weather dashboard".into();
    doc.schema_version = underglow::setup::API_SCHEMA_VERSION;
    for (i, field) in fields.iter().enumerate() {
        let (name, min, max, keys) = match (i, field.unit.as_str()) {
            (0, unit @ ("°C" | "°F")) => {
                let (min, max) = if unit == "°C" {
                    (-10000, 30000)
                } else {
                    (14000, 86000)
                };
                (
                    "Temperature",
                    min,
                    max,
                    (1..=12).map(|n| format!("F{n}")).collect::<Vec<_>>(),
                )
            }
            (1, "%") => (
                "Humidity",
                0,
                100000,
                "1234567890".chars().map(|n| n.to_string()).collect(),
            ),
            (2, unit @ ("mm" | "inch")) => (
                "Precipitation",
                0,
                if unit == "mm" { 2000 } else { 80 },
                ["ArrowUp", "ArrowLeft", "ArrowDown", "ArrowRight"]
                    .map(str::to_owned)
                    .to_vec(),
            ),
            _ => return Err("Check the three weather fields and their units.".into()),
        };
        if let Some(value) = field.example {
            Milli::new(value)?;
        }
        let id = name.to_ascii_lowercase();
        doc.field_signals.push(FieldSignal {
            provider: FieldProvider::Api,
            id: id.clone(),
            name: name.into(),
            connection_id: connection.into(),
            field_id: field.field_id.clone(),
            unit: field.unit.clone(),
            range: NumericRange::new(Milli::new(min)?, Milli::new(max)?)?,
        });
        add_meter(&mut doc, &id, &keys)?;
    }
    Ok(doc)
}

fn fresh_signal(doc: &SetupDocument) -> String {
    fresh("signal", |id| {
        doc.signals.iter().any(|s| s.id == id) || doc.field_signals.iter().any(|s| s.id == id)
    })
    .0
}

fn connect(doc: &mut SetupDocument, id: String, destination: &Destination) -> Result<(), String> {
    match destination {
        Destination::SignalPulse { target } => visualization::add_pulse(doc, &id, target),
        Destination::ThresholdIndicator { target } => {
            visualization::add_threshold(doc, &id, target)
        }
        Destination::Standalone => Ok(()),
        Destination::ColorScale {
            target,
            stops,
            temperature,
        } => add_scale(doc, &id, target, stops.clone(), *temperature),
        Destination::Meter { keys } => add_meter(doc, &id, keys),
        Destination::Bind { layer, policy } => edit_layer(
            doc,
            layer,
            &match policy {
                None => Change::Bind { signal: id },
                Some(StopPolicy::Keep) => Change::BindKeepingStops { signal: id },
                Some(StopPolicy::Reset) => Change::BindResettingStops { signal: id },
            },
        ),
    }
}

fn add_meter(doc: &mut SetupDocument, id: &str, keys: &[String]) -> Result<(), String> {
    let field = doc.field_signals.iter().find(|s| s.id == id);
    let (name, metric) = doc
        .signals
        .iter()
        .find(|s| s.id == id)
        .map(|s| (&s.name, s.metric))
        .or_else(|| field.map(|f| (&f.name, Metric::CpuUsage)))
        .ok_or("Signal no longer exists.")?;
    let template = meter_template()?;
    let metric = if metric == Metric::BatteryCharging {
        if keys.len() != 1 {
            return Err("Choose one key for the charging indicator.".into());
        }
        Metric::BatteryLevel
    } else {
        metric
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
    layer.name = if doc.layers.iter().any(|l| l.name == *name) {
        format!("Gradient meter {index}")
    } else {
        name.clone()
    };
    layer.target = Target::Selection {
        keys: keys.to_vec(),
        groups: vec![],
        zones: vec![],
    };
    if let Renderer::GradientMeter { signal_id, colors } = &mut layer.renderer {
        *signal_id = id.to_owned();
        if let Some(field) = field {
            *colors = match field.unit.as_str() {
                "%" => [[46, 222, 237], [52, 124, 255], [157, 91, 252]],
                "mm" | "inch" => [[162, 222, 255], [92, 98, 239], [165, 66, 221]],
                _ => [[79, 151, 255], [91, 226, 181], [255, 118, 75]],
            };
        }
    }
    doc.layers.push(layer);
    Ok(())
}

fn edit_layer(doc: &mut SetupDocument, id: &str, change: &Change) -> Result<(), String> {
    let i = doc
        .layers
        .iter()
        .position(|l| l.id == id)
        .ok_or("Layer no longer exists.")?;
    if doc.layers[i].renderer.signal_id().is_none() {
        let can_edit = visualization::simple_solid(&doc.layers[i]).is_some()
            && matches!(
                change,
                Change::SetSolid { .. }
                    | Change::SetTarget {
                        target: LayerTarget::Selection { .. }
                    }
                    | Change::Name { .. }
                    | Change::Enable { .. }
                    | Change::Move { .. }
                    | Change::MoveToBottom
                    | Change::Remove
                    | Change::Brightness { .. }
            );
        if !can_edit {
            return Err("This layer is read-only.".into());
        }
    }
    // Even if every reference lives on this layer, use the shared control
    // or a reviewed unlink to change its values.
    if let Change::SetConditions { group, .. } = change {
        thresholds::check_conditions(doc, &doc.layers[i], group)?;
    }
    match change {
        Change::SetSolid { color } => {
            let Renderer::Solid { color: current } = &mut doc.layers[i].renderer else {
                return Err("Choose a solid color layer.".into());
            };
            *current = *color;
        }
        Change::ClearCondition => doc.layers[i].show_when = None,
        Change::SetConditions { group, create } => {
            for input in create {
                if !group.conditions.iter().any(|row| row.signal_id == input.id) {
                    return Err("A new signal must be used by this condition group.".into());
                }
                if doc.signals.iter().any(|s| s.metric == input.metric) {
                    return Err("Select the existing system signal.".into());
                }
                doc.signals.push(SignalDefinition {
                    id: input.id.clone(),
                    name: input.name.trim().into(),
                    source: SignalSource::System,
                    metric: input.metric,
                    min_bp: 0,
                    max_bp: 10000,
                });
            }
            doc.layers[i].show_when = Some(group.clone());
        }
        Change::Name { name } => doc.layers[i].name = name.trim().into(),
        Change::Bind { signal }
        | Change::BindKeepingStops { signal }
        | Change::BindResettingStops { signal } => visualization::bind(
            doc,
            i,
            signal,
            match change {
                Change::BindKeepingStops { .. } => Some(StopPolicy::Keep),
                Change::BindResettingStops { .. } => Some(StopPolicy::Reset),
                _ => None,
            },
        )?,
        Change::Colors { colors } => {
            let Renderer::GradientMeter {
                colors: current, ..
            } = &mut doc.layers[i].renderer
            else {
                return Err("Choose a gradient meter.".into());
            };
            *current = *colors;
        }
        Change::MoveToBottom => groups::move_layer(doc, i, Direction::Bottom)?,
        Change::InsertStop { after } => visualization::insert_stop(&mut doc.layers[i], *after)?,
        Change::SetPulse { pulse } => {
            let Renderer::SignalPulse { pulse: current, .. } = &mut doc.layers[i].renderer else {
                return Err("Choose a signal pulse.".into());
            };
            *current = *pulse;
        }
        Change::SetThreshold { threshold } => {
            let Renderer::ThresholdIndicator {
                threshold: current, ..
            } = &mut doc.layers[i].renderer
            else {
                return Err("Choose a threshold indicator.".into());
            };
            current.clone_from(threshold);
        }
        Change::SetStops { stops } => {
            let Renderer::ColorScale { stops: current, .. } = &mut doc.layers[i].renderer else {
                return Err("Choose a color scale.".into());
            };
            current.clone_from(stops);
        }
        Change::Convert {
            visualization,
            target,
        } => visualization::convert(doc, i, visualization, target.as_ref())?,
        Change::Brightness { brightness } => doc.layers[i].brightness = *brightness,
        Change::SetTarget { target } => doc.layers[i].target = target.target(),
        Change::Target { keys } => {
            doc.layers[i].target = LayerTarget::Selection { keys: keys.clone() }.target()
        }
        Change::Enable { enabled } => doc.layers[i].enabled = *enabled,
        Change::Remove => groups::remove_layer(doc, i)?,
        Change::Move { up } => {
            groups::move_layer(doc, i, if *up { Direction::Up } else { Direction::Down })?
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
    fn scale_keeps_its_binding_and_stops_through_meter_edits() {
        let mut draft = Draft::new();
        draft.doc =
            serde_json::from_str(include_str!("../../../examples/temperature-wash.json")).unwrap();
        let view = draft.view();
        assert!(!view.animated);
        assert!(matches!(view.layers[0].target, Some(LayerTarget::Whole)));
        assert!(
            matches!(&view.layers[0].visualization, Some(Visualization::ColorScale{signal,..}) if signal=="temperature")
        );
        assert!(
            draft
                .candidate(&Edit::DeleteSignal {
                    id: "temperature".into()
                })
                .is_err()
        );
        assert!(
            draft
                .candidate(&Edit::Meter {
                    id: "weather-base".into(),
                    change: Change::Remove
                })
                .is_err()
        );
        let next = draft
            .candidate(&Edit::Add {
                signal: "temperature".into(),
                keys: vec!["F1".into()],
            })
            .unwrap();
        assert_eq!(next.schema_version, 6);
        assert_eq!(next.layers[0], draft.doc.layers[0]);
        assert_eq!(next.layers[1].renderer.signal_id(), Some("temperature"));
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
        assert!(matches!(
            view.layers[0].visualization,
            Some(Visualization::GradientMeter { .. })
        ));
        assert!(view.layers[1].visualization.is_none());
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
