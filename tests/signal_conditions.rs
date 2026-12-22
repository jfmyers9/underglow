//! Exercise persisted v9 rules through the canonical setup compiler.
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};
use underglow::{
    device::DeviceInfo,
    explanations::{CoverageStatus, ExplanationContext, ExplanationMode, analyze_coverage},
    external::Registry,
    layer_runtime::CompiledSetup,
    layout::KeyboardLayout,
    meter::{
        FieldBatch, FieldProvider, FieldSample, MetricObservation, MetricSample, MetricSnapshot,
        Milli, ReadingSample,
    },
    render::{Color, Frame, RenderContext},
    setup::{Activation, Metric, Renderer, SetupDocument},
    signal_condition::{Comparison, Condition, ConditionGroup, MatchMode, Verdict},
};

const ARROWS: [(usize, usize); 4] = [(4, 15), (5, 14), (5, 15), (5, 16)];
const PULSE: &str = "battery-charging";
const LOW: &str = "battery-low";
const CRITICAL: &str = "battery-critical";

fn row(id: &str, comparison: Comparison) -> Condition {
    Condition {
        signal_id: id.into(),
        comparison,
    }
}

fn battery() -> SetupDocument {
    serde_json::from_str(include_str!("../examples/battery-context.json")).unwrap()
}

fn compile() -> CompiledSetup {
    CompiledSetup::compile(&battery()).unwrap()
}

fn ready(bp: u16) -> MetricSample {
    MetricSample::ready(bp).unwrap()
}

fn capture(rt: &mut CompiledSetup, level: MetricSample, charging: MetricSample) {
    let metrics = rt.requirements().metrics;
    let snapshot = MetricSnapshot::capture(metrics, |metric| MetricObservation {
        sample: match metric {
            Metric::BatteryLevel => level,
            Metric::BatteryCharging => charging,
            Metric::CpuUsage => ready(5000),
            _ => panic!("unrelated demand"),
        },
        sequence: 1,
        age: Some(Duration::ZERO),
    });
    rt.set_metric_snapshot(snapshot);
}

fn render(rt: &mut CompiledSetup, ms: u64, brightness: u8) -> Frame {
    let info = DeviceInfo::synthetic_80he();
    let layout = KeyboardLayout::for_device(&info);
    let ctx = RenderContext {
        info: &info,
        layout: &layout,
        tick: 0,
        animation_seconds: 0.,
        brightness,
        palette: Default::default(),
    };
    let now = Duration::from_millis(ms);
    rt.prepare_render(&ctx, now);
    rt.render(&ctx, now)
}

#[test]
fn every_valid_battery_pair_selects_exactly_the_expected_layer() {
    let mut rt = compile();
    let grouped: SetupDocument =
        serde_json::from_str(include_str!("../docs/phase-12/battery-status.v10.json")).unwrap();
    let mut grouped = CompiledSetup::compile(&grouped).unwrap();
    assert_eq!(rt.requirements(), grouped.requirements());
    assert!(rt.requirements().metrics.contains(Metric::BatteryCharging));
    for charging in [0, 10000] {
        for level in 0..=10000 {
            capture(&mut rt, ready(level), ready(charging));
            capture(&mut grouped, ready(level), ready(charging));
            let expected = match (charging, level) {
                (10000, _) => Some(PULSE),
                (_, 0..1500) => Some(CRITICAL),
                (_, 1500..3000) => Some(LOW),
                _ => None,
            };
            for id in [PULSE, LOW, CRITICAL] {
                assert_eq!(
                    grouped.selected_appearance(id).is_some(),
                    expected == Some(id)
                );
                assert_eq!(
                    rt.selected_appearance(id).is_some(),
                    expected == Some(id),
                    "{id} at {level}/{charging}"
                );
            }
        }
    }
}

#[test]
fn battery_cases_preserve_wash_and_cpu_including_unavailable_inputs() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../docs/phase-11/battery-cases.json")).unwrap();
    let mut base: SetupDocument =
        serde_json::from_str(include_str!("../examples/temperature-wash.json")).unwrap();
    let cpu: SetupDocument =
        serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
    base.layers.extend(cpu.layers);
    base.signals.extend(cpu.signals);
    let mut reference = CompiledSetup::compile(&base).unwrap();
    let weather = |id: &str| {
        (id == "temperature")
            .then(|| ReadingSample::Field(FieldSample::Ready(Milli::new(4800).unwrap())))
    };
    capture(
        &mut reference,
        MetricSample::UNAVAILABLE,
        MetricSample::UNAVAILABLE,
    );
    reference.set_preview_readings(weather);
    let baseline = render(&mut reference, 0, 255);
    assert_eq!(baseline.get(0, 1), Color::new(45, 212, 191));
    assert_eq!(baseline.get(4, 15), Color::new(47, 215, 203));
    let battery = battery();
    base.layers.extend(battery.layers);
    base.signals.extend(battery.signals);
    base.schema_version = base.minimum_schema_version();
    let mut rt = CompiledSetup::compile(&base).unwrap();
    underglow::layer_groups::edit::group_battery(
        &mut base,
        "Battery",
        &[LOW.into(), CRITICAL.into(), PULSE.into()],
        None,
    )
    .unwrap();
    base.schema_version = base.minimum_schema_version();
    let mut grouped = CompiledSetup::compile(&base).unwrap();
    assert_eq!(rt.requirements(), grouped.requirements());
    grouped.set_preview_readings(weather);
    rt.set_preview_readings(weather);
    for case in cases {
        for missing in [
            MetricSample::UNAVAILABLE,
            MetricSample::WARMING,
            MetricSample::STALE,
        ] {
            let sample = |key: &str| case[key].as_u64().map_or(missing, |v| ready(v as u16));
            capture(&mut rt, sample("level_bp"), sample("charging_bp"));
            capture(&mut grouped, sample("level_bp"), sample("charging_bp"));
            let frame = render(&mut rt, 0, 255);
            assert_eq!(render(&mut grouped, 0, 255), frame);
            let v = rt.visualizations();
            assert_eq!(json!(grouped.visualizations()), json!(v));
            for id in [LOW, CRITICAL, PULSE] {
                assert_eq!(v[id].active, case["active"] == id, "{case}");
            }
            let arrow = match case["active"].as_str() {
                Some(LOW) => Color::new(255, 170, 0),
                Some(CRITICAL) => Color::new(255, 35, 35),
                Some(PULSE) => {
                    assert_eq!(json!(v[PULSE])["period_ms"], case["period_ms"]);
                    Color::new(0, 38, 0)
                }
                None => baseline.get(4, 15),
                _ => unreachable!(),
            };
            for r in 0..6 {
                for c in 0..21 {
                    let expected = if ARROWS.contains(&(r, c)) {
                        arrow
                    } else {
                        baseline.get(r, c)
                    };
                    assert_eq!(frame.get(r, c), expected, "{case} at {r},{c}");
                }
            }
        }
    }
}

#[test]
fn a_closed_gate_drops_phase_even_when_frames_are_skipped() {
    let mut rt = compile();
    capture(&mut rt, ready(10000), ready(10000));
    let floor = render(&mut rt, 0, 180);
    assert_eq!(floor.get(4, 15), Color::new(0, 26, 0));
    assert_eq!(render(&mut rt, 3000, 180).get(4, 15), Color::new(0, 180, 0));
    capture(&mut rt, ready(10000), ready(0));
    assert_eq!(render(&mut rt, 3100, 180), Frame::black());
    capture(&mut rt, ready(10000), ready(10000));
    assert_eq!(render(&mut rt, 3200, 180), floor);
    assert_ne!(render(&mut rt, 5200, 180), floor);
    rt.set_preview_samples(|id| (id == "charging").then(|| ready(0)));
    assert_eq!(rt.signal_condition(PULSE).unwrap().result, Verdict::Fail);
    rt.set_preview_samples(|_| None);
    assert_eq!(render(&mut rt, 5200, 180), floor);

    let registry = Registry::default();
    rt.observe(
        &registry.snapshot(),
        &registry.events_since(0),
        Duration::from_secs(15),
    );
    assert_eq!(rt.signal_condition(PULSE).unwrap().result, Verdict::Unknown);
    assert_eq!(render(&mut rt, 15000, 180), Frame::black());
    capture(&mut rt, ready(10000), ready(10000));
    assert_eq!(render(&mut rt, 15001, 180), floor);
}

#[test]
fn changing_rules_reuses_fresh_inputs_but_never_resumes_a_hidden_pulse() {
    let mut doc = battery();
    let mut rt = compile();
    let registry = Registry::default();
    capture(&mut rt, ready(10000), ready(10000));
    let floor = render(&mut rt, 0, 255);
    assert_eq!(render(&mut rt, 3000, 255).get(4, 15), Color::new(0, 255, 0));

    // Replace the rule twice without a frame or new sample in between.
    for (comparison, expected) in [
        (Comparison::IsOff, Verdict::Fail),
        (Comparison::IsOn, Verdict::Pass),
    ] {
        doc.layers[2].show_when.as_mut().unwrap().conditions[0].comparison = comparison;
        let candidate = CompiledSetup::compile(&doc).unwrap();
        rt.reconfigure(
            candidate,
            &registry.snapshot(),
            &registry.events_since(0),
            Duration::from_secs(3),
        );
        assert_eq!(rt.signal_condition(PULSE).unwrap().result, expected);
        assert_eq!(
            rt.selected_appearance(PULSE).is_some(),
            expected == Verdict::Pass
        );
    }
    assert_eq!(render(&mut rt, 3000, 255), floor);
}

#[test]
fn battery_pulse_tracks_live_rate_changes_independently_of_frame_rate() {
    let mut fast = compile();
    let mut slow = compile();
    for tick in 0..=240 {
        let ms = tick * 1000 / 60;
        let level = if tick < 90 { 10000 } else { 0 };
        capture(&mut fast, ready(level), ready(10000));
        let frame = render(&mut fast, ms, 255);
        if tick % 2 == 0 {
            capture(&mut slow, ready(level), ready(10000));
            assert_eq!(render(&mut slow, ms, 255), frame);
        }
        if tick == 90 {
            assert!((146..=147).contains(&frame.get(4, 15).green));
        }
    }
}

#[test]
fn disabled_consumers_never_starve_enabled_inputs_or_create_demand() {
    let mut doc = battery();
    doc.layers[0].enabled = false;
    let mut rt = CompiledSetup::compile(&doc).unwrap();
    capture(&mut rt, ready(1000), ready(0));
    assert!(rt.selected_appearance(CRITICAL).is_some());
    assert!(rt.signal_condition(LOW).is_none());
    for l in &mut doc.layers {
        l.enabled = false;
    }
    let rt = CompiledSetup::compile(&doc).unwrap();
    assert_eq!(rt.requirements().metrics, Default::default());
}

#[test]
fn invalid_or_incompatible_rules_fail_before_activation() {
    let mut doc = battery();
    doc.layers[0].enabled = false;
    for rows in [
        vec![],
        vec![row("charging", Comparison::IsOff); 9],
        vec![row("absent", Comparison::IsOn)],
        vec![row("charge", Comparison::IsOn)],
        vec![row("charging", Comparison::Eq(Milli::new(0).unwrap()))],
        vec![row("charge", Comparison::Lt(Milli::new(15001).unwrap()))],
        vec![row("charge", Comparison::Gt(Milli::new(100010).unwrap()))],
    ] {
        doc.layers[0].show_when.as_mut().unwrap().conditions = rows;
        assert!(CompiledSetup::compile(&doc).is_err());
    }
    let mut doc = battery();
    doc.layers[0].renderer = Renderer::Solid { color: [1, 2, 3] };
    assert!(CompiledSetup::compile(&doc).is_err());
}

#[test]
fn condition_only_fields_share_caches_and_use_raw_values_with_three_valued_any() {
    let mut doc: SetupDocument =
        serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
    let weather: SetupDocument =
        serde_json::from_str(include_str!("../examples/temperature-wash.json")).unwrap();
    let mut api = weather.field_signals[0].clone();
    api.connection_id = "shared".into();
    api.field_id = "reading".into();
    let mut command = api.clone();
    command.provider = FieldProvider::Command;
    command.id = "disk".into();
    let group = ConditionGroup {
        mode: MatchMode::Any,
        conditions: vec![
            row("temperature", Comparison::Lt(Milli::new(-20000).unwrap())),
            row("disk", Comparison::Ne(Milli::new(0).unwrap())),
            row("temperature", Comparison::Gt(Milli::new(40000).unwrap())),
        ],
    };
    doc.layers[0].show_when = Some(group);
    doc.schema_version = doc.minimum_schema_version();
    let mut rt = CompiledSetup::compile_with_fields(&doc, &[api.clone(), command.clone()]).unwrap();
    let metrics = MetricSnapshot::single(Metric::CpuUsage, ready(5000));
    let mut calls = vec![];
    rt.set_readings(metrics, |provider, id| {
        calls.push(provider);
        assert_eq!(id, "shared");
        if provider == FieldProvider::Command {
            return None;
        }
        Some(FieldBatch {
            sequence: 1,
            age: Duration::ZERO,
            max_age: Duration::from_secs(2),
            fields: BTreeMap::from([(
                "reading".into(),
                FieldSample::Ready(Milli::new(-20001).unwrap()),
            )])
            .into(),
        })
    });
    assert_eq!(calls, [FieldProvider::Api, FieldProvider::Command]);
    let evidence = rt.signal_condition("meter").unwrap();
    assert_eq!(
        evidence.rows(),
        &[Verdict::Pass, Verdict::Unknown, Verdict::Fail]
    );
    assert_eq!(evidence.result, Verdict::Pass);
    assert!(rt.visualizations()["meter"].active);
    let registry = Registry::default();
    rt.observe(
        &registry.snapshot(),
        &registry.events_since(0),
        Duration::from_secs(2),
    );
    assert_eq!(
        rt.signal_condition("meter").unwrap().result,
        Verdict::Unknown
    );
    assert!(!rt.visualizations()["meter"].active);
    assert_eq!(render(&mut rt, 2000, 255), Frame::black());
    rt.set_preview_readings(|id| {
        (id == "disk").then(|| ReadingSample::Field(FieldSample::Ready(Milli::new(-1).unwrap())))
    });
    assert!(rt.visualizations()["meter"].active);
    rt.set_preview_readings(|_| None);
    assert!(!rt.visualizations()["meter"].active);
    doc.layers[0].enabled = false;
    let mut disabled = CompiledSetup::compile_with_fields(&doc, &[api, command]).unwrap();
    disabled.set_readings(metrics, |_, _| {
        panic!("disabled condition requested a cache")
    });
}

#[test]
fn explanations_distinguish_false_from_unknown_and_external_activation_is_still_required() {
    use underglow::scenarios::Scenario;
    let mut doc = battery();
    doc.layers[2].activation = Activation::WhileState {
        source: "pi".into(),
        instance: None,
        state: Some("working".into()),
    };
    let mut rt = CompiledSetup::compile(&doc).unwrap();
    let mut scenario = Scenario::default();
    rt.baseline(&scenario.snapshot(), scenario.now());
    capture(&mut rt, ready(4000), ready(10000));
    assert_eq!(rt.signal_condition(PULSE).unwrap().result, Verdict::Pass);
    assert!(rt.selected_appearance(PULSE).is_none());
    scenario.publish_state("pi", "a", "working", 1000).unwrap();
    rt.observe(
        &scenario.snapshot(),
        &scenario.events_since(0),
        scenario.now(),
    );
    assert!(rt.selected_appearance(PULSE).is_some());
    let info = DeviceInfo::synthetic_80he();
    let layout = KeyboardLayout::for_device(&info);
    let ctx = RenderContext {
        info: &info,
        layout: &layout,
        tick: 0,
        animation_seconds: 0.,
        brightness: 255,
        palette: Default::default(),
    };
    let snapshot = scenario.snapshot();
    let context = ExplanationContext {
        render: &ctx,
        snapshot: &snapshot,
        elapsed: Duration::ZERO,
        now: scenario.now(),
        mode: ExplanationMode::Live,
    };
    for (charging, status, reason) in [
        (
            ready(0),
            CoverageStatus::Inactive,
            "Signal condition is false",
        ),
        (
            MetricSample::STALE,
            CoverageStatus::InputUnavailable,
            "Waiting for a signal condition reading",
        ),
    ] {
        capture(&mut rt, ready(4000), charging);
        assert!(rt.selected_appearance(PULSE).is_none());
        let report = analyze_coverage(&rt, &context);
        assert_eq!(report.layers[2].status, status);
        assert!(report.layers[2].reason.contains(reason));
        assert!(!rt.diagnostics(&ctx)[2].active);
        assert!(rt.composition(&ctx, Duration::ZERO).is_empty());
    }
}

#[test]
fn hidden_threshold_tracks_bands_but_clears_after_losing_its_input() {
    let mut doc = battery();
    doc.layers.truncate(1);
    doc.layers[0].renderer = serde_json::from_value(json!({
        "kind":"threshold-indicator","signal_id":"charge",
        "threshold":{"bands":[{"value_milli":80000,"color":[255,170,0]}],"deadband_milli":2000}
    }))
    .unwrap();
    doc.layers[0].show_when.as_mut().unwrap().conditions = vec![row("charging", Comparison::IsOff)];
    let mut rt = CompiledSetup::compile(&doc).unwrap();
    capture(&mut rt, ready(8000), ready(10000));
    assert_eq!(render(&mut rt, 0, 255), Frame::black());
    capture(&mut rt, ready(7900), ready(0));
    assert_eq!(render(&mut rt, 1, 255).get(4, 15), Color::new(255, 170, 0));
    capture(&mut rt, MetricSample::STALE, ready(0));
    capture(&mut rt, ready(7900), ready(0));
    assert_eq!(render(&mut rt, 2, 255), Frame::black());
}

#[test]
fn v9_round_trips_all_operators_and_downgrades_only_after_the_last_group() {
    let mut doc = battery();
    let zero = Milli::new(0).unwrap();
    let group = doc.layers[0].show_when.as_mut().unwrap();
    group.mode = MatchMode::Any;
    use Comparison::*;
    group.conditions = [Lt(zero), Lte(zero), Gt(zero), Gte(zero), Eq(zero), Ne(zero)]
        .map(|op| row("charge", op))
        .into();
    group
        .conditions
        .extend([row("charging", IsOn), row("charging", IsOff)]);
    doc.layers[0].enabled = false;
    for layer in &mut doc.layers[1..] {
        layer.show_when = None;
    }
    assert_eq!(doc.minimum_schema_version(), 9);
    let wire = serde_json::to_value(&doc).unwrap();
    assert_eq!(wire["layers"][0]["show_when"]["match"], "any");
    assert_eq!(serde_json::from_value::<SetupDocument>(wire).unwrap(), doc);
    assert_eq!(
        SetupDocument::from_toml(&doc.to_toml().unwrap()).unwrap(),
        doc
    );
    doc.schema_version = 8;
    assert!(doc.validate().is_err());
    doc.layers[0].show_when = None;
    assert_eq!(doc.minimum_schema_version(), 8);
    doc.validate().unwrap();
    assert!(!doc.to_toml().unwrap().contains("show_when"));
    doc.schema_version = 9;
    assert!(doc.validate().is_err());
}

#[test]
fn invalid_condition_wire_never_silently_removes_or_changes_a_rule() {
    let mut raw = serde_json::to_value(battery()).unwrap();
    raw["layers"][0]["enabled"] = json!(false);
    let invalid = |doc: &Value| {
        assert!(
            serde_json::from_value::<SetupDocument>(doc.clone())
                .map_or(true, |doc| doc.validate().is_err()),
            "{doc}"
        );
    };
    for group in [
        Value::Null,
        json!({}),
        json!({"match":"all","conditions":[]}),
        json!({"match":"and","conditions":[{"signal_id":"charging","op":"is-on"}]}),
        json!({"match":"all","extra":true,"conditions":[{"signal_id":"charging","op":"is-on"}]}),
    ] {
        raw["layers"][0]["show_when"] = group;
        invalid(&raw);
    }
    for condition in [
        json!({"signal_id":"charge","op":"gt"}),
        json!({"signal_id":"charge","op":"lt","value_milli":null}),
        json!({"signal_id":"charge","op":"eq","value_milli":10.0}),
        json!({"signal_id":"charge","op":"ne","value_milli":-10}),
        json!({"signal_id":"charge","op":"lt","value_milli":1000000000001i64}),
        json!({"signal_id":"charging","op":"is-off","value_milli":null}),
        json!({"signal_id":"charging","op":"is-on","value_milli":0}),
        json!({"signal_id":"charging","op":"is-on","extra":"ignored?"}),
        json!({"signal_id":"charging","op":"maybe"}),
    ] {
        raw["layers"][0]["show_when"] = json!({"match":"all","conditions":[condition]});
        invalid(&raw);
    }
}

#[test]
fn preview_evidence_preserves_order_health_and_activation_with_bounded_size() {
    let mut doc = battery();
    let mut rt = compile();
    capture(&mut rt, ready(2200), MetricSample::STALE);
    let frame = json!(rt.visualizations());
    let low = &frame[LOW];
    assert_eq!(low["health"], "ready");
    assert_eq!(low["active"], false);
    assert_eq!(low["activation_active"], true);
    assert_eq!(
        low["show_when"],
        json!({"result":"unknown","rows":[
            {"index":0,"signal_id":"charging","health":"stale","value_milli":null,"result":"unknown"},
            {"index":1,"signal_id":"charge","health":"ready","value_milli":22000,"result":"pass"},
            {"index":2,"signal_id":"charge","health":"ready","value_milli":22000,"result":"pass"}
        ]})
    );
    let mut layer = doc.layers.pop().unwrap();
    let id = "x".repeat(128);
    doc.signals[1].id = id.clone();
    layer.show_when.as_mut().unwrap().conditions = vec![row(&id, Comparison::IsOn); 8];
    doc.layers = (0..underglow::setup::MAX_LAYERS)
        .map(|i| {
            let mut next = layer.clone();
            next.id = format!("{i:0128}");
            next
        })
        .collect();
    let mut rt = CompiledSetup::compile(&doc).unwrap();
    capture(&mut rt, ready(10000), ready(10000));
    let bytes = serde_json::to_vec(&rt.visualizations()).unwrap();
    assert!(bytes.len() < underglow::control::MAX_FRAME_BYTES as usize / 2);
}

#[test]
fn edited_group_hits_only_the_light_bar_at_custom_boundaries() {
    // Build the expected document independently from the published fixture.
    let fixture: Value =
        serde_json::from_str(include_str!("../docs/phase-12/battery-edits.json")).unwrap();
    let mut doc: Value =
        serde_json::from_str(include_str!("../docs/phase-12/battery-status.v10.json")).unwrap();
    for layer in doc["layers"].as_array_mut().unwrap() {
        layer["target"] = fixture["edit"]["target"].clone();
        let changes = &fixture["expected_changes"][layer["id"].as_str().unwrap()];
        for row in layer["show_when"]["conditions"].as_array_mut().unwrap() {
            if row["signal_id"] == "charge" {
                row["value_milli"] = changes[row["op"].as_str().unwrap()].clone();
            }
        }
    }
    let expected: SetupDocument = serde_json::from_value(doc).unwrap();
    let mut doc: SetupDocument =
        serde_json::from_str(include_str!("../docs/phase-12/battery-status.v10.json")).unwrap();
    let edit = &fixture["edit"];
    underglow::layer_groups::thresholds::battery(
        &mut doc,
        edit["id"].as_str().unwrap(),
        edit["critical_milli"].as_i64().unwrap(),
        edit["warning_milli"].as_i64().unwrap(),
        Some(&serde_json::from_value(edit["target"].clone()).unwrap()),
    )
    .unwrap();
    assert_eq!(doc, expected);
    let mut grouped = CompiledSetup::compile(&doc).unwrap();
    let mut mix: SetupDocument =
        serde_json::from_str(include_str!("../examples/temperature-wash.json")).unwrap();
    let cpu: SetupDocument =
        serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
    mix.layers.extend(cpu.layers);
    mix.signals.extend(cpu.signals);
    let weather = |id: &str| {
        (id == "temperature")
            .then(|| ReadingSample::Field(FieldSample::Ready(Milli::new(4800).unwrap())))
    };
    let mut reference = CompiledSetup::compile(&mix).unwrap();
    reference.set_preview_readings(weather);
    capture(
        &mut reference,
        MetricSample::UNAVAILABLE,
        MetricSample::UNAVAILABLE,
    );
    let baseline = render(&mut reference, 0, 255);
    mix.layers.extend(doc.layers.clone());
    mix.signals.extend(doc.signals.clone());
    mix.layer_groups = doc.layer_groups.clone();
    mix.schema_version = mix.minimum_schema_version();
    let mut overlay = CompiledSetup::compile(&mix).unwrap();
    overlay.set_preview_readings(weather);
    let mut plain = doc.clone();
    plain.layer_groups.clear();
    plain.schema_version = plain.minimum_schema_version();
    let mut flat = CompiledSetup::compile(&plain).unwrap();
    assert_eq!(grouped.requirements(), flat.requirements());
    assert!(grouped.requirements().light_bar);
    for (index, case) in fixture["cases"].as_array().unwrap().iter().enumerate() {
        let sample = |key: &str| {
            case[key]
                .as_u64()
                .map_or(MetricSample::UNAVAILABLE, |n| ready(n as u16))
        };
        for setup in [&mut grouped, &mut flat, &mut overlay] {
            capture(setup, sample("level_bp"), sample("charging_bp"));
        }
        for ms in [0, 450, 900] {
            let tick = index as u64 * 1000 + ms;
            let frame = render(&mut grouped, tick, 255);
            assert_eq!(frame, render(&mut flat, tick, 255));
            let combined = render(&mut overlay, tick, 255);
            assert_eq!(combined.light_bar(), frame.light_bar(), "{case}");
            let readings = grouped.visualizations();
            for id in [LOW, CRITICAL, PULSE] {
                assert_eq!(readings[id].active, case["active"] == id, "{case}");
            }
            match case["active"].as_str() {
                Some(PULSE) => {
                    assert_eq!(json!(readings[PULSE])["period_ms"], case["period_ms"]);
                    assert!(frame.light_bar().is_some());
                }
                Some(LOW) => assert_eq!(frame.light_bar(), Some(Color::new(255, 170, 0))),
                Some(CRITICAL) => assert_eq!(frame.light_bar(), Some(Color::new(255, 35, 35))),
                _ => assert_eq!(frame.light_bar(), None),
            }
            for r in 0..6 {
                for c in 0..21 {
                    assert_eq!(frame.get(r, c), Color::BLACK);
                    assert_eq!(combined.get(r, c), baseline.get(r, c), "{case} at {r},{c}");
                }
            }
        }
    }
}
