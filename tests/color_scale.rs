//! Offline acceptance for the raw-value renderer. Expected colors and SDK
//! addresses are independent of the scale, key mapper and layout helpers.
use serde_json::{Value, json};
use std::{process::Command, time::Duration};
use underglow::{
    color_scale::{ColorScale, ColorStop, TemperatureUnit},
    compositor::{BlendMode, KeyMask, Layer, compose_capped},
    device::DeviceInfo,
    external::Registry,
    layer_runtime::CompiledSetup,
    layout::{KeyboardLayout, MatrixCoord},
    meter::{
        FieldBatch, FieldProvider, FieldSample, Health, MetricSample, MetricSnapshot, Milli,
        ReadingSample, UnavailableReason,
    },
    render::{Color, Frame, RenderContext},
    setup::{Metric, Renderer, SetupDocument, Target},
    setup_edits::{LayerEdit, apply_edits},
    setup_sharing::{Format, export_document},
};

fn field(value: i64) -> ReadingSample {
    ReadingSample::Field(FieldSample::Ready(Milli::new(value).unwrap()))
}

fn stop(value_milli: i64, color: [u8; 3]) -> ColorStop {
    ColorStop { value_milli, color }
}

fn layout() -> KeyboardLayout {
    KeyboardLayout::for_device(&DeviceInfo::synthetic_80he())
}

fn expected_frame(rgb: [u8; 3]) -> [u8; 378] {
    let mut frame = [0; 378];
    for row in frame.chunks_exact_mut(21 * 3) {
        for cell in row[..17 * 3].chunks_exact_mut(3) {
            cell.copy_from_slice(&rgb);
        }
    }
    frame
}

#[test]
fn rejects_invalid_stop_sets_before_rendering() {
    let stops: Vec<_> = (0..9).map(|i| stop(i, [1; 3])).collect();
    for count in 0..=9 {
        assert_eq!(
            ColorScale::new(&stops[..count]).is_ok(),
            (2..=8).contains(&count)
        );
    }
    for positions in [
        [0, 1, 1],
        [0, 2, 1],
        [-Milli::LIMIT - 1, 0, 1],
        [0, 1, Milli::LIMIT + 1],
    ] {
        assert!(ColorScale::new(&positions.map(|v| stop(v, [0; 3]))).is_err());
    }
}

#[test]
fn exact_interpolation_across_extremes_adjacent_stops_and_decreasing_channels() {
    let scale = ColorScale::new(&[
        stop(-Milli::LIMIT, [0, 255, 8]),
        stop(Milli::LIMIT, [255, 0, 9]),
    ])
    .unwrap();
    assert_eq!(
        scale.resolve(Milli::new(0).unwrap()),
        Color::new(128, 128, 9)
    );
    assert_eq!(
        scale.resolve(Milli::new(-1).unwrap()),
        Color::new(127, 128, 8)
    );
    let tight = ColorScale::new(&[stop(-1, [9; 3]), stop(0, [9; 3]), stop(1, [255; 3])]).unwrap();
    assert_eq!(tight.resolve(Milli::new(0).unwrap()), Color::new(9, 9, 9));
    assert_eq!(
        tight.resolve(Milli::new(1).unwrap()),
        Color::new(255, 255, 255)
    );
}

#[test]
fn temperature_wash_matches_both_unit_presets_across_the_entire_matrix() {
    let celsius = ColorScale::temperature(TemperatureUnit::Celsius);
    let fahrenheit = ColorScale::temperature(TemperatureUnit::Fahrenheit);
    let layout = layout();
    for (milli_c, expected) in [
        (-40_000, [50, 100, 245]),
        (-10_000, [50, 100, 245]),
        (-5_000, [42, 156, 242]),
        (0, [34, 211, 238]),
        (4_800, [47, 215, 203]),
        (5_400, [48, 215, 198]),
        (7_500, [54, 217, 183]),
        (15_000, [74, 222, 128]),
        (20_000, [160, 190, 70]),
        (25_000, [245, 158, 11]),
        (30_000, [245, 111, 53]),
        (32_500, [244, 87, 73]),
        (35_000, [244, 63, 94]),
        (50_000, [244, 63, 94]),
    ] {
        let frame = celsius.render(field(milli_c), &layout, &KeyMask::Whole, 255);
        assert_eq!(frame.as_bytes(), expected_frame(expected), "{milli_c}");
        let milli_f = milli_c * 9 / 5 + 32_000;
        assert_eq!(
            frame,
            fahrenheit.render(field(milli_f), &layout, &KeyMask::Whole, 255)
        );
    }
}

#[test]
fn recorded_open_meteo_temperature_uses_the_weather_reader_without_hardware() {
    for (brightness, hex) in [(255, "#2fd7cb"), (180, "#21978f")] {
        let output = Command::new(env!("CARGO_BIN_EXE_underglow"))
            .env("WOOTING_DEV_SIMULATION", "1")
            .args([
                "color-scale-dev",
                "--format",
                "json",
                "--brightness",
                &brightness.to_string(),
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let preview: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let frame = &preview["frames"][0];
        assert_eq!(frame["lit_keys"], 102);
        assert_eq!(frame["rows"], serde_json::json!(vec![vec![hex; 17]; 6]));
    }
}

#[test]
fn system_percent_is_converted_from_basis_points_without_rounding() {
    let scale = ColorScale::new(&[stop(0, [0; 3]), stop(100_000, [255; 3])]).unwrap();
    for bp in [0, 1, 4999, 5000, 10_000] {
        let sample = ReadingSample::System(MetricSample::ready(bp).unwrap());
        assert_eq!(sample.value_milli().unwrap().get(), i64::from(bp) * 10);
        let frame = scale.render(sample, &layout(), &KeyMask::Whole, 255);
        let channel = match bp {
            0 | 1 => 0,
            4999 => 127,
            5000 => 128,
            _ => 255,
        };
        assert_eq!(frame.as_bytes(), expected_frame([channel; 3]));
    }
}

#[test]
fn unavailable_is_transparent_but_ready_black_and_zero_brightness_cover_the_target() {
    let scale = ColorScale::new(&[stop(0, [0; 3]), stop(1, [255; 3])]).unwrap();
    let layout = layout();
    let mask = KeyMask::Coordinates(vec![MatrixCoord { row: 0, column: 1 }]);
    for sample in [
        ReadingSample::System(MetricSample::WARMING),
        ReadingSample::System(MetricSample::STALE),
        ReadingSample::System(MetricSample::UNAVAILABLE),
        ReadingSample::Field(FieldSample::Warming),
        ReadingSample::Field(FieldSample::Stale),
        ReadingSample::Field(FieldSample::Unavailable(
            UnavailableReason::IncompatibleUnits,
        )),
    ] {
        assert_eq!(
            scale.render(sample, &layout, &mask, 255),
            Frame::transparent()
        );
    }
    let mut black = Frame::transparent();
    black.set_alpha(0, 1, 255);
    assert_eq!(scale.render(field(0), &layout, &mask, 255), black);
    assert_eq!(scale.render(field(1), &layout, &mask, 0), black);
}

#[test]
fn masked_wash_respects_opacity_blend_and_the_output_ceiling() {
    let layout = layout();
    let mask = KeyMask::Coordinates(vec![MatrixCoord { row: 0, column: 1 }]);
    let scale = ColorScale::temperature(TemperatureUnit::Celsius);
    let frame = scale.render(field(4800), &layout, &mask, 180);
    let mut selected = Frame::transparent();
    selected.set(0, 1, Color::new(33, 151, 143));
    selected.set_alpha(0, 1, 255);
    assert_eq!(frame, selected);

    let mut base = Frame::black();
    base.set(0, 0, Color::new(10, 20, 30));
    base.set(0, 1, Color::new(37, 149, 71));
    for (blend, color) in [
        (BlendMode::Normal, Color::new(35, 150, 107)),
        (BlendMode::Add, Color::new(54, 180, 143)),
        (BlendMode::Multiply, Color::new(21, 118, 55)),
    ] {
        let layer = Layer {
            frame: frame.clone(),
            mask: mask.clone(),
            opacity: 128,
            priority: 0,
            blend,
            expires: None,
        };
        let mut expected = base.clone();
        expected.set(0, 1, color);
        assert_eq!(
            compose_capped(base.clone(), &layout, &[layer], Duration::ZERO, 180),
            expected
        );
    }
}

const WASH: &str = include_str!("../examples/temperature-wash.json");

fn wash() -> SetupDocument {
    serde_json::from_str(WASH).unwrap()
}

fn cpu() -> SetupDocument {
    serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap()
}

fn batch(value: i64) -> FieldBatch {
    FieldBatch {
        sequence: 7,
        age: Duration::ZERO,
        max_age: Duration::from_secs(2),
        fields: std::collections::BTreeMap::from([(
            "local-temperature-id".into(),
            FieldSample::Ready(Milli::new(value).unwrap()),
        )])
        .into(),
    }
}

fn with_context(brightness: u8, test: impl FnOnce(&RenderContext<'_>)) {
    let info = DeviceInfo::synthetic_80he();
    test(&RenderContext {
        info: &info,
        layout: &layout(),
        brightness,
        palette: Default::default(),
        tick: 0,
        animation_seconds: 0.0,
    });
}

#[test]
fn whole_scale_round_trips_and_requires_the_supported_device_even_without_named_keys() {
    let doc = wash();
    assert_eq!(doc.minimum_schema_version(), 6);
    let Renderer::ColorScale { stops, .. } = &doc.layers[0].renderer else {
        unreachable!()
    };
    assert_eq!(*stops, ColorScale::temperature(TemperatureUnit::Celsius));
    assert_eq!(
        SetupDocument::from_toml(&doc.to_toml().unwrap()).unwrap(),
        doc
    );
    assert_eq!(
        serde_json::from_str::<SetupDocument>(&json!(doc).to_string()).unwrap(),
        doc
    );
    for format in [Format::Json, Format::Toml] {
        assert!(export_document(&doc, format).is_err());
    }
    let mut runtime = CompiledSetup::compile(&doc).unwrap();
    let mut info = DeviceInfo::synthetic_80he();
    runtime.validate_device(&info).unwrap();
    info.max_columns = 16;
    assert!(runtime.validate_device(&info).is_err());
    runtime.set_readings(Default::default(), |provider, id| {
        assert_eq!(provider, FieldProvider::Api);
        assert_eq!(id, "local-weather-id");
        Some(batch(4800))
    });
    with_context(180, |ctx| {
        assert_eq!(
            runtime.render(ctx, Duration::ZERO).as_bytes(),
            expected_frame([33, 151, 143])
        );
        let layers = runtime.inspect_layers(ctx);
        assert!(layers[0].meter.is_none());
        let signal = layers[0].signal.unwrap();
        assert_eq!(signal.unit, Some("°C"));
        assert_eq!(signal.provider, Some(FieldProvider::Api));
        assert_eq!(signal.sample.value_milli().unwrap().get(), 4800);
    });
}

#[test]
fn malformed_or_incompatible_scales_are_rejected_even_when_disabled() {
    let mut base = json!(wash());
    base["layers"][0]["enabled"] = json!(false);
    let invalid = |value: Value| {
        if let Ok(doc) = serde_json::from_value::<SetupDocument>(value.clone()) {
            assert!(CompiledSetup::compile(&doc).is_err(), "{value}");
        }
    };
    for (path, bad) in [
        ("/schema_version", json!(5)),
        ("/layers/0/renderer/signal_id", json!("unknown")),
        ("/layers/0/renderer/stops", json!([])),
        ("/layers/0/renderer/stops/0/value_milli", json!(0)),
        ("/layers/0/renderer/stops/0/value_milli", json!(-12.3)),
        (
            "/layers/0/renderer/stops/0/value_milli",
            json!(-Milli::LIMIT - 1),
        ),
        ("/layers/0/renderer/stops/0/color", json!([256, 0, 0])),
        ("/layers/0/renderer/stops/0/color", json!([0, 1])),
        (
            "/layers/0/renderer/stops/0",
            json!({"value_milli":-10000,"color":[1,2,3],"extra":true}),
        ),
        (
            "/layers/0/target",
            json!({"kind":"selection","keys":["F1","f1"]}),
        ),
        ("/layers/0/target", json!({"kind":"selection","keys":[]})),
        (
            "/layers/0/target",
            json!({"kind":"selection","zones":["left"]}),
        ),
    ] {
        let mut value = base.clone();
        *value.pointer_mut(path).unwrap() = bad;
        invalid(value);
    }
    let mut doc = wash();
    doc.layers[0].enabled = false;
    doc.layers[0].transition.duration_ms = 100;
    assert!(doc.validate().is_err());
    let mut variant = base.clone();
    variant["layers"][0]["variants"] = json!([{"id":"second","name":"Second","activation":{"kind":"always"},"renderer":{"kind":"solid","color":[0,0,0]}}]);
    invalid(variant);
    let mut variant = json!(cpu());
    variant["layers"][0]["variants"] = json!([{"id":"second","name":"Second","activation":{"kind":"always"},"renderer":base["layers"][0]["renderer"]}]);
    invalid(variant);
}

#[test]
fn layer_edits_upgrade_and_downgrade_using_all_remaining_definitions() {
    let mut doc = cpu();
    let mut layer = wash().layers.remove(0);
    layer.enabled = false;
    let Renderer::ColorScale { signal_id, .. } = &mut layer.renderer else {
        unreachable!()
    };
    *signal_id = "load".into();
    for version in 2..=5 {
        match version {
            3 => doc.signals[0].metric = Metric::MemoryUsage,
            4 => doc.field_signals = wash().field_signals,
            5 => doc.field_signals[0].provider = FieldProvider::Command,
            _ => {}
        }
        doc.schema_version = version;
        let newer = apply_edits(
            &doc,
            0,
            &[LayerEdit::Create {
                layer: layer.clone(),
                index: 0,
            }],
        )
        .unwrap();
        assert_eq!(newer.schema_version, 6);
        let older = apply_edits(
            &newer,
            1,
            &[LayerEdit::Remove {
                id: layer.id.clone(),
            }],
        )
        .unwrap();
        assert_eq!(older.schema_version, version);
        assert_eq!(older.layers, doc.layers);
    }
}

#[test]
fn weather_shows_through_the_unfilled_half_of_a_real_cpu_meter() {
    let mut doc = wash();
    let cpu = cpu();
    doc.signals = cpu.signals;
    doc.layers.extend(cpu.layers);
    let mut expected = expected_frame([33, 151, 143]);
    let ramp = [
        31, 149, 134, 57, 146, 117, 83, 143, 101, 110, 140, 84, 136, 137, 67, 163, 134, 51,
    ];
    expected[3..21].copy_from_slice(&ramp);
    let mut cpu_only = [0; 378];
    cpu_only[3..21].copy_from_slice(&ramp);
    with_context(180, |ctx| {
        for reversed in [false, true] {
            if reversed {
                doc.layers.reverse();
            }
            let mut runtime = CompiledSetup::compile(&doc).unwrap();
            let metrics =
                MetricSnapshot::single(Metric::CpuUsage, MetricSample::ready(5000).unwrap());
            runtime.set_readings(metrics, |_, _| Some(batch(4800)));
            assert_eq!(
                runtime.render(ctx, Duration::ZERO).as_bytes(),
                if reversed {
                    expected_frame([33, 151, 143])
                } else {
                    expected
                }
            );
            runtime.set_readings(metrics, |_, _| None);
            assert!(runtime.selected_appearance("weather-base").is_none());
            assert_eq!(runtime.render(ctx, Duration::ZERO).as_bytes(), cpu_only);
        }
    });
}

#[test]
fn one_publication_drives_independent_meter_and_scale_through_preview_reconfigure_and_expiry() {
    let mut doc = wash();
    // Keep the dashboard meter range even though the wash runs up to 35 °C.
    doc.field_signals[0].range = underglow::meter::NumericRange::new(
        Milli::new(-10000).unwrap(),
        Milli::new(30000).unwrap(),
    )
    .unwrap();
    let mut meter = cpu().layers.remove(0);
    meter.renderer = Renderer::GradientMeter {
        signal_id: "temperature".into(),
        colors: [[255; 3]; 3],
    };
    meter.enabled = false;
    doc.layers.insert(0, meter);
    assert_eq!(doc.required_fields(FieldProvider::Api).count(), 1);
    let mut runtime = CompiledSetup::compile(&doc).unwrap();
    let mut reads = 0;
    runtime.set_readings(Default::default(), |_, _| {
        reads += 1;
        Some(batch(32500))
    });
    assert_eq!(reads, 1);
    let registry = Registry::default();
    doc.layers[0].enabled = true;
    doc.layers.reverse();
    runtime.reconfigure(
        CompiledSetup::compile(&doc).unwrap(),
        &registry.snapshot(),
        &registry.events_since(0),
        Duration::ZERO,
    );
    assert_eq!(runtime.meter_reading("meter").unwrap().lit_count, 12);
    assert!(runtime.meter_reading("weather-base").is_none());
    with_context(255, |ctx| {
        let mut expected = expected_frame([244, 87, 73]);
        expected[3..39].fill(255);
        assert_eq!(runtime.render(ctx, Duration::ZERO).as_bytes(), expected);
        runtime.set_preview_readings(|id| (id == "temperature").then_some(field(-5000)));
        assert_eq!(runtime.meter_reading("meter").unwrap().lit_count, 1);
        assert_eq!(
            runtime.render(ctx, Duration::ZERO).get(0, 0),
            Color::new(42, 156, 242)
        );
        runtime.set_preview_readings(|_| None);
        assert_eq!(runtime.render(ctx, Duration::ZERO).as_bytes(), expected);
        runtime.observe(
            &registry.snapshot(),
            &registry.events_since(0),
            Duration::from_secs(3),
        );
        assert_eq!(
            runtime
                .signal_reading("weather-base")
                .unwrap()
                .sample
                .health(),
            Health::Stale
        );
        assert_eq!(runtime.render(ctx, Duration::ZERO), Frame::black());
        runtime.set_readings(Default::default(), |_, _| Some(batch(0)));
        assert_eq!(
            runtime.render(ctx, Duration::ZERO).get(0, 0),
            Color::new(34, 211, 238)
        );
    });
}

#[test]
fn scale_only_consumers_keep_provider_identity_masks_and_demand_independent() {
    let mut doc = wash();
    doc.signals = cpu().signals;
    let mut command = doc.field_signals[0].clone();
    command.provider = FieldProvider::Command;
    command.id = "disk".into();
    doc.field_signals.push(command);
    for (id, keys) in [("disk", vec!["F2", "F1"]), ("load", vec!["F3"])] {
        let mut layer = doc.layers[0].clone();
        layer.id = id.into();
        layer.target = Target::Selection {
            keys: keys.into_iter().map(String::from).collect(),
            groups: vec![],
            zones: vec![],
        };
        layer.renderer = Renderer::ColorScale {
            signal_id: id.into(),
            stops: ColorScale::new(&[stop(0, [0; 3]), stop(100000, [255; 3])]).unwrap(),
        };
        layer.brightness = 128;
        doc.layers.push(layer);
    }
    assert_eq!(doc.required_fields(FieldProvider::Command).count(), 1);
    let mut runtime = CompiledSetup::compile(&doc).unwrap();
    assert!(runtime.requirements().metrics.contains(Metric::CpuUsage));
    let mut reads = [0, 0];
    runtime.set_readings(
        MetricSnapshot::single(Metric::CpuUsage, MetricSample::ready(5000).unwrap()),
        |p, id| {
            assert_eq!(id, "local-weather-id");
            let i = usize::from(p == FieldProvider::Command);
            reads[i] += 1;
            Some(batch([4800, 100000][i]))
        },
    );
    assert_eq!(reads, [1, 1]);
    with_context(180, |ctx| {
        let mut expected = expected_frame([33, 151, 143]);
        expected[3..9].fill(90);
        expected[9..12].fill(45);
        assert_eq!(runtime.render(ctx, Duration::ZERO).as_bytes(), expected);
    });
    for layer in &mut doc.layers {
        layer.enabled = false;
    }
    assert_eq!(doc.required_fields(FieldProvider::Command).count(), 0);
    assert_eq!(doc.required_fields(FieldProvider::Api).count(), 0);
    let mut runtime = CompiledSetup::compile(&doc).unwrap();
    assert!(!runtime.requirements().metrics.contains(Metric::CpuUsage));
    runtime.set_readings(Default::default(), |_, _| {
        panic!("disabled consumer requested a field")
    });
}
