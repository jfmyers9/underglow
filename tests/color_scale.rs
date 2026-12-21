//! Offline acceptance for the raw-value renderer. Expected colors and SDK
//! addresses are independent of the scale, key mapper and layout helpers.
use std::{process::Command, time::Duration};
use underglow::{
    color_scale::{ColorScale, ColorStop, TemperatureUnit},
    compositor::{BlendMode, KeyMask, Layer, compose_capped},
    device::DeviceInfo,
    layer_runtime::CompiledSetup,
    layout::{KeyboardLayout, MatrixCoord},
    meter::{FieldSample, MetricSample, MetricSnapshot, Milli, ReadingSample, UnavailableReason},
    render::{Color, Frame, RenderContext},
    setup::{Metric, SetupDocument},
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

#[test]
fn weather_shows_through_the_unfilled_half_of_a_real_cpu_meter() {
    let info = DeviceInfo::synthetic_80he();
    let layout = layout();
    let ctx = RenderContext {
        info: &info,
        layout: &layout,
        brightness: 180,
        palette: Default::default(),
        tick: 0,
        animation_seconds: 0.0,
    };
    let doc: SetupDocument =
        serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
    let mut cpu = CompiledSetup::compile(&doc).unwrap();
    cpu.set_metric_snapshot(MetricSnapshot::single(
        Metric::CpuUsage,
        MetricSample::ready(5000).unwrap(),
    ));
    let mut layers = cpu.composition(&ctx, Duration::ZERO);
    let scale = ColorScale::temperature(TemperatureUnit::Celsius);
    layers.push(Layer {
        frame: scale.render(field(4800), &layout, &KeyMask::Whole, 180),
        mask: KeyMask::Whole,
        opacity: 255,
        priority: -1,
        blend: BlendMode::Normal,
        expires: None,
    });
    let compose =
        |layers: &[Layer]| compose_capped(Frame::black(), &layout, layers, Duration::ZERO, 180);
    let wash = expected_frame([33, 151, 143]);
    assert_eq!(compose(&layers[1..]).as_bytes(), wash);
    let mut expected = wash;
    // Six independently scaled CPU colors, starting after Escape.
    expected[3..21].copy_from_slice(&[
        31, 149, 134, 57, 146, 117, 83, 143, 101, 110, 140, 84, 136, 137, 67, 163, 134, 51,
    ]);
    assert_eq!(compose(&layers).as_bytes(), expected);
    layers[1].priority = 1;
    assert_eq!(compose(&layers).as_bytes(), wash);
    layers[1].frame = scale.render(
        ReadingSample::Field(FieldSample::Stale),
        &layout,
        &KeyMask::Whole,
        180,
    );
    assert_eq!(compose(&layers), compose(&layers[..1]));
}
