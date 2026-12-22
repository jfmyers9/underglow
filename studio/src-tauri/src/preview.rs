//! One private editor per Studio window. Rendering never contacts the engine.
use crate::draft::{self, Draft, Edit, Origin, View};
use crate::operations;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use tauri::ipc::Channel;
use underglow::control::{SampleBatch, command::Key};
use underglow::device::DeviceInfo;
use underglow::external::Registry;
use underglow::key_targets::{canonical_coord, names};
use underglow::layer_runtime::CompiledSetup;
use underglow::layout::{KeyboardLayout, MatrixCoord};
use underglow::meter::FieldProvider;
use underglow::meter::{FieldBatch, FieldSample, Health, Milli};
use underglow::meter::{MetricObservation, MetricSample, MetricSnapshot};
use underglow::render::RenderContext;
use underglow::setup::{Metric, SetupDocument};

pub mod presets;

pub struct Editor {
    reviewed: Option<presets::Reviewed>,
    draft: Draft,
    // A local frame can name a publication but cannot supply a live field value.
    fields: BTreeMap<String, (Instant, Key, u64, FieldSample)>,
    operation: Weak<()>,
    runtime: CompiledSetup,
    info: DeviceInfo,
    layout: KeyboardLayout,
    keys: Vec<(String, MatrixCoord)>,
    start: Instant,
    previous: Duration,
    tick: u32,
    sequence: u64,
}

type State<'a> = tauri::State<'a, Mutex<Editor>>;

#[derive(Serialize)]
pub struct Start {
    draft: View,
    keys: Vec<(String, u8, u8)>,
}

#[derive(Serialize)]
pub struct PreviewFrame {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    probe: bool,
    generation: String,
    sequence: String,
    rgb: Vec<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    light_bar_rgb: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    light_bar_leds: Option<[[u8; 3]; underglow::layout::LIGHT_BAR_LEN]>,
    meters: std::collections::BTreeMap<String, Reading>,
    visualizations: BTreeMap<String, underglow::layer_runtime::VisualizationReading>,
}

#[derive(Serialize)]
struct Reading {
    lit: usize,
    normalized: Option<u16>,
    value_milli: Option<i64>,
    unit: Option<String>,
    active: bool,
}

fn compile(doc: &SetupDocument, info: &DeviceInfo) -> Result<CompiledSetup, String> {
    let mut runtime = CompiledSetup::compile(doc)?;
    runtime.validate_device(info)?;
    runtime.baseline(&Registry::default().snapshot(), Duration::ZERO);
    Ok(runtime)
}

impl Editor {
    pub fn new() -> Result<Self, String> {
        let draft = Draft::new();
        let info = DeviceInfo::synthetic_80he();
        let layout = KeyboardLayout::for_device(&info);
        let mut keys = names()
            .into_iter()
            .map(|name| {
                let coord = canonical_coord(&name).expect("supported ANSI key");
                (name, coord)
            })
            .collect::<Vec<_>>();
        keys.sort_by_key(|(_, c)| (c.row, c.column));
        Ok(Self {
            reviewed: None,
            runtime: compile(&draft.doc, &info)?,
            draft,
            fields: BTreeMap::new(),
            operation: Weak::new(),
            info,
            layout,
            keys,
            start: Instant::now(),
            previous: Duration::ZERO,
            tick: 0,
            sequence: 0,
        })
    }

    fn check_edit(&self, generation: &str) -> Result<(), String> {
        self.draft.check(generation)?;
        if self.operation.upgrade().is_some() {
            return Err("Wait for the current engine request to finish.".into());
        }
        Ok(())
    }

    // Reserve mutations across async engine I/O, without locking out frames.
    // Dropping the token releases the reservation on every error path.
    fn reserve(&mut self, generation: &str) -> Result<Arc<()>, String> {
        self.check_edit(generation)?;
        let token = Arc::new(());
        self.operation = Arc::downgrade(&token);
        Ok(token)
    }

    fn sync_preview(&mut self) {
        self.runtime
            .set_preview_readings(|id| self.draft.sample(id));
    }

    fn install(&mut self, runtime: CompiledSetup) {
        self.runtime = runtime;
        self.sync_preview();
        self.start = Instant::now();
        self.previous = Duration::ZERO;
        self.tick = 0;
    }

    fn edit(
        &mut self,
        generation: &str,
        edit: Edit,
        group: Option<String>,
    ) -> Result<View, String> {
        self.check_edit(generation)?;
        if self.draft.preview_edit(&edit)? {
            self.sync_preview();
            return Ok(self.draft.view());
        }
        let next = self.draft.candidate(&edit)?;
        if next != self.draft.doc || matches!(edit, Edit::Undo | Edit::Discard) {
            let runtime = compile(&next, &self.info)?;
            // Grouping, ungrouping and renaming leave the render graph intact.
            // Preserve pulse phase and threshold state, including on Undo.
            let old = &self.draft.doc;
            let unchanged = old.id == next.id
                && old.layers == next.layers
                && old.signals == next.signals
                && old.field_signals == next.field_signals
                && old.groups == next.groups;
            self.draft.commit(next, &edit, group);
            if unchanged {
                self.sync_preview();
            } else if matches!(
                edit,
                Edit::Layer {
                    change: draft::Change::SetPulse { .. },
                    ..
                }
            ) {
                // Dragging a period slider updates the current breath. Keep
                // the preview clock and use the same empty registry as compile.
                let registry = Registry::default();
                self.runtime.reconfigure(
                    runtime,
                    &registry.snapshot(),
                    &registry.events_since(0),
                    Duration::ZERO,
                );
                self.sync_preview();
            } else {
                self.install(runtime);
            }
        }
        Ok(self.draft.view())
    }

    fn frame(
        &mut self,
        generation: String,
        values: Values,
        brightness: u8,
    ) -> Result<PreviewFrame, String> {
        let mut groups = BTreeMap::new();
        for token in &values.fields {
            // A WebView can expire a reading after sleep, never promote it to ready.
            let expired = token.strip_prefix("stale:");
            let Some((until, key, sequence, value)) = self.fields.get(expired.unwrap_or(token))
            else {
                continue;
            };
            let ttl = until.saturating_duration_since(Instant::now());
            let sample =
                if expired.is_some() || (ttl.is_zero() && matches!(value, FieldSample::Ready(_))) {
                    FieldSample::Stale
                } else {
                    *value
                };
            let batch = groups
                .entry((key.provider, key.connection_id.clone()))
                .or_insert_with(|| FieldBatch {
                    sequence: *sequence,
                    age: Duration::ZERO,
                    max_age: Duration::MAX,
                    fields: Arc::new(BTreeMap::new()),
                });
            if matches!(sample, FieldSample::Ready(_)) {
                batch.max_age = batch.max_age.min(ttl);
            }
            Arc::make_mut(&mut batch.fields).insert(key.field_id.clone(), sample);
        }
        self.frame_with_fields(generation, values, brightness, |provider, id| {
            groups.remove(&(provider, id.to_owned()))
        })
    }

    pub fn accepts(&self, keys: &[Key]) -> bool {
        keys.iter().all(|k| {
            self.draft.doc.fields_for(k.provider).any(|s| {
                s.connection_id == k.connection_id
                    && s.field_id == k.field_id
                    && self.draft.sample(&s.id).is_none()
            })
        })
    }

    pub fn cache(&mut self, batch: &SampleBatch) {
        self.fields.clear();
        let now = Instant::now();
        for f in &batch.fields {
            let (value, until) = match f.health {
                Health::Ready => {
                    let (Some(raw), Some(age)) = (f.value_milli, f.age_ms) else {
                        continue;
                    };
                    let Ok(raw) = Milli::new(raw) else { continue };
                    let Some(until) =
                        now.checked_add(Duration::from_millis(f.max_age_ms.saturating_sub(age)))
                    else {
                        continue;
                    };
                    (FieldSample::Ready(raw), until)
                }
                Health::Stale => (FieldSample::Stale, now),
                Health::Warming => (FieldSample::Warming, now),
                Health::Unavailable => continue,
            };
            if let Ok(seq) = f.sequence.parse::<u64>() {
                let provider = f.provider.unwrap_or(FieldProvider::Api);
                let prefix = match provider {
                    FieldProvider::Api => "api",
                    FieldProvider::Command => "command",
                };
                let token = format!(
                    "{prefix}:{}:{}:{}:{}:{}",
                    batch.generation, f.key.connection_id, f.key.field_id, f.revision, f.sequence
                );
                let key = Key {
                    provider,
                    connection_id: f.key.connection_id.clone(),
                    field_id: f.key.field_id.clone(),
                };
                self.fields.insert(token, (until, key, seq, value));
            }
        }
    }

    fn frame_with_fields(
        &mut self,
        generation: String,
        values: Values,
        brightness: u8,
        read: impl FnMut(FieldProvider, &str) -> Option<underglow::meter::FieldBatch>,
    ) -> Result<PreviewFrame, String> {
        self.draft.check(&generation)?;
        let cpu = values.cpu.map(MetricSample::ready).transpose()?;
        let memory = values.memory.map(MetricSample::ready).transpose()?;
        let level = values.level.map(MetricSample::ready).transpose()?;
        if values.charging.is_some_and(|bp| !matches!(bp, 0 | 10000)) {
            return Err("Charging must be on or off.".into());
        }
        let charging = values.charging.map(MetricSample::ready).transpose()?;
        let snapshot = MetricSnapshot::capture(self.runtime.requirements().metrics, |metric| {
            let sample = match metric {
                Metric::CpuUsage => cpu,
                Metric::MemoryUsage => memory,
                Metric::BatteryLevel => level,
                Metric::BatteryCharging => charging,
            };
            let sample = match values.health.get(&metric) {
                Some(Health::Warming) => MetricSample::WARMING,
                Some(Health::Stale) => MetricSample::STALE,
                Some(Health::Unavailable) => MetricSample::UNAVAILABLE,
                Some(Health::Ready) | None => sample.unwrap_or(MetricSample::UNAVAILABLE),
            };
            MetricObservation {
                sample,
                ..Default::default()
            }
        });
        self.runtime.set_readings(snapshot, read);
        let elapsed = self.start.elapsed();
        let dt = elapsed.saturating_sub(self.previous).as_secs_f32().min(0.1);
        self.previous = elapsed;
        let ctx = RenderContext {
            info: &self.info,
            layout: &self.layout,
            brightness,
            palette: Default::default(),
            tick: self.tick,
            animation_seconds: elapsed.as_secs_f64(),
        };
        self.runtime.preview_tick_at(self.tick, dt);
        self.runtime
            .prepare_preview(&ctx, elapsed, values.steady_pulses);
        let frame = self.runtime.render(&ctx, elapsed);
        self.tick = self.tick.wrapping_add(1);
        self.sequence += 1;
        let meters = self
            .draft
            .doc
            .layers
            .iter()
            .filter_map(|layer| {
                let reading = self.runtime.meter_reading(&layer.id)?;
                let active = layer.enabled && self.runtime.selected_appearance(&layer.id).is_some();
                Some((
                    layer.id.clone(),
                    Reading {
                        lit: if active { reading.lit_count } else { 0 },
                        normalized: reading.normalized_bp,
                        value_milli: reading.value_milli,
                        unit: reading.unit.map(str::to_owned),
                        active,
                    },
                ))
            })
            .collect();
        let rgb = self
            .keys
            .iter()
            .map(|(_, coord)| {
                let color = frame.get_coord(*coord);
                [color.red, color.green, color.blue]
            })
            .collect();
        Ok(PreviewFrame {
            probe: false,
            generation,
            sequence: self.sequence.to_string(),
            rgb,
            light_bar_leds: frame.light_bar_colors(),
            light_bar_rgb: frame.light_bar().map(|c| [c.red, c.green, c.blue]),
            meters,
            visualizations: self.runtime.visualizations(),
        })
    }
}

#[tauri::command]
pub fn open_editor(editor: State<'_>) -> Result<Start, String> {
    let editor = editor.lock().map_err(|_| "Editor unavailable.")?;
    Ok(Start {
        draft: editor.draft.view(),
        keys: editor
            .keys
            .iter()
            .map(|(name, c)| (name.clone(), c.row, c.column))
            .collect(),
    })
}

#[tauri::command]
pub async fn load_active(
    editor: State<'_>,
    generation: String,
    selected: Option<(Origin, String)>,
) -> Result<View, String> {
    let _reservation = editor
        .lock()
        .map_err(|_| "Editor unavailable.")?
        .reserve(&generation)?;
    let (origin, doc) =
        operations::background(move || draft::load(&operations::dir()?, selected)).await?;
    acknowledge(editor, generation, origin, doc, false)
}

fn acknowledge(
    editor: State<'_>,
    generation: String,
    origin: Origin,
    doc: SetupDocument,
    saved: bool,
) -> Result<View, String> {
    let mut editor = editor.lock().map_err(|_| "Editor unavailable.")?;
    editor.draft.check(&generation)?;
    let runtime = compile(&doc, &editor.info)?;
    if saved {
        editor.draft.saved(origin, doc);
    } else {
        editor.draft.replace(origin, doc);
    }
    editor.install(runtime);
    Ok(editor.draft.view())
}

#[tauri::command]
pub async fn save_setup(
    editor: State<'_>,
    generation: String,
    expected: Origin,
    copy: Option<String>,
    pause: bool,
    source_revision: Option<String>,
    command_revision: Option<String>,
) -> Result<View, String> {
    let (_reservation, (mode, doc)) = {
        let mut editor = editor.lock().map_err(|_| "Editor unavailable.")?;
        (
            editor.reserve(&generation)?,
            editor.draft.prepare_save(&expected, copy)?,
        )
    };
    let (origin, doc) = operations::background(move || {
        operations::save(
            &operations::dir()?,
            expected,
            mode,
            doc,
            pause,
            source_revision,
            command_revision,
        )
    })
    .await?;
    acknowledge(editor, generation, origin, doc, true)
}

#[tauri::command]
pub async fn resume_lighting(
    editor: State<'_>,
    generation: String,
    expected: Origin,
    source_revision: Option<String>,
    command_revision: Option<String>,
) -> Result<(), String> {
    let (reservation, mut expected, doc) = {
        let mut editor = editor.lock().map_err(|_| "Editor unavailable.")?;
        (
            editor.reserve(&generation)?,
            editor.draft.resume_base(&expected)?,
            editor.draft.doc.clone(),
        )
    };
    expected.command_revision = command_revision
        .map(|r| r.parse().map_err(|_| "Invalid command revision."))
        .transpose()?;
    expected.source_revision = source_revision
        .map(|r| r.parse().map_err(|_| "Invalid source revision."))
        .transpose()?;
    operations::background(move || {
        let _reservation = reservation;
        operations::resume(&operations::dir()?, expected, &doc)
    })
    .await
}

#[tauri::command]
pub async fn pause_lighting(expected: Origin) -> Result<(), String> {
    operations::background(move || {
        operations::lighting(
            &operations::dir()?,
            underglow::control::Action::StudioPause {
                expected: expected.guard()?,
            },
        )
    })
    .await
}

#[tauri::command]
pub fn edit_draft(
    editor: State<'_>,
    generation: String,
    edit: Edit,
    group: Option<String>,
) -> Result<View, String> {
    editor
        .lock()
        .map_err(|_| "Editor unavailable.")?
        .edit(&generation, edit, group)
}

#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Values {
    #[serde(default)]
    health: BTreeMap<Metric, Health>,
    #[serde(default)]
    steady_pulses: bool,
    #[serde(default)]
    fields: Vec<String>,
    cpu: Option<u16>,
    memory: Option<u16>,
    level: Option<u16>,
    charging: Option<u16>,
}

#[tauri::command]
pub fn preview_frame(
    app: tauri::AppHandle,
    smoke: tauri::State<'_, crate::SmokeTest>,
    editor: State<'_>,
    generation: String,
    values: Values,
    brightness: u8,
    channel: Channel<PreviewFrame>,
) -> Result<(), String> {
    let (mut frame, required, live) = {
        let mut editor = editor.lock().map_err(|_| "Editor unavailable.")?;
        let frame = editor.frame(generation, values, brightness)?;
        (
            frame,
            editor.runtime.requirements().metrics,
            editor.draft.live(),
        )
    };
    // Require a real reading for every enabled meter in the smoke fixture.
    // CPU-only fixtures also exercise the fallback for older engines.
    frame.probe = matches!(smoke.inner(), crate::SmokeTest::Dashboard(_))
        && live
        && frame.meters.len() == 4
        && frame
            .meters
            .get("cpu-row")
            .is_some_and(|m| m.normalized == Some(5000))
        && frame
            .meters
            .get("ram-row")
            .is_some_and(|m| m.normalized == Some(6000));
    if matches!(smoke.inner(), crate::SmokeTest::Weather(_)) {
        frame.probe = live
            && frame.meters.len() == 3
            && frame
                .meters
                .values()
                .filter(|m| m.value_milli.is_some())
                .count()
                >= 2;
    }
    if live && frame.meters.len() == 1 && matches!(smoke.inner(), crate::SmokeTest::Command(_)) {
        frame.probe = smoke.disk_frame(frame.meters.values().next().and_then(|m| m.value_milli));
    }
    if live && matches!(smoke.inner(), crate::SmokeTest::WashRgb(_)) {
        frame.probe = frame.visualizations.len() == 1
            && smoke.wash_frame(
                frame
                    .visualizations
                    .values()
                    .next()
                    .and_then(|v| v.value_milli),
            );
    }
    let complete = matches!(smoke.inner(), crate::SmokeTest::Live)
        && live
        && required != Default::default()
        && frame
            .meters
            .values()
            .all(|meter| meter.active && meter.normalized.is_some());
    channel.send(frame).map_err(|_| "Preview channel closed.")?;
    if complete {
        println!("Studio smoke: live meter frame sent");
        if required.contains(Metric::CpuUsage) && required.contains(Metric::MemoryUsage) {
            println!("Studio smoke: CPU and RAM active");
        }
        if required.contains(Metric::BatteryLevel) {
            println!("Studio smoke: battery level active");
        }
        app.exit(0);
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../tests/fixtures/dashboard.rs"]
mod dashboard;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::{Change, Destination};

    fn create(metric: Metric) -> Edit {
        let doc: SetupDocument =
            serde_json::from_str(include_str!("../../../examples/system-dashboard.json")).unwrap();
        let signal = doc.signals.iter().find(|s| s.metric == metric).unwrap();
        let layer = doc.layers.iter().find(|layer| {
            matches!(&layer.renderer, underglow::setup::Renderer::GradientMeter { signal_id, .. }
                if signal_id == &signal.id)
        }).unwrap();
        let underglow::setup::Target::Selection { keys, .. } = &layer.target else {
            panic!()
        };
        Edit::CreateSignal {
            metric,
            name: signal.name.clone(),
            min_bp: 0,
            max_bp: 10000,
            destination: Destination::Meter { keys: keys.clone() },
        }
    }

    fn apply(editor: &mut Editor, edit: Edit) {
        editor
            .edit(&editor.draft.view().generation, edit, None)
            .unwrap();
    }

    fn meter(change: Change) -> Edit {
        Edit::Meter {
            id: "meter-1".into(),
            change,
        }
    }

    fn simulate(id: &str, value_bp: Option<u16>) -> Edit {
        Edit::Simulate {
            id: id.into(),
            value_bp,
        }
    }

    fn render(editor: &mut Editor, ram: Option<u16>) -> PreviewFrame {
        editor
            .frame(
                editor.draft.view().generation,
                Values {
                    cpu: Some(5000),
                    memory: ram,
                    ..Default::default()
                },
                255,
            )
            .unwrap()
    }

    #[test]
    fn command_signals_never_consume_matching_api_tokens_or_keep_foreign_overrides() {
        use serde_json::json;
        use underglow::meter::FieldProvider;
        let mut editor = Editor::new().unwrap();
        let key = json!({"connection_id":"same","field_id":"same"});
        apply(&mut editor,serde_json::from_value(json!({
            "kind":"create-field","key":key,"settings":{"name":"Disk","min_milli":0,"max_milli":100000,"unit":"%"},
            "destination":{"kind":"meter","keys":["F1","F2","F3","F4"]}
        })).unwrap());
        let id = editor.draft.doc.field_signals[0].id.clone();
        apply(
            &mut editor,
            Edit::SimulateField {
                id: id.clone(),
                value_milli: Some(10000),
            },
        );
        let mut doc = editor.draft.doc.clone();
        doc.field_signals[0].provider = FieldProvider::Command;
        doc.schema_version = doc.minimum_schema_version();
        editor.draft.commit(
            doc.clone(),
            &Edit::Rename {
                name: "test".into(),
            },
            None,
        );
        editor.install(compile(&doc, &editor.info).unwrap());
        let view = serde_json::to_value(editor.draft.view()).unwrap();
        assert_eq!(view["command_signals"][0]["name"], "Disk");
        assert_eq!(view["api_signals"], json!([]));
        assert_eq!(view["overrides"], json!({}));
        let mut request = Key {
            provider: FieldProvider::Api,
            connection_id: "same".into(),
            field_id: "same".into(),
        };
        assert!(!editor.accepts(&[request.clone()]));
        request.provider = FieldProvider::Command;
        assert!(editor.accepts(&[request]));
        let relink =
            serde_json::from_value(json!({"kind":"relink-field","id":id,"key":key})).unwrap();
        assert!(editor.draft.candidate(&relink).is_err());
        let batch = serde_json::from_value(json!({"generation":"engine","samples":{},"fields":[{
            "key":key,"revision":"2","sequence":"1","age_ms":1,"max_age_ms":60000,
            "health":"ready","value_milli":100000,"reason":null
        }]}))
        .unwrap();
        editor.cache(&batch);
        let frame = editor
            .frame(
                editor.draft.view().generation,
                Values {
                    fields: vec!["api:engine:same:same:2:1".into()],
                    ..Default::default()
                },
                255,
            )
            .unwrap();
        assert_eq!(frame.meters["meter-1"].value_milli, None);
        apply(
            &mut editor,
            Edit::SimulateField {
                id: id.clone(),
                value_milli: Some(50000),
            },
        );
        assert_eq!(render(&mut editor, None).meters["meter-1"].lit, 2);
        assert_eq!(editor.draft.doc, doc);
        apply(&mut editor, meter(Change::Remove));
        assert_eq!(editor.draft.doc.schema_version, 5);
        apply(&mut editor, Edit::DeleteSignal { id });
        assert_eq!(editor.draft.doc.schema_version, 1);
        apply(&mut editor, Edit::Undo);
        assert_eq!(editor.draft.doc.schema_version, 5);
    }

    #[test]
    fn command_and_api_publications_are_independent_across_simulation_and_relink() {
        use serde_json::json;
        let mut editor = Editor::new().unwrap();
        let key = json!({"connection_id":"same","field_id":"same"});
        for (kind, name, keys) in [
            (
                "create-command-field",
                "Disk",
                (1..=12).map(|i| format!("F{i}")).collect::<Vec<_>>(),
            ),
            ("create-field", "Wind", vec!["1".to_owned(), "2".to_owned()]),
        ] {
            apply(
                &mut editor,
                serde_json::from_value(json!({"kind":kind,"key":key,
                "settings":{"name":name,"unit":"%","min_milli":0,"max_milli":100000},
                "destination":{"kind":"meter","keys":keys}}))
                .unwrap(),
            );
        }
        let batch = serde_json::from_value(json!({"generation":"gen","samples":{},"fields":
            (["api","command"]).map(|provider|json!({"provider":provider,"key":key,"revision":"1",
            "sequence":"1","health":"ready","age_ms":10,"max_age_ms":60000,
            "value_milli":if provider=="api"{100000}else{44000}}))}))
        .unwrap();
        editor.cache(&batch);
        let render = |e: &mut Editor| {
            e.frame(
                e.draft.view().generation,
                Values {
                    fields: vec![
                        "api:gen:same:same:1:1".into(),
                        "command:gen:same:same:1:1".into(),
                    ],
                    ..Default::default()
                },
                255,
            )
            .unwrap()
        };
        let frame = render(&mut editor);
        assert_eq!(frame.meters["meter-1"].lit, 5);
        assert_eq!(frame.meters["meter-2"].lit, 2);
        let id = editor.draft.doc.field_signals[0].id.clone();
        apply(
            &mut editor,
            Edit::SimulateField {
                id: id.clone(),
                value_milli: Some(50000),
            },
        );
        assert_eq!(render(&mut editor).meters["meter-1"].lit, 6);
        apply(&mut editor, Edit::AllLive);
        assert_eq!(render(&mut editor).meters["meter-1"].lit, 5);
        editor
            .fields
            .get_mut("command:gen:same:same:1:1")
            .unwrap()
            .0 = Instant::now() - Duration::from_secs(1);
        assert_eq!(render(&mut editor).meters["meter-1"].value_milli, None);
        editor.cache(&batch);
        apply(
            &mut editor,
            Edit::RelinkCommandField {
                policy: None,
                unit: None,
                id,
                key: underglow::control::api::FieldKey {
                    connection_id: "other".into(),
                    field_id: "same".into(),
                },
            },
        );
        let frame = render(&mut editor);
        assert_eq!(frame.meters["meter-1"].value_milli, None);
        assert_eq!(frame.meters["meter-2"].lit, 2);
    }

    #[test]
    fn field_draft_preview_reuses_live_batch_and_keeps_simulation_private() {
        use serde_json::json;
        let mut editor = Editor::new().unwrap();
        apply(&mut editor, create(Metric::CpuUsage));
        let key = json!({"connection_id":"weather","field_id":"temp"});
        let settings = json!({"name":"Outside","min_milli":-10000,"max_milli":30000,"unit":"°C"});
        apply(
            &mut editor,
            serde_json::from_value(json!({
                "kind":"create-field","key":key,"settings":settings,
                "destination":{"kind":"meter","keys":["1","2","3","4"]}
            }))
            .unwrap(),
        );
        let signal = editor.draft.doc.field_signals[0].id.clone();
        let doc = editor.draft.doc.clone();
        assert_eq!(doc.schema_version, 4);
        let batch = serde_json::from_value(json!({"generation":"engine","samples":{},"fields":[{
            "key":key,"revision":"2","sequence":"1","age_ms":10,"max_age_ms":60000,
            "health":"ready","value_milli":-1000,"reason":null
        }]}))
        .unwrap();
        editor.cache(&batch);
        let render = |e: &mut Editor, token: &str| {
            e.frame(
                e.draft.view().generation,
                Values {
                    cpu: Some(5000),
                    fields: vec![token.into()],
                    ..Default::default()
                },
                255,
            )
            .unwrap()
        };
        let token = "api:engine:weather:temp:2:1";
        let frame = render(&mut editor, token);
        assert_eq!(frame.meters["meter-1"].lit, 6);
        assert_eq!(frame.meters["meter-2"].value_milli, Some(-1000));
        assert_eq!(frame.meters["meter-2"].normalized, Some(2250));
        assert_eq!(frame.meters["meter-2"].lit, 0);
        assert_eq!(
            render(&mut editor, "old:weather:temp:2:1").meters["meter-2"].value_milli,
            None
        );
        apply(
            &mut editor,
            Edit::SimulateField {
                id: signal.clone(),
                value_milli: Some(0),
            },
        );
        assert_eq!(editor.draft.doc, doc);
        assert_eq!(render(&mut editor, token).meters["meter-2"].lit, 1);
        let update = |high: i64| {
            serde_json::from_value(json!({"kind":"update-field","id":signal,
                "settings":{"name":"Room","min_milli":-2000,"max_milli":high,"unit":"degrees"}
            }))
            .unwrap()
        };
        assert!(
            editor
                .edit(&editor.draft.view().generation, update(-2000), None)
                .is_err()
        );
        assert_eq!(editor.draft.doc, doc);
        apply(&mut editor, update(2000));
        let frame = render(&mut editor, token);
        assert_eq!(frame.meters["meter-2"].lit, 2);
        assert_eq!(frame.meters["meter-2"].unit.as_deref(), Some("degrees"));
        assert_eq!(frame.meters["meter-1"].lit, 6);
        apply(&mut editor, Edit::AllLive);
        assert_eq!(render(&mut editor, token).meters["meter-2"].lit, 1);
        apply(&mut editor, Edit::Undo);
        assert_eq!(editor.draft.doc, doc);
        assert!(
            editor
                .edit(
                    &editor.draft.view().generation,
                    Edit::DeleteSignal { id: signal },
                    None
                )
                .is_err()
        );
        apply(&mut editor, Edit::Undo);
        assert!(editor.draft.doc.field_signals.is_empty());
        assert_eq!(editor.draft.doc.layers.len(), 1);
    }

    #[test]
    fn weather_starter_is_one_edit_and_repair_keeps_every_meter_setting() {
        use serde_json::json;
        let mut editor = Editor::new().unwrap();
        let original = editor.draft.doc.clone();
        let starter = || {
            serde_json::from_value(json!({
                "kind":"weather-dashboard","connection_id":"berlin",
                "fields":[{"field_id":"temp","unit":"°C","example":4800},
                {"field_id":"humidity","unit":"%","example":95000},
                {"field_id":"precip","unit":"mm","example":0}]
            }))
            .unwrap()
        };
        apply(&mut editor, starter());
        assert!(!editor.draft.live());
        let frame = render(&mut editor, None);
        for (id, lit) in [("meter-1", 4), ("meter-2", 9), ("meter-3", 0)] {
            assert_eq!(frame.meters[id].lit, lit);
        }
        apply(&mut editor, Edit::Undo);
        assert_eq!(editor.draft.doc, original);
        assert!(editor.draft.live());
        apply(&mut editor, starter());
        let origin: Origin = serde_json::from_value(
            json!({"generation":"g","revision":"1","library_revision":"1","id":"other"}),
        )
        .unwrap();
        let (_, saved) = editor
            .draft
            .prepare_save(&origin, Some("Weather copy".into()))
            .unwrap();
        let wire = serde_json::to_string(&saved).unwrap();
        assert!(!wire.contains("example") && !wire.contains("overrides"));
        let mut expected = editor.draft.doc.clone();
        expected.field_signals[0].connection_id = "replacement".into();
        expected.field_signals[0].field_id = "reading".into();
        apply(
            &mut editor,
            Edit::RelinkField {
                policy: None,
                unit: None,
                id: "temperature".into(),
                key: underglow::control::api::FieldKey {
                    connection_id: "replacement".into(),
                    field_id: "reading".into(),
                },
            },
        );
        assert_eq!(editor.draft.doc, expected);
        assert!(editor.draft.sample("temperature").is_none());
        assert!(editor.draft.sample("humidity").is_some());
        apply(&mut editor, Edit::Undo);
        assert_eq!(editor.draft.doc.field_signals[0].connection_id, "berlin");
        let reopened: SetupDocument = serde_json::from_str(&wire).unwrap();
        editor.draft.replace(origin, reopened);
        assert!(editor.draft.live());
        assert_eq!(editor.draft.doc, saved);
    }

    #[test]
    fn weather_host_matches_reference_pixels_with_cpu() {
        use dashboard::weather;
        let mut editor = Editor::new().unwrap();
        let (doc, fields) = weather::mixed();
        editor.install(CompiledSetup::compile_with_fields(&doc, &fields).unwrap());
        editor.draft.doc = doc;
        for case in weather::cases(128) {
            let frame = editor
                .frame_with_fields(
                    editor.draft.view().generation,
                    Values {
                        cpu: Some(5000),
                        ..Default::default()
                    },
                    128,
                    |_, id| case.provider.read(id),
                )
                .unwrap();
            assert_eq!(case.provider.reads(), 1);
            for (id, count) in weather::IDS.into_iter().zip(case.counts) {
                assert_eq!(frame.meters[id].lit, count);
            }
            for ((name, coord), rgb) in editor.keys.iter().zip(frame.rgb) {
                let c = case.expected.get_coord(*coord);
                assert_eq!(rgb, [c.red, c.green, c.blue], "{name}");
            }
        }
    }

    #[test]
    fn dashboard_host_matches_reference_pixels_with_a_visible_lower_layer() {
        let mut editor = Editor::new().unwrap();
        let doc = dashboard::document();
        editor.install(compile(&doc, &editor.info).unwrap());
        editor.draft.doc = doc;
        for case in dashboard::cases(128) {
            let value = |metric| case.snapshot.get(metric).sample.value_bp();
            let frame = editor
                .frame(
                    editor.draft.view().generation,
                    Values {
                        health: Default::default(),
                        steady_pulses: false,
                        cpu: value(Metric::CpuUsage),
                        memory: value(Metric::MemoryUsage),
                        level: value(Metric::BatteryLevel),
                        charging: None,
                        fields: vec![],
                    },
                    128,
                )
                .unwrap();
            for ((id, metric), count) in dashboard::ROWS.into_iter().zip(case.counts) {
                assert_eq!(frame.meters[id].lit, count);
                assert_eq!(frame.meters[id].normalized, value(metric));
            }
            for ((name, coord), rgb) in editor.keys.iter().zip(frame.rgb) {
                let c = case.expected.get_coord(*coord);
                assert_eq!(rgb, [c.red, c.green, c.blue], "{name}");
            }
        }
    }

    #[test]
    fn dashboard_is_a_fresh_undoable_draft_with_three_independent_rows() {
        let mut editor = Editor::new().unwrap();
        let before = editor.draft.doc.clone();
        apply(&mut editor, Edit::Dashboard);
        let first = editor.draft.doc.clone();
        assert_eq!(first.name, "System dashboard");
        assert_eq!(first.layers.len(), 3);
        assert_eq!(first.signals.len(), 3);
        assert_ne!(first.id, "system-dashboard");
        let view = serde_json::to_value(editor.draft.view()).unwrap();
        assert_eq!(view["dirty"], true);
        assert_eq!(view["stored"], false);
        for (cpu, memory, level, counts) in [
            (Some(5000), Some(6000), Some(7500), [6, 6, 3]),
            (Some(10000), Some(0), Some(2500), [12, 0, 1]),
            (Some(9999), Some(9999), Some(9999), [11, 9, 3]),
            (None, Some(10000), None, [0, 10, 0]),
            (Some(5000), None, Some(10000), [6, 0, 4]),
            (Some(5000), Some(6000), None, [6, 6, 0]),
        ] {
            let values = Values {
                health: Default::default(),
                steady_pulses: false,
                cpu,
                memory,
                level,
                charging: None,
                fields: vec![],
            };
            let frame = editor
                .frame(editor.draft.view().generation, values, 255)
                .unwrap();
            for (layer, count) in first.layers.iter().zip(counts) {
                assert_eq!(frame.meters[&layer.id].lit, count);
                let underglow::setup::Target::Selection { keys, .. } = &layer.target else {
                    panic!()
                };
                for (i, name) in keys.iter().enumerate() {
                    let idx = editor.keys.iter().position(|(key, _)| key == name).unwrap();
                    assert_eq!(frame.rgb[idx] != [0; 3], i < count, "{name}");
                }
            }
        }
        apply(&mut editor, simulate(&first.signals[2].id, Some(0)));
        apply(&mut editor, Edit::Undo);
        assert_eq!(editor.draft.doc, before);
        assert!(editor.draft.live());
        apply(&mut editor, Edit::Dashboard);
        assert_ne!(editor.draft.doc.id, first.id);
        assert_ne!(editor.draft.doc.signals[0].id, first.signals[0].id);
    }

    #[test]
    fn live_charging_does_not_depend_on_capacity_and_can_be_simulated() {
        let mut editor = Editor::new().unwrap();
        apply(
            &mut editor,
            Edit::CreateSignal {
                metric: Metric::BatteryCharging,
                name: "Charging".into(),
                min_bp: 0,
                max_bp: 10000,
                destination: Destination::Meter {
                    keys: vec!["Space".into()],
                },
            },
        );
        let frame = |editor: &mut Editor, charging| {
            editor.frame(
                editor.draft.view().generation,
                Values {
                    charging,
                    ..Default::default()
                },
                255,
            )
        };
        assert!(frame(&mut editor, Some(1)).is_err());
        assert_eq!(
            frame(&mut editor, None).unwrap().meters["meter-1"].normalized,
            None
        );
        assert_eq!(
            frame(&mut editor, Some(10000)).unwrap().meters["meter-1"].lit,
            1
        );
        assert_eq!(
            frame(&mut editor, Some(0)).unwrap().meters["meter-1"].normalized,
            Some(0)
        );
        apply(&mut editor, simulate("signal-1", Some(10000)));
        assert_eq!(
            frame(&mut editor, Some(0)).unwrap().meters["meter-1"].lit,
            1
        );
    }

    #[test]
    fn raw_overrides_are_per_signal_before_scaling_and_shared_by_linked_layers() {
        let mut editor = Editor::new().unwrap();
        apply(&mut editor, create(Metric::MemoryUsage));
        apply(
            &mut editor,
            Edit::CreateSignal {
                metric: Metric::MemoryUsage,
                name: "High RAM".into(),
                min_bp: 8000,
                max_bp: 10000,
                destination: Destination::Meter {
                    keys: (1..=12).map(|i| format!("F{i}")).collect(),
                },
            },
        );
        apply(
            &mut editor,
            Edit::Add {
                signal: "signal-2".into(),
                keys: vec!["W".into(), "A".into(), "S".into(), "D".into()],
            },
        );
        let frame = render(&mut editor, Some(9000));
        assert_eq!(frame.meters["meter-1"].normalized, Some(9000));
        assert_eq!(frame.meters["meter-2"].normalized, Some(5000));
        assert_eq!(frame.meters["meter-3"].lit, 2);
        apply(&mut editor, simulate("signal-2", Some(9500)));
        assert!(
            editor
                .frame(
                    frame.generation,
                    Values {
                        cpu: None,
                        memory: None,
                        ..Default::default()
                    },
                    255
                )
                .is_err()
        );
        let frame = render(&mut editor, Some(7000));
        assert_eq!(frame.meters["meter-1"].lit, 7);
        assert_eq!(frame.meters["meter-2"].lit, 9);
        assert_eq!(frame.meters["meter-3"].lit, 3);
        let lit = |key: &str| {
            frame.rgb[editor
                .keys
                .iter()
                .position(|(name, _)| name == key)
                .unwrap()]
                != [0; 3]
        };
        assert!(lit("7") && !lit("8") && lit("F9") && !lit("F10") && lit("S") && !lit("D"));
        apply(&mut editor, simulate("signal-1", Some(0)));
        apply(&mut editor, simulate("signal-2", None));
        let frame = render(&mut editor, None);
        assert_eq!(frame.meters["meter-1"].normalized, Some(0));
        assert!(!frame.meters["meter-2"].active);
        apply(&mut editor, Edit::AllLive);
        assert_eq!(render(&mut editor, Some(9000)).meters["meter-1"].lit, 9);
        apply(&mut editor, Edit::Undo);
        assert_eq!(editor.draft.doc.layers.len(), 2);
        apply(&mut editor, Edit::Undo);
        assert_eq!(editor.draft.doc.signals.len(), 1);
    }

    #[test]
    fn charging_is_discrete_and_invalidated_when_a_binding_changes_metric() {
        let mut editor = Editor::new().unwrap();
        apply(&mut editor, create(Metric::BatteryLevel));
        apply(
            &mut editor,
            Edit::CreateSignal {
                name: "Charging".into(),
                metric: Metric::BatteryCharging,
                min_bp: 0,
                max_bp: 10000,
                destination: Destination::Standalone,
            },
        );
        assert_eq!(editor.draft.doc.layers.len(), 1);
        for edit in [
            simulate("missing", Some(0)),
            simulate("signal-1", Some(10001)),
            simulate("signal-2", Some(1)),
        ] {
            assert!(editor.edit("2", edit, None).is_err());
        }
        apply(&mut editor, simulate("signal-1", Some(2499)));
        apply(
            &mut editor,
            Edit::Add {
                signal: "signal-2".into(),
                keys: vec!["Space".into()],
            },
        );
        for (input, lit) in [(Some(0), 0), (Some(10000), 1), (None, 0)] {
            apply(&mut editor, simulate("signal-2", input));
            let frame = render(&mut editor, None);
            assert_eq!(frame.meters["meter-2"].normalized, input);
            assert_eq!(frame.meters["meter-2"].lit, lit);
            assert_eq!(frame.meters["meter-1"].normalized, Some(2499));
            assert_eq!(frame.meters["meter-1"].lit, 0);
        }
        apply(
            &mut editor,
            Edit::Signal {
                policy: None,
                id: "signal-1".into(),
                metric: Metric::CpuUsage,
                name: "CPU".into(),
                min_bp: 0,
                max_bp: 10000,
            },
        );
        assert!(editor.draft.live());
        apply(&mut editor, simulate("signal-1", Some(10000)));
        apply(&mut editor, Edit::Undo);
        assert!(editor.draft.live());
        apply(&mut editor, Edit::Undo);
        apply(&mut editor, simulate("signal-2", Some(10000)));
        apply(
            &mut editor,
            Edit::DeleteSignal {
                id: "signal-2".into(),
            },
        );
        apply(&mut editor, Edit::Undo);
        assert!(editor.draft.live());
        assert_eq!(editor.draft.doc.signals.len(), 2);
    }

    #[test]
    fn saves_keep_private_preview_but_resume_requires_live_and_exclusive_access() {
        let mut editor = Editor::new().unwrap();
        apply(&mut editor, create(Metric::CpuUsage));
        apply(
            &mut editor,
            Edit::CreateSignal {
                name: "RAM".into(),
                metric: Metric::MemoryUsage,
                min_bp: 0,
                max_bp: 10000,
                destination: Destination::Bind {
                    policy: None,
                    layer: "meter-1".into(),
                },
            },
        );
        assert_eq!(render(&mut editor, Some(2500)).meters["meter-1"].lit, 3);
        apply(&mut editor, simulate("signal-2", Some(7654)));
        apply(&mut editor, meter(Change::Brightness { brightness: 100 }));
        assert_eq!(render(&mut editor, None).meters["meter-1"].lit, 9);
        let origin: Origin = serde_json::from_value(serde_json::json!({
            "generation":"test","id":"original","revision":"0","library_revision":"1"
        }))
        .unwrap();
        let (_, doc) = editor
            .draft
            .prepare_save(&origin, Some("Copy".into()))
            .unwrap();
        assert!(
            !serde_json::to_string(&doc.signals)
                .unwrap()
                .contains("7654")
        );
        let saved: Origin = serde_json::from_value(serde_json::json!({
            "generation":"test","id":doc.id,"revision":"0","library_revision":"2"
        }))
        .unwrap();
        editor.draft.saved(saved.clone(), doc.clone());
        let view = serde_json::to_value(editor.draft.view()).unwrap();
        assert_eq!(view["dirty"], false);
        assert_eq!(view["overrides"]["signal-2"], 7654);
        assert!(editor.draft.resume_base(&saved).is_err());
        apply(&mut editor, Edit::AllLive);
        assert!(editor.draft.resume_base(&saved).is_ok());
        let generation = editor.draft.view().generation;
        let reservation = editor.reserve(&generation).unwrap();
        assert!(
            editor
                .edit(&generation, simulate("signal-2", Some(0)), None)
                .is_err()
        );
        assert!(editor.edit(&generation, Edit::New, None).is_err());
        assert!(editor.reserve(&generation).is_err());
        drop(reservation);
        apply(&mut editor, simulate("signal-1", Some(0)));
        assert!(editor.draft.resume_base(&saved).is_err());
        editor.draft.replace(saved, doc);
        assert!(editor.draft.live());
    }

    #[test]
    fn v3_drafts_keep_their_metrics_and_downgrade_only_after_the_last_definition() {
        let mut editor = Editor::new().unwrap();
        let doc: SetupDocument =
            serde_json::from_str(include_str!("../../../examples/system-dashboard.json")).unwrap();
        let origin: Origin = serde_json::from_value(serde_json::json!({
            "id":doc.id, "generation":"test", "revision":"0", "library_revision":"1"
        }))
        .unwrap();
        editor.install(compile(&doc, &editor.info).unwrap());
        editor.draft.replace(origin.clone(), doc.clone());
        let frame = editor
            .frame(
                editor.draft.view().generation,
                Values {
                    cpu: Some(5000),
                    memory: None,
                    ..Default::default()
                },
                255,
            )
            .unwrap();
        assert_eq!(frame.meters["cpu-row"].lit, 6);
        assert_eq!(frame.meters["ram-row"].normalized, None);
        assert_eq!(frame.meters["battery-arrows"].normalized, None);
        apply(&mut editor, create(Metric::CpuUsage));
        let (_, copy) = editor
            .draft
            .prepare_save(&origin, Some("Copy".into()))
            .unwrap();
        assert_eq!(copy.schema_version, 3);
        assert_eq!(copy.signals[..3], doc.signals);
        apply(&mut editor, Edit::Undo);
        for (layer, signal, version) in [
            ("ram-row", "ram", 3),
            ("battery-arrows", "charge", 2),
            ("cpu-row", "load", 1),
        ] {
            apply(
                &mut editor,
                Edit::Meter {
                    id: layer.into(),
                    change: Change::Remove,
                },
            );
            let before = editor.draft.doc.clone();
            apply(&mut editor, Edit::DeleteSignal { id: signal.into() });
            assert_eq!(editor.draft.doc.schema_version, version);
            apply(&mut editor, Edit::Undo);
            assert_eq!(editor.draft.doc, before);
            apply(&mut editor, Edit::DeleteSignal { id: signal.into() });
        }
    }

    #[test]
    fn adding_ram_uses_number_row_and_keeps_live_cpu_separate() {
        let mut editor = Editor::new().unwrap();
        apply(&mut editor, create(Metric::CpuUsage));
        apply(&mut editor, create(Metric::MemoryUsage));
        assert_eq!(editor.draft.doc.schema_version, 3);
        let frame = editor
            .frame(
                "2".into(),
                Values {
                    cpu: Some(2500),
                    memory: Some(6000),
                    ..Default::default()
                },
                255,
            )
            .unwrap();
        assert_eq!(frame.meters["meter-1"].lit, 3);
        assert_eq!(frame.meters["meter-2"].lit, 6);
        let index = |name: &str| editor.keys.iter().position(|(s, _)| s == name).unwrap();
        assert_eq!(frame.rgb[index("1")], [56, 189, 248]);
        assert_eq!(frame.rgb[index("7")], [0; 3]);
        let frame = editor
            .frame(
                "2".into(),
                Values {
                    cpu: None,
                    memory: Some(6000),
                    ..Default::default()
                },
                255,
            )
            .unwrap();
        assert!(!frame.meters["meter-1"].active);
        assert_eq!(frame.meters["meter-2"].lit, 6);
        assert!(
            editor
                .frame(
                    "2".into(),
                    Values {
                        cpu: None,
                        memory: Some(10001),
                        ..Default::default()
                    },
                    255
                )
                .is_err()
        );
        apply(&mut editor, Edit::Undo);
        assert_eq!(editor.draft.doc.schema_version, 2);
    }

    #[test]
    fn blank_to_custom_meter_renders_the_host_layout_and_undoes_whole_edits() {
        let mut editor = Editor::new().unwrap();
        let blank = editor.draft.doc.clone();
        apply(&mut editor, create(Metric::CpuUsage));
        let original = editor.draft.doc.clone();
        assert_eq!(original.signals.len(), 1);
        assert_eq!(original.layers.len(), 1);
        let frame = editor
            .frame(
                "1".into(),
                Values {
                    cpu: Some(5000),
                    memory: None,
                    ..Default::default()
                },
                255,
            )
            .unwrap();
        let index = |name: &str| editor.keys.iter().position(|(s, _)| s == name).unwrap();
        assert_eq!(frame.meters["meter-1"].lit, 6);
        assert_eq!(frame.rgb[index("F1")], [45, 212, 191]);
        assert_eq!(frame.rgb[index("F6")], [231, 191, 73]);
        assert_eq!(frame.rgb[index("F7")], [0; 3]);
        let space = index("Space");
        let arrow = index("ArrowRight");
        let a = index("A");
        apply(
            &mut editor,
            meter(Change::Target {
                keys: vec!["ArrowRight".into(), "Space".into(), "A".into()],
            }),
        );
        apply(
            &mut editor,
            meter(Change::Colors {
                colors: [[11, 22, 33], [66, 77, 88], [255, 0, 0]],
            }),
        );
        apply(&mut editor, meter(Change::Brightness { brightness: 128 }));
        let full = editor
            .frame(
                "4".into(),
                Values {
                    cpu: Some(10000),
                    memory: None,
                    ..Default::default()
                },
                255,
            )
            .unwrap();
        assert_eq!(full.rgb[arrow], [128, 0, 0]);
        assert_ne!(full.rgb[space], [0; 3]);
        assert_ne!(full.rgb[a], [0; 3]);
        assert_eq!(full.rgb.iter().filter(|rgb| **rgb != [0; 3]).count(), 3);
        assert_eq!(
            editor
                .frame(
                    "4".into(),
                    Values {
                        cpu: None,
                        memory: None,
                        ..Default::default()
                    },
                    255
                )
                .unwrap()
                .rgb,
            vec![[0; 3]; editor.keys.len()]
        );
        assert!(
            editor
                .frame(
                    "4".into(),
                    Values {
                        cpu: Some(10001),
                        memory: None,
                        ..Default::default()
                    },
                    255
                )
                .is_err()
        );
        assert!(
            editor
                .frame(
                    "1".into(),
                    Values {
                        cpu: Some(5000),
                        memory: None,
                        ..Default::default()
                    },
                    255
                )
                .is_err()
        );
        for _ in 0..3 {
            apply(&mut editor, Edit::Undo);
        }
        assert_eq!(editor.draft.doc, original);
        apply(&mut editor, Edit::Undo);
        assert_eq!(editor.draft.doc, blank);
    }

    #[test]
    fn shared_signals_remain_linked_and_rejected_edits_preserve_the_frame_and_history() {
        let mut editor = Editor::new().unwrap();
        apply(&mut editor, create(Metric::CpuUsage));
        let id = editor.draft.doc.signals[0].id.clone();
        apply(
            &mut editor,
            Edit::Add {
                signal: id.clone(),
                keys: (1..=12).map(|i| format!("F{i}")).collect(),
            },
        );
        let update = |max_bp| Edit::Signal {
            policy: None,
            metric: Metric::CpuUsage,
            id: id.clone(),
            name: "High CPU".into(),
            min_bp: 2500,
            max_bp,
        };
        apply(&mut editor, update(7500));
        assert_eq!(editor.draft.doc.signals.len(), 1);
        let before = editor.draft.doc.clone();
        assert!(editor.edit("1", Edit::New, None).is_err());
        for edit in [
            update(2500),
            Edit::DeleteSignal { id: id.clone() },
            meter(Change::Target { keys: vec![] }),
            meter(Change::Bind {
                signal: "unknown".into(),
            }),
            Edit::Rename { name: " ".into() },
        ] {
            assert!(editor.edit("3", edit, None).is_err());
            assert_eq!(editor.draft.doc, before);
        }
        let frame = editor
            .frame(
                "3".into(),
                Values {
                    cpu: Some(3750),
                    memory: None,
                    ..Default::default()
                },
                255,
            )
            .unwrap();
        assert_eq!(frame.meters.len(), 2);
        for value in frame.meters.values() {
            assert_eq!(value.lit, 3);
            assert_eq!(value.normalized, Some(2500));
        }
        apply(&mut editor, Edit::Undo);
        assert_eq!(editor.draft.doc.signals[0].min_bp, 0);
        for brightness in [200, 150, 100] {
            editor
                .edit(
                    &editor.draft.view().generation,
                    meter(Change::Brightness { brightness }),
                    Some("drag".into()),
                )
                .unwrap();
        }
        apply(&mut editor, Edit::Undo);
        assert_eq!(editor.draft.doc.layers[0].brightness, 255);
        apply(&mut editor, Edit::Discard);
        assert!(editor.draft.doc.layers.is_empty());
        assert!(
            editor
                .edit(&editor.draft.view().generation, Edit::Undo, None)
                .is_err()
        );
    }
}

#[cfg(test)]
mod scale_tests;
#[cfg(test)]
mod threshold_link_tests;
