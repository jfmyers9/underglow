//! Phase 11.1 uses only in-memory rules. The proposed setup is a design
//! fixture, deliberately not accepted by the persisted setup reader.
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

type Rules = BTreeMap<String, ConditionGroup>;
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

fn battery() -> (SetupDocument, Rules) {
    let mut raw: Value = serde_json::from_str(include_str!(
        "../docs/phase-11/battery-context.proposed.json"
    ))
    .unwrap();
    assert!(serde_json::from_value::<SetupDocument>(raw.clone()).is_err());
    let mut rules = Rules::new();
    for layer in raw["layers"].as_array_mut().unwrap() {
        let spec = layer.as_object_mut().unwrap().remove("show_when").unwrap();
        assert_eq!(spec["match"], "all");
        let conditions = spec["conditions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                let n = || Milli::new(r["value_milli"].as_i64().unwrap()).unwrap();
                row(
                    r["signal_id"].as_str().unwrap(),
                    match r["op"].as_str().unwrap() {
                        "lt" => Comparison::Lt(n()),
                        "gte" => Comparison::Gte(n()),
                        "is-off" => Comparison::IsOff,
                        "is-on" => Comparison::IsOn,
                        op => panic!("unexpected fixture operator {op}"),
                    },
                )
            })
            .collect();
        rules.insert(
            layer["id"].as_str().unwrap().into(),
            ConditionGroup {
                mode: MatchMode::All,
                conditions,
            },
        );
    }
    raw["schema_version"] = json!(8);
    (serde_json::from_value(raw).unwrap(), rules)
}

fn compile() -> CompiledSetup {
    let (doc, rules) = battery();
    CompiledSetup::compile_with_conditions(&doc, &[], &rules).unwrap()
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
    assert!(rt.requirements().metrics.contains(Metric::BatteryCharging));
    for charging in [0, 10000] {
        for level in 0..=10000 {
            capture(&mut rt, ready(level), ready(charging));
            let expected = match (charging, level) {
                (10000, _) => Some(PULSE),
                (_, 0..1500) => Some(CRITICAL),
                (_, 1500..3000) => Some(LOW),
                _ => None,
            };
            for id in [PULSE, LOW, CRITICAL] {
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
    let (battery, rules) = battery();
    base.layers.extend(battery.layers);
    base.signals.extend(battery.signals);
    base.schema_version = 8;
    let mut rt = CompiledSetup::compile_with_conditions(&base, &[], &rules).unwrap();
    rt.set_preview_readings(weather);
    for case in cases {
        for missing in [
            MetricSample::UNAVAILABLE,
            MetricSample::WARMING,
            MetricSample::STALE,
        ] {
            let sample = |key: &str| case[key].as_u64().map_or(missing, |v| ready(v as u16));
            capture(&mut rt, sample("level_bp"), sample("charging_bp"));
            let frame = render(&mut rt, 0, 255);
            let v = rt.visualizations();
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
    let (doc, mut rules) = battery();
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
        rules.get_mut(PULSE).unwrap().conditions[0].comparison = comparison;
        let candidate = CompiledSetup::compile_with_conditions(&doc, &[], &rules).unwrap();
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
    let (mut doc, rules) = battery();
    doc.layers[0].enabled = false;
    let mut rt = CompiledSetup::compile_with_conditions(&doc, &[], &rules).unwrap();
    capture(&mut rt, ready(1000), ready(0));
    assert!(rt.selected_appearance(CRITICAL).is_some());
    assert!(rt.signal_condition(LOW).is_none());
    for l in &mut doc.layers {
        l.enabled = false;
    }
    let rt = CompiledSetup::compile_with_conditions(&doc, &[], &rules).unwrap();
    assert_eq!(rt.requirements().metrics, Default::default());
}

#[test]
fn invalid_or_incompatible_rules_fail_before_activation() {
    let (mut doc, mut rules) = battery();
    doc.layers[0].enabled = false;
    let invalid =
        |rules: &Rules| assert!(CompiledSetup::compile_with_conditions(&doc, &[], rules).is_err());
    for rows in [
        vec![],
        vec![row("charging", Comparison::IsOff); 9],
        vec![row("absent", Comparison::IsOn)],
        vec![row("charge", Comparison::IsOn)],
        vec![row("charging", Comparison::Eq(Milli::new(0).unwrap()))],
        vec![row("charge", Comparison::Lt(Milli::new(15001).unwrap()))],
        vec![row("charge", Comparison::Gt(Milli::new(100010).unwrap()))],
    ] {
        rules.get_mut(LOW).unwrap().conditions = rows;
        invalid(&rules);
    }
    let group = rules.remove(CRITICAL).unwrap();
    rules.clear();
    rules.insert("absent".into(), group.clone());
    invalid(&rules);
    doc.layers[0].renderer = Renderer::Solid { color: [1, 2, 3] };
    assert!(
        CompiledSetup::compile_with_conditions(&doc, &[], &Rules::from([(LOW.into(), group)]))
            .is_err()
    );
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
    let rules = Rules::from([("meter".into(), group)]);
    let mut rt =
        CompiledSetup::compile_with_conditions(&doc, &[api.clone(), command.clone()], &rules)
            .unwrap();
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
    let mut disabled =
        CompiledSetup::compile_with_conditions(&doc, &[api, command], &rules).unwrap();
    disabled.set_readings(metrics, |_, _| {
        panic!("disabled condition requested a cache")
    });
}

#[test]
fn explanations_distinguish_false_from_unknown_and_external_activation_is_still_required() {
    use underglow::scenarios::Scenario;
    let (mut doc, rules) = battery();
    doc.layers[2].activation = Activation::WhileState {
        source: "pi".into(),
        instance: None,
        state: Some("working".into()),
    };
    let mut rt = CompiledSetup::compile_with_conditions(&doc, &[], &rules).unwrap();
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
    let (mut doc, mut rules) = battery();
    doc.layers.truncate(1);
    doc.schema_version = 7;
    doc.layers[0].renderer = serde_json::from_value(json!({
        "kind":"threshold-indicator","signal_id":"charge",
        "threshold":{"bands":[{"value_milli":80000,"color":[255,170,0]}],"deadband_milli":2000}
    }))
    .unwrap();
    rules.retain(|id, _| id == LOW);
    rules.get_mut(LOW).unwrap().conditions = vec![row("charging", Comparison::IsOff)];
    let mut rt = CompiledSetup::compile_with_conditions(&doc, &[], &rules).unwrap();
    capture(&mut rt, ready(8000), ready(10000));
    assert_eq!(render(&mut rt, 0, 255), Frame::black());
    capture(&mut rt, ready(7900), ready(0));
    assert_eq!(render(&mut rt, 1, 255).get(4, 15), Color::new(255, 170, 0));
    capture(&mut rt, MetricSample::STALE, ready(0));
    capture(&mut rt, ready(7900), ready(0));
    assert_eq!(render(&mut rt, 2, 255), Frame::black());
}
