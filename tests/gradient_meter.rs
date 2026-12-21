//! Hardware-free acceptance of the shared renderer, including all physical gaps.
use serde_json::{Value, json};
use std::time::Duration;
use underglow::device::DeviceInfo;
use underglow::explanations::{
    CoverageStatus, ExplanationContext, ExplanationMode, analyze_coverage,
};
use underglow::external::Registry;
use underglow::layer_runtime::CompiledSetup;
use underglow::layout::KeyboardLayout;
use underglow::meter::{Health, MetricSample, MetricSnapshot};
use underglow::render::{Color, Frame, RenderContext};
use underglow::setup::{BlendMode, Metric, Renderer, SetupDocument, Target};
use underglow::setup_library::SetupLibrary;
use underglow::setup_sharing::{Format, ImportPreview, export_document};

const FIXTURE: &str = include_str!("../examples/cpu-meter.json");
#[path = "fixtures/dashboard.rs"]
mod dashboard;
use dashboard::RAMP;

#[test]
fn dashboard_preserves_lower_layers_across_provider_changes() {
    let mut runtime = CompiledSetup::compile(&dashboard::document()).unwrap();
    for brightness in [128, 255] {
        with_context(brightness, |ctx| {
            runtime.validate_device(ctx.info).unwrap();
            for case in dashboard::cases(brightness) {
                runtime.set_metric_snapshot(case.snapshot);
                assert_eq!(
                    runtime.render(ctx, Duration::ZERO).as_bytes(),
                    case.expected.as_bytes()
                );
                for ((id, metric), count) in dashboard::ROWS.into_iter().zip(case.counts) {
                    let reading = runtime.meter_reading(id).unwrap();
                    let sample = case.snapshot.get(metric).sample;
                    assert_eq!(reading.health, sample.health());
                    assert_eq!(reading.normalized_bp, sample.value_bp());
                    assert_eq!(reading.lit_count, count);
                }
            }
        });
    }
}

fn cpu(sample: MetricSample) -> MetricSnapshot {
    MetricSnapshot::single(Metric::CpuUsage, sample)
}

fn fixture() -> SetupDocument {
    serde_json::from_str(FIXTURE).unwrap()
}

fn with_background() -> SetupDocument {
    let mut doc = fixture();
    let mut base = doc.layers[0].clone();
    base.id = "base".into();
    base.target = Target::Whole {};
    base.renderer = Renderer::Solid {
        color: [37, 49, 71],
    };
    doc.layers.insert(0, base);
    doc
}

fn with_context(brightness: u8, test: impl FnOnce(&RenderContext<'_>)) {
    let info = DeviceInfo::synthetic_80he();
    let layout = KeyboardLayout::for_device(&info);
    test(&RenderContext {
        info: &info,
        layout: &layout,
        brightness,
        palette: Default::default(),
        tick: 0,
        animation_seconds: 0.0,
    });
}

#[test]
fn golden_frames_are_fixed_in_physical_order_and_transparent_elsewhere() {
    let mut doc = with_background();
    let Target::Selection { keys, .. } = &mut doc.layers[1].target else {
        unreachable!()
    };
    keys.reverse();
    keys[0] = "f12".into();
    let mut runtime = CompiledSetup::compile(&doc).unwrap();
    for brightness in [0, 128, 255] {
        with_context(brightness, |ctx| {
            runtime.validate_device(ctx.info).unwrap();
            for (bp, lit) in [
                (0, 0),
                (833, 0),
                (834, 1),
                (2500, 3),
                (5000, 6),
                (7500, 9),
                (9999, 11),
                (10000, 12),
            ] {
                runtime.set_metric_snapshot(cpu(MetricSample::ready(bp).unwrap()));
                let mut expected = Frame::black();
                for key in ctx.layout.keys() {
                    expected.set_coord(key.coord, Color::new(37, 49, 71).scale(brightness));
                }
                // Hard-code the SDK cells so the test cannot inherit a mapping bug.
                for (index, &[r, g, b]) in RAMP.iter().take(lit).enumerate() {
                    expected.set(0, index + 2, Color::new(r, g, b).scale(brightness));
                }
                let frame = runtime.render(ctx, Duration::ZERO);
                assert_eq!(
                    frame.as_bytes(),
                    expected.as_bytes(),
                    "bp={bp}, brightness={brightness}"
                );
                assert_eq!(runtime.render(ctx, Duration::from_secs(300)), frame);
                assert_eq!(runtime.meter_reading("meter").unwrap().lit_count, lit);
                let diagnostics = runtime.diagnostics(ctx);
                assert_eq!(diagnostics[1].targeted_keys, 12);
                assert_eq!(diagnostics[1].visible_keys, lit);
            }
        });
    }
    let mut wrong = DeviceInfo::synthetic_80he();
    wrong.max_columns = 16;
    assert!(runtime.validate_device(&wrong).is_err());
}

#[test]
fn missing_input_clears_only_meter_and_is_distinct_from_zero() {
    let mut runtime = CompiledSetup::compile(&with_background()).unwrap();
    assert!(MetricSample::ready(10_001).is_err());
    with_context(255, |ctx| {
        let snapshot = Registry::default().snapshot();
        let context = ExplanationContext {
            render: ctx,
            elapsed: Duration::ZERO,
            now: Duration::ZERO,
            snapshot: &snapshot,
            mode: ExplanationMode::Scenario,
        };
        let base = runtime.render(ctx, Duration::ZERO);
        for (sample, health) in [
            (MetricSample::WARMING, Health::Warming),
            (MetricSample::STALE, Health::Stale),
            (MetricSample::UNAVAILABLE, Health::Unavailable),
        ] {
            runtime.set_metric_snapshot(cpu(MetricSample::ready(5000).unwrap()));
            let report = analyze_coverage(&runtime, &context);
            assert_eq!(report.layers[1].visible.len(), 6);
            assert_eq!(report.layers[0].obscured.len(), 6);
            assert_eq!(report.frame, runtime.render(ctx, Duration::ZERO));
            runtime.set_metric_snapshot(cpu(sample));
            let reading = runtime.inspect_layers(ctx)[1].meter.unwrap();
            assert_eq!(reading.health, health);
            assert_eq!(reading.value_bp, None);
            assert_eq!(reading.normalized_bp, None);
            let report = analyze_coverage(&runtime, &context);
            assert_eq!(report.layers[1].status, CoverageStatus::InputUnavailable);
            assert_eq!(report.frame, base);
        }
        runtime.set_metric_snapshot(cpu(MetricSample::ready(0).unwrap()));
        let reading = runtime.meter_reading("meter").unwrap();
        assert_eq!(reading.health, Health::Ready);
        assert_eq!(reading.value_bp, Some(0));
        assert_eq!(
            analyze_coverage(&runtime, &context).layers[1].status,
            CoverageStatus::Transparent
        );
    });
}

#[test]
fn disabling_the_last_meter_clears_its_observation_across_edits() {
    let mut doc = fixture();
    let mut runtime = CompiledSetup::compile(&doc).unwrap();
    runtime.set_metric_snapshot(cpu(MetricSample::ready(5000).unwrap()));
    let registry = Registry::default();
    for enabled in [false, true] {
        doc.layers[0].enabled = enabled;
        runtime.reconfigure(
            CompiledSetup::compile(&doc).unwrap(),
            &registry.snapshot(),
            &registry.events_since(runtime.event_cursor()),
            Duration::ZERO,
        );
        assert_eq!(
            runtime.requirements().metrics.contains(Metric::CpuUsage),
            enabled
        );
        let reading = runtime.meter_reading("meter").unwrap();
        assert_eq!(reading.health, Health::Unavailable);
        assert_eq!(reading.value_bp, None);
    }
}

#[test]
fn one_sample_can_drive_distinct_ranges_without_rounding_coverage_up() {
    let mut doc = fixture();
    let mut range = doc.signals[0].clone();
    range.id = "high".into();
    range.name = "High load".into();
    range.min_bp = 5000;
    range.max_bp = 9000;
    doc.signals.push(range);
    let mut layer = doc.layers[0].clone();
    layer.id = "high-meter".into();
    if let Renderer::GradientMeter { signal_id, .. } = &mut layer.renderer {
        *signal_id = "high".into();
    }
    doc.layers.push(layer);
    let mut runtime = CompiledSetup::compile(&doc).unwrap();
    for (raw, normalized, count) in [
        (4000, 0, 0),
        (5000, 0, 0),
        (5333, 833, 0),
        (7000, 5000, 6),
        (8999, 9998, 11),
        (9500, 10000, 12),
    ] {
        runtime.set_metric_snapshot(cpu(MetricSample::ready(raw).unwrap()));
        let reading = runtime.meter_reading("high-meter").unwrap();
        assert_eq!(reading.signal_id, "high");
        assert_eq!(reading.signal_name, "High load");
        assert_eq!(reading.value_bp, Some(raw));
        assert_eq!(reading.normalized_bp, Some(normalized));
        assert_eq!(reading.lit_count, count);
        assert_eq!(
            runtime.meter_reading("meter").unwrap().normalized_bp,
            Some(raw)
        );
    }
}

#[test]
fn brightness_opacity_add_and_cap_run_once() {
    let mut doc = with_background();
    doc.layers[1].brightness = 128;
    doc.layers[1].opacity = 128;
    doc.layers[1].blend = BlendMode::Add;
    with_context(128, |ctx| {
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        runtime.set_metric_snapshot(cpu(MetricSample::ready(2500).unwrap()));
        let frame = runtime.render(ctx, Duration::ZERO);
        assert_eq!(frame.get(0, 2), Color::new(24, 51, 59));
        assert_eq!(frame.get(0, 5), Color::new(18, 24, 35));
        doc.layers[1].brightness = 255;
        doc.layers[1].opacity = 255;
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        runtime.set_metric_snapshot(cpu(MetricSample::ready(10000).unwrap()));
        assert_eq!(
            runtime.render(ctx, Duration::ZERO).get(0, 13),
            Color::new(128, 63, 83)
        );
    });
}

#[test]
fn v2_round_trips_in_mixed_libraries_without_changing_v1_or_public_sharing() {
    let doc = fixture();
    let toml = doc.to_toml().unwrap();
    assert_eq!(SetupDocument::from_toml(&toml).unwrap(), doc);
    let v1 = SetupDocument::from_toml(include_str!("../examples/layer-setup.toml")).unwrap();
    assert!(!v1.to_toml().unwrap().contains("signals"));
    assert!(serde_json::to_value(&v1).unwrap().get("signals").is_none());
    let library = SetupLibrary {
        documents: vec![v1, doc.clone()],
        ..Default::default()
    };
    library.validate().unwrap();
    let encoded = serde_json::to_vec(&library).unwrap();
    assert_eq!(
        serde_json::from_slice::<SetupLibrary>(&encoded).unwrap(),
        library
    );
    for (format, input) in [
        (Format::Toml, toml.as_bytes()),
        (Format::Json, FIXTURE.as_bytes()),
    ] {
        assert!(export_document(&doc, format).is_err());
        assert!(ImportPreview::parse(input, format).is_err());
    }
}

#[test]
fn malformed_meters_are_rejected_before_render_even_when_disabled() {
    let original: Value = serde_json::from_str(FIXTURE).unwrap();
    let mut duplicate = original["signals"][0].clone();
    duplicate["name"] = json!("New name");
    for (path, value) in [
        ("/schema_version", json!(1)),
        ("/schema_version", json!(3)),
        ("/signals", json!([original["signals"][0], duplicate])),
        ("/signals", json!(vec![original["signals"][0].clone(); 17])),
        ("/signals/0/id", json!("bad id")),
        ("/signals/0/name", json!("  ")),
        ("/signals/0/metric", json!("memory")),
        ("/signals/0/source", json!("cli")),
        ("/signals/0/min_bp", json!(-1)),
        ("/signals/0/min_bp", json!(10000)),
        ("/signals/0/max_bp", json!(10001)),
        ("/signals/0/max_bp", json!(0)),
        ("/layers/0/renderer/signal_id", json!("missing")),
        ("/layers/0/renderer/colors", json!([[1, 2, 3], [4, 5, 6]])),
        ("/layers/0/renderer/colors/0/1", json!(256)),
        ("/layers/0/target/keys/0", json!("f2")),
        ("/layers/0/target", json!({"kind":"whole"})),
    ] {
        let mut candidate = original.clone();
        candidate["layers"][0]["enabled"] = json!(false);
        *candidate.pointer_mut(path).unwrap() = value;
        if let Ok(doc) = serde_json::from_value::<SetupDocument>(candidate) {
            assert!(CompiledSetup::compile(&doc).is_err(), "{path}");
        }
    }
    let mut doc = original.clone();
    doc["layers"][0]["target"]["zones"] = json!(["function"]);
    assert!(
        serde_json::from_value::<SetupDocument>(doc)
            .unwrap()
            .validate()
            .is_err()
    );
    let mut doc = fixture();
    doc.layers[0].transition.duration_ms = 100;
    assert!(doc.validate().unwrap_err().contains("transition"));
    let mut doc = original.clone();
    doc["layers"][0]["variants"] = json!([{"id":"test", "name":"Test", "activation":{"kind":"always"}, "renderer":original["layers"][0]["renderer"]}]);
    let mut model: SetupDocument = serde_json::from_value(doc).unwrap();
    assert!(model.validate().unwrap_err().contains("variants"));
    model.layers[0].renderer = Renderer::Solid { color: [0; 3] };
    assert!(model.validate().unwrap_err().contains("variant test"));
}

#[test]
fn adding_a_meter_preserves_existing_layers_and_signal_references_across_renames() {
    use underglow::setup_edits::replace_setup;
    use underglow::setup_library::{Starter, starter};

    let mut original = starter(Starter::MatrixPi, "desk".into(), "Desk".into()).unwrap();
    original.layers[1].transition.duration_ms = 250;
    original
        .groups
        .insert("extras".into(), vec!["F1".into(), "F4".into()]);
    let mut draft = original.clone();
    let meter = fixture();
    draft.schema_version = meter.schema_version;
    draft.signals = meter.signals;
    draft.layers.extend(meter.layers);
    let upgraded = replace_setup(Some(&original), original.revision, &draft).unwrap();
    assert_eq!(upgraded.layers[..original.layers.len()], original.layers);
    assert_eq!(upgraded.groups, original.groups);
    draft.signals[0].name = "Processor load".into();
    let renamed = replace_setup(Some(&upgraded), upgraded.revision, &draft).unwrap();
    let runtime = CompiledSetup::compile(&renamed).unwrap();
    let reading = runtime.meter_reading("meter").unwrap();
    assert_eq!(
        (reading.signal_id, reading.signal_name),
        ("load", "Processor load")
    );
    draft.signals[0].id = "different".into();
    assert!(
        replace_setup(Some(&renamed), renamed.revision, &draft)
            .unwrap_err()
            .contains("renderer.signal_id")
    );
    assert_eq!(renamed.layers, upgraded.layers);
}

#[test]
fn custom_targets_fill_in_physical_order_across_rows_and_matrix_gaps() {
    let mut doc = fixture();
    for keys in [vec!["ArrowRight", "A", "W", "F12"], vec!["Space"]] {
        let Target::Selection { keys: names, .. } = &mut doc.layers[0].target else {
            unreachable!()
        };
        *names = keys.iter().copied().map(String::from).collect();
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        with_context(255, |ctx| {
            for bp in [0, 2500, 5000, 9999, 10000] {
                let n = usize::from(bp) * keys.len() / 10000;
                runtime.set_metric_snapshot(cpu(MetricSample::ready(bp).unwrap()));
                let frame = runtime.render(ctx, Duration::ZERO);
                assert_eq!(runtime.meter_reading("meter").unwrap().lit_count, n);
                let mut expected = Frame::black();
                if keys.len() == 1 {
                    if n == 1 {
                        expected.set(5, 6, Color::new(246, 79, 97));
                    }
                } else {
                    for (i, (row, col)) in [(0, 13), (2, 2), (3, 1), (5, 16)]
                        .into_iter()
                        .take(n)
                        .enumerate()
                    {
                        let [r, g, b] = underglow::ripple::color_gradient(
                            &[RAMP[0], [250, 189, 62], RAMP[11]],
                            (85 * i) as u8,
                        );
                        expected.set(row, col, Color::new(r, g, b));
                    }
                }
                assert_eq!(frame, expected);
            }
        });
    }
}

#[test]
fn v3_system_metrics_round_trip_and_render_without_changing_legacy_versions() {
    use underglow::meter::MetricObservation;
    use underglow::setup::SystemProvider;
    let mut doc: SetupDocument =
        serde_json::from_str(include_str!("../examples/system-dashboard.json")).unwrap();
    let mut charging = doc.signals[2].clone();
    charging.id = "charging".into();
    charging.metric = Metric::BatteryCharging;
    doc.signals.push(charging);
    let mut indicator = doc.layers[2].clone();
    indicator.id = "indicator".into();
    if let Renderer::GradientMeter { signal_id, .. } = &mut indicator.renderer {
        *signal_id = "charging".into();
    }
    if let Target::Selection { keys, .. } = &mut indicator.target {
        *keys = vec!["Space".into()];
    }
    doc.layers.push(indicator);
    let toml = doc.to_toml().unwrap();
    assert_eq!(SetupDocument::from_toml(&toml).unwrap(), doc);
    assert_eq!(doc.minimum_schema_version(), 3);
    assert_eq!(Metric::BatteryLevel.provider(), SystemProvider::Battery);
    assert_eq!(Metric::BatteryCharging.provider(), SystemProvider::Battery);
    assert_eq!(Metric::BatteryCharging.max_age(), Duration::from_secs(15));
    let v1 = SetupDocument::from_toml(include_str!("../examples/layer-setup.toml")).unwrap();
    let library = SetupLibrary {
        documents: vec![v1, fixture(), doc.clone()],
        ..Default::default()
    };
    library.validate().unwrap();
    assert_eq!(
        serde_json::from_value::<SetupLibrary>(json!(library)).unwrap(),
        library
    );
    for (format, bytes) in [
        (Format::Toml, toml.into_bytes()),
        (Format::Json, serde_json::to_vec(&doc).unwrap()),
    ] {
        assert!(export_document(&doc, format).is_err());
        assert!(ImportPreview::parse(&bytes, format).is_err());
    }

    let mut runtime = CompiledSetup::compile(&doc).unwrap();
    for (charging, health, lit) in [
        (0, Health::Ready, 0),
        (10000, Health::Ready, 1),
        (5000, Health::Unavailable, 0),
    ] {
        let metrics = MetricSnapshot::capture(runtime.requirements().metrics, |metric| {
            let bp = match metric {
                Metric::CpuUsage => 5000,
                Metric::MemoryUsage => 6000,
                Metric::BatteryLevel => 7500,
                Metric::BatteryCharging => charging,
            };
            MetricObservation {
                sample: MetricSample::ready(bp).unwrap(),
                ..Default::default()
            }
        });
        runtime.set_metric_snapshot(metrics);
        for (id, expected) in [
            ("cpu-row", 6),
            ("ram-row", 6),
            ("battery-arrows", 3),
            ("indicator", lit),
        ] {
            assert_eq!(runtime.meter_reading(id).unwrap().lit_count, expected);
        }
        assert_eq!(runtime.meter_reading("indicator").unwrap().health, health);
    }
}

#[test]
fn schema_depends_on_every_definition_even_without_active_consumers() {
    let mut doc = fixture();
    let mut extra = doc.signals[0].clone();
    extra.id = "extra".into();
    doc.signals.push(extra);
    for &metric in Metric::ALL {
        doc.signals[1].metric = metric;
        let version = if metric == Metric::CpuUsage { 2 } else { 3 };
        assert_eq!(doc.minimum_schema_version(), version);
        for v in 1..=4 {
            doc.schema_version = v;
            assert_eq!(doc.validate().is_ok(), v == version, "{metric:?} v{v}");
        }
    }
    doc.schema_version = 3;
    doc.signals[1].metric = Metric::BatteryCharging;
    for (min, max) in [(1, 10000), (0, 9999), (0, 0)] {
        doc.signals[1].min_bp = min;
        doc.signals[1].max_bp = max;
        assert!(doc.validate().is_err());
    }
    let mut invalid = json!(doc);
    invalid["signals"][1]["metric"] = json!("battery.unknown");
    assert!(serde_json::from_value::<SetupDocument>(invalid).is_err());
    doc.signals.clear();
    doc.layers.clear();
    assert_eq!(doc.minimum_schema_version(), 1);
    assert!(doc.validate().is_err());
}
