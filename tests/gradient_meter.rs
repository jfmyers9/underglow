//! Hardware-free acceptance of the shared renderer, including all physical gaps.
#[path = "fixtures/activity_setup.rs"]
mod activity_setup;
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
                    expected.set(0, index + 1, Color::new(r, g, b).scale(brightness));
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
        assert_eq!(frame.get(0, 1), Color::new(24, 51, 59));
        assert_eq!(frame.get(0, 4), Color::new(18, 24, 35));
        doc.layers[1].brightness = 255;
        doc.layers[1].opacity = 255;
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        runtime.set_metric_snapshot(cpu(MetricSample::ready(10000).unwrap()));
        assert_eq!(
            runtime.render(ctx, Duration::ZERO).get(0, 12),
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

    let mut original = activity_setup::setup("desk".into(), "Desk".into()).unwrap();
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
                    for (i, (row, col)) in [(0, 12), (2, 2), (3, 1), (5, 16)]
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

mod numeric {
    use super::dashboard::weather::{self, Provider};
    use super::*;
    use std::sync::Arc;
    use underglow::meter::{FieldSample, Milli, NumericRange, ReadingSample, UnavailableReason};

    fn ready(value: i64) -> FieldSample {
        FieldSample::Ready(Milli::new(value).unwrap())
    }

    fn range(min: i64, max: i64) -> NumericRange {
        NumericRange::new(Milli::new(min).unwrap(), Milli::new(max).unwrap()).unwrap()
    }

    #[test]
    fn weather_and_cpu_match_every_cell_including_gaps_and_lower_layers() {
        let (doc, fields) = weather::mixed();
        let mut runtime = CompiledSetup::compile_with_fields(&doc, &fields).unwrap();
        for brightness in [128, 255] {
            with_context(brightness, |ctx| {
                runtime.validate_device(ctx.info).unwrap();
                for case in weather::cases(brightness) {
                    runtime.set_readings(cpu(MetricSample::ready(5000).unwrap()), |_, id| {
                        case.provider.read(id)
                    });
                    assert_eq!(
                        runtime.render(ctx, Duration::ZERO).as_bytes(),
                        case.expected.as_bytes()
                    );
                    // Inspect raw per-layer alpha before compositing, including
                    // matrix gaps, Escape and the key to the right of F12.
                    let layers = runtime.composition(ctx, Duration::ZERO);
                    let [temperature, humidity, rain] = case.counts;
                    let arrows = [(4, 15), (5, 14), (5, 15), (5, 16)];
                    for row in 0..underglow::render::MAX_ROWS {
                        for col in 0..underglow::render::MAX_COLUMNS {
                            let covered = [
                                row == 0 && (1..=temperature).contains(&col),
                                row == 1 && (1..=humidity).contains(&col),
                                arrows[..rain].contains(&(row, col)),
                            ];
                            for (layer, lit) in layers[1..4].iter().zip(covered) {
                                assert_eq!(
                                    layer.frame.alpha(row, col),
                                    if lit { 255 } else { 0 },
                                    "({row},{col})"
                                );
                            }
                        }
                    }
                    for (field, count) in fields.iter().zip(case.counts) {
                        let reading = runtime.meter_reading(&field.id).unwrap();
                        let FieldSample::Ready(raw) = case.provider.batch.fields[&field.field_id]
                        else {
                            unreachable!()
                        };
                        assert_eq!(reading.health, Health::Ready);
                        assert_eq!(reading.value_milli, Some(raw.get()));
                        assert_eq!(reading.unit, Some(field.unit.as_str()));
                        assert_eq!(reading.value_bp, None);
                        assert_eq!(reading.lit_count, count);
                        if raw.get() == 99999 {
                            assert_eq!(reading.normalized_bp, Some(10000));
                            assert_eq!(reading.lit_count, 9);
                        }
                    }
                    assert_eq!(case.provider.reads(), 1);
                    assert_eq!(
                        json!(runtime.meter_reading("cpu").unwrap()),
                        json!({
                            "signal_id":"load", "signal_name":"CPU usage", "health":"ready",
                            "value_bp":5000, "normalized_bp":5000, "lit_count":2
                        })
                    );
                }
            });
        }
    }

    #[test]
    fn one_receipt_supports_two_ranges_and_simulation_by_signal() {
        let (mut doc, mut fields) = weather::mixed();
        let mut second = fields[0].clone();
        second.id = "warm".into();
        second.range = range(0, 40000);
        fields.push(second);
        let mut duplicate = doc.layers[1].clone();
        duplicate.id = "copy".into();
        doc.layers.push(duplicate.clone());
        duplicate.id = "warm".into();
        let Renderer::GradientMeter { signal_id, .. } = &mut duplicate.renderer else {
            unreachable!()
        };
        *signal_id = "warm".into();
        doc.layers.push(duplicate);
        let mut runtime = CompiledSetup::compile_with_fields(&doc, &fields).unwrap();
        let provider = Provider::new([10000, 0, 0]);
        runtime.set_readings(Default::default(), |_, id| provider.read(id));
        let check = |rt: &CompiledSetup, expected| {
            for id in ["temperature", "copy"] {
                assert_eq!(rt.meter_reading(id).unwrap().normalized_bp, Some(expected));
            }
            assert_eq!(rt.meter_reading("warm").unwrap().normalized_bp, Some(2500));
        };
        check(&runtime, 5000);
        let mut lookups = 0;
        runtime.set_preview_readings(|id| {
            (id == "temperature").then(|| {
                lookups += 1;
                ReadingSample::Field(ready(-5000))
            })
        });
        assert_eq!(lookups, 1);
        check(&runtime, 1250);
        runtime.set_preview_readings(|_| None);
        check(&runtime, 5000);
        assert_eq!(provider.reads(), 1);
    }

    #[test]
    fn new_publications_replace_missing_or_invalid_siblings_and_expire_together() {
        let (doc, fields) = weather::mixed();
        let mut runtime = CompiledSetup::compile_with_fields(&doc, &fields).unwrap();
        let mut provider = Provider::new([10000, 95000, 500]);
        runtime.set_readings(Default::default(), |_, id| provider.read(id));
        provider.batch.sequence += 1;
        provider.batch.age = Duration::from_secs(899);
        let data = Arc::make_mut(&mut provider.batch.fields);
        data.remove("relative_humidity_2m");
        data.insert("temperature_2m".into(), ready(0));
        runtime.set_readings(Default::default(), |_, id| provider.read(id));
        assert_eq!(
            runtime.field_publication(underglow::meter::FieldProvider::Api, "berlin"),
            Some((2, Duration::from_secs(899)))
        );
        let temp = runtime.meter_reading("temperature").unwrap();
        assert_eq!(
            (temp.value_milli, temp.normalized_bp),
            (Some(0), Some(2500))
        );
        assert_eq!(
            runtime.meter_reading("humidity").unwrap().health,
            Health::Unavailable
        );
        assert_eq!(runtime.meter_reading("rain").unwrap().lit_count, 1);
        let registry = Registry::default();
        runtime.observe(
            &registry.snapshot(),
            &registry.events_since(0),
            Duration::from_secs(1),
        );
        for id in ["temperature", "rain"] {
            let reading = runtime.meter_reading(id).unwrap();
            assert_eq!(reading.health, Health::Stale);
            assert_eq!(reading.value_milli, None);
            assert_eq!(reading.lit_count, 0);
        }
        provider.batch.sequence += 1;
        provider.batch.age = Duration::ZERO;
        let data = Arc::make_mut(&mut provider.batch.fields);
        data.insert("relative_humidity_2m".into(), ready(0));
        data.insert(
            "precipitation".into(),
            FieldSample::Unavailable(UnavailableReason::IncompatibleUnits),
        );
        runtime.set_readings(Default::default(), |_, id| provider.read(id));
        assert_eq!(
            runtime.meter_reading("humidity").unwrap().health,
            Health::Ready
        );
        assert_eq!(
            runtime.meter_reading("rain").unwrap().health,
            Health::Unavailable
        );
        runtime.set_readings(Default::default(), |_, _| None);
        assert_eq!(
            runtime.field_publication(underglow::meter::FieldProvider::Api, "berlin"),
            None
        );
        assert_eq!(
            runtime.meter_reading("temperature").unwrap().health,
            Health::Unavailable
        );
    }

    #[test]
    fn demand_and_reconfiguration_follow_connection_and_field_identity() {
        let (mut doc, mut fields) = weather::mixed();
        let mut runtime = CompiledSetup::compile_with_fields(&doc, &fields).unwrap();
        let berlin = Provider::new([10000, 95000, 0]);
        let oslo = Provider::new([-5000, 40000, 1000]);
        runtime.set_readings(Default::default(), |_, id| berlin.read(id));
        let registry = Registry::default();
        let install = |runtime: &mut CompiledSetup, doc: &SetupDocument, fields: &[_]| {
            runtime.reconfigure(
                CompiledSetup::compile_with_fields(doc, fields).unwrap(),
                &registry.snapshot(),
                &registry.events_since(0),
                Duration::ZERO,
            );
        };
        fields[0].connection_id = "oslo".into();
        fields[1].field_id = "temperature_2m".into();
        fields[1].unit = "°C".into();
        fields[2].field_id = "other".into();
        install(&mut runtime, &doc, &fields);
        assert_eq!(
            runtime.meter_reading("temperature").unwrap().value_milli,
            None
        );
        assert_eq!(
            runtime.meter_reading("humidity").unwrap().value_milli,
            Some(10000)
        );
        assert_eq!(runtime.meter_reading("rain").unwrap().value_milli, None);
        runtime.set_readings(Default::default(), |_, id| match id {
            "berlin" => berlin.read(id),
            "oslo" => Some(oslo.batch.clone()),
            _ => unreachable!(),
        });
        assert_eq!(
            runtime.meter_reading("temperature").unwrap().value_milli,
            Some(-5000)
        );
        assert_eq!(
            runtime.meter_reading("humidity").unwrap().value_milli,
            Some(10000)
        );
        for layer in &mut doc.layers[1..4] {
            layer.enabled = false;
        }
        install(&mut runtime, &doc, &fields);
        runtime.set_readings(Default::default(), |_, _| {
            panic!("disabled field requested")
        });
        doc.layers[1].enabled = true;
        install(&mut runtime, &doc, &fields);
        assert_eq!(
            runtime.meter_reading("temperature").unwrap().health,
            Health::Unavailable
        );
    }

    #[test]
    fn custom_units_and_extreme_bounds_stay_in_memory_and_share_validation_limits() {
        let (doc, mut fields) = weather::mixed();
        assert!(CompiledSetup::compile(&doc).is_err());
        fields[0].unit = "m/s".into();
        fields[0].range = range(-Milli::LIMIT, Milli::LIMIT);
        let mut runtime = CompiledSetup::compile_with_fields(&doc, &fields).unwrap();
        for (value, count) in [
            (-Milli::LIMIT, 0),
            (-1, 5),
            (0, 6),
            (Milli::LIMIT - 1, 11),
            (Milli::LIMIT, 12),
        ] {
            let provider = Provider::new([value, 0, 0]);
            runtime.set_readings(Default::default(), |_, id| provider.read(id));
            let reading = runtime.meter_reading("temperature").unwrap();
            assert_eq!(reading.unit, Some("m/s"));
            assert_eq!(reading.value_milli, Some(value));
            assert_eq!(reading.lit_count, count);
        }
        let mut extra = fields[0].clone();
        extra.id = "load".into();
        fields.push(extra);
        assert!(CompiledSetup::compile_with_fields(&doc, &fields).is_err());
        fields.last_mut().unwrap().id = "extra".into();
        fields.last_mut().unwrap().unit = "bad\nunit".into();
        assert!(CompiledSetup::compile_with_fields(&doc, &fields).is_err());
        fields.pop();
        for i in 3..16 {
            let mut extra = fields[0].clone();
            extra.id = format!("extra-{i}");
            fields.push(extra);
        }
        assert!(CompiledSetup::compile_with_fields(&doc, &fields[..15]).is_ok());
        assert!(CompiledSetup::compile_with_fields(&doc, &fields).is_err());
    }
}

#[test]
fn v4_has_local_bindings_only_and_compiles_like_the_in_memory_meter() {
    let (mut doc, fields) = dashboard::weather::mixed();
    doc.field_signals = fields;
    doc.schema_version = doc.minimum_schema_version();
    assert_eq!(doc.schema_version, 4);
    let wire = serde_json::to_value(&doc).unwrap();
    assert_eq!(
        wire["signals"][1],
        json!({"id":"temperature","name":"temperature","source":"api","connection_id":"berlin","field_id":"temperature_2m","unit":"°C","min_milli":-10000,"max_milli":30000})
    );
    assert_eq!(wire["signals"][0]["metric"], "cpu.usage");
    assert!(wire.get("api_signals").is_none());
    assert_eq!(
        serde_json::from_value::<SetupDocument>(wire.clone()).unwrap(),
        doc
    );
    assert_eq!(
        SetupDocument::from_toml(&doc.to_toml().unwrap()).unwrap(),
        doc
    );
    assert!(export_document(&doc, Format::Json).is_err());
    let mut runtime = CompiledSetup::compile(&doc).unwrap();
    let provider = dashboard::weather::Provider::new([-3500, 95000, 0]);
    runtime.set_readings(Default::default(), |_, id| provider.read(id));
    assert_eq!(runtime.meter_reading("temperature").unwrap().lit_count, 1);
    for (key, value) in [
        ("source", json!("system")),
        ("metric", json!("cpu.usage")),
        ("min_bp", json!(0)),
        ("endpoint", json!("https://example.org")),
        ("path", json!([])),
        ("approved", json!(true)),
        ("max_milli", json!(-10000)),
        ("min_milli", json!(-1000000000001_i64)),
        ("id", json!("load")),
    ] {
        let mut bad = wire.clone();
        bad["signals"][1][key] = value;
        assert!(
            serde_json::from_value::<SetupDocument>(bad)
                .map_or(true, |doc| doc.validate().is_err()),
            "{key}"
        );
    }
    doc.layers.clear();
    assert_eq!(doc.minimum_schema_version(), 4);
    doc.field_signals.clear();
    assert_eq!(doc.minimum_schema_version(), 2);
    doc.signals.clear();
    assert_eq!(doc.minimum_schema_version(), 1);
}

#[test]
fn v5_is_strict_and_downgrades_after_the_last_command_binding_is_removed() {
    use underglow::meter::FieldProvider;
    let (mut doc, fields) = dashboard::weather::mixed();
    doc.field_signals = fields;
    let mut command = doc.field_signals[0].clone();
    command.id = "disk".into();
    command.provider = FieldProvider::Command;
    doc.field_signals.push(command.clone());
    doc.schema_version = doc.minimum_schema_version();
    assert_eq!(doc.schema_version, 5);
    doc.validate().unwrap();
    let wire = serde_json::to_value(&doc).unwrap();
    assert_eq!(wire["signals"][4]["source"], "command");
    assert_eq!(
        serde_json::from_value::<SetupDocument>(wire.clone()).unwrap(),
        doc
    );
    assert_eq!(
        SetupDocument::from_toml(&doc.to_toml().unwrap()).unwrap(),
        doc
    );
    for format in [Format::Json, Format::Toml] {
        let bytes = match format {
            Format::Json => wire.to_string(),
            Format::Toml => doc.to_toml().unwrap(),
        };
        assert!(
            ImportPreview::parse(bytes.as_bytes(), format)
                .err()
                .unwrap()
                .contains("Command signals")
        );
        assert!(
            export_document(&doc, format)
                .unwrap_err()
                .contains("Command signals")
        );
    }
    for (key, bad) in [
        ("program", json!("/bin/df")),
        ("args", json!([])),
        ("enabled", json!(true)),
        ("grant", json!(true)),
        ("sha256", json!("x")),
        ("source", json!("cli")),
        ("min_milli", json!(30000)),
        ("max_milli", json!(1000000000001_i64)),
        ("unit", json!("a\nb")),
        ("connection_id", json!("")),
        ("id", json!("temperature")),
        ("id", wire["signals"][0]["id"].clone()),
    ] {
        let mut invalid = wire.clone();
        invalid["signals"][4][key] = bad;
        assert!(
            serde_json::from_value::<SetupDocument>(invalid)
                .map_or(true, |d| d.validate().is_err()),
            "{key}"
        );
    }
    doc.schema_version = 4;
    assert!(doc.validate().is_err());
    doc.schema_version = 5;
    for i in 5..=16 {
        let mut extra = command.clone();
        extra.id = format!("disk-{i}");
        doc.field_signals.push(extra);
        assert_eq!(doc.validate().is_ok(), i < 16);
    }
    doc.field_signals
        .retain(|s| s.provider == FieldProvider::Api);
    assert!(doc.validate().is_err());
    doc.schema_version = doc.minimum_schema_version();
    assert_eq!(doc.schema_version, 4);
    doc.validate().unwrap();
}

#[test]
fn v5_identical_provider_ids_keep_independent_values_ages_and_sequences() {
    use underglow::meter::{
        FieldBatch,
        FieldProvider::{Api, Command},
        FieldSample, Milli,
    };
    let (mut doc, mut fields) = dashboard::weather::mixed();
    fields[1].provider = Command;
    fields[1].field_id = fields[0].field_id.clone();
    doc.field_signals = fields;
    doc.schema_version = 5;
    let mut runtime = CompiledSetup::compile(&doc).unwrap();
    let mut calls = vec![];
    runtime.set_readings(cpu(MetricSample::ready(7500).unwrap()), |provider, id| {
        assert_eq!(id, "berlin");
        calls.push(provider);
        let (sequence, age, value) = match provider {
            Api => (1, 1, -3000),
            Command => (42, 4, 44000),
        };
        Some(FieldBatch {
            sequence,
            age: Duration::from_secs(age),
            max_age: Duration::from_secs(5),
            fields: std::sync::Arc::new(
                [(
                    "temperature_2m".into(),
                    FieldSample::Ready(Milli::new(value).unwrap()),
                )]
                .into(),
            ),
        })
    });
    calls.sort();
    assert_eq!(calls, [Api, Command]);
    assert_eq!(
        runtime.field_publication(Api, "berlin"),
        Some((1, Duration::from_secs(1)))
    );
    assert_eq!(
        runtime.field_publication(Command, "berlin"),
        Some((42, Duration::from_secs(4)))
    );
    assert_eq!(
        runtime.meter_reading("humidity").unwrap().value_milli,
        Some(44000)
    );
    assert_eq!(
        runtime.meter_reading("temperature").unwrap().value_milli,
        Some(-3000)
    );
    let registry = Registry::default();
    let replace = |runtime: &mut CompiledSetup, doc: &SetupDocument| {
        runtime.reconfigure(
            CompiledSetup::compile(doc).unwrap(),
            &registry.snapshot(),
            &registry.events_since(0),
            Duration::ZERO,
        )
    };
    replace(&mut runtime, &doc);
    assert_eq!(
        runtime.meter_reading("humidity").unwrap().value_milli,
        Some(44000)
    );
    // Remove all command slots, then change the provider of a retained field.
    doc.field_signals[1].provider = Api;
    doc.schema_version = 4;
    replace(&mut runtime, &doc);
    assert_eq!(runtime.field_publication(Command, "berlin"), None);
    doc.field_signals[0].provider = Command;
    doc.schema_version = 5;
    replace(&mut runtime, &doc);
    assert_eq!(
        runtime.meter_reading("temperature").unwrap().value_milli,
        None
    );
    assert_eq!(runtime.field_publication(Command, "berlin"), None);
    assert_eq!(
        runtime.field_publication(Api, "berlin"),
        Some((1, Duration::from_secs(1)))
    );
}
