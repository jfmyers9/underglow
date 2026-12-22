use serde_json::json;
use std::time::Duration;
use underglow::{
    device::DeviceInfo,
    external::Registry,
    layer_runtime::CompiledSetup,
    layout::KeyboardLayout,
    meter::{FieldSample, MetricObservation, MetricSample, MetricSnapshot, Milli, ReadingSample},
    render::{Color, Frame, RenderContext},
    setup::{Metric, Renderer, SetupDocument},
    signal_pulse::SignalPulse,
};

fn pulse() -> SetupDocument {
    serde_json::from_str(include_str!("../examples/battery-pulse.json")).unwrap()
}
fn battery(rt: &mut CompiledSetup, level: u16) {
    rt.set_metric_snapshot(MetricSnapshot::single(
        Metric::BatteryLevel,
        MetricSample::ready(level).unwrap(),
    ));
}
fn draw(rt: &mut CompiledSetup, t: Duration, steady: bool, limit: u8) -> Frame {
    let info = DeviceInfo::synthetic_80he();
    let layout = KeyboardLayout::for_device(&info);
    let ctx = RenderContext {
        info: &info,
        layout: &layout,
        tick: 0,
        brightness: limit,
        palette: Default::default(),
        animation_seconds: 0.0,
    };
    rt.prepare_preview(&ctx, t, steady);
    rt.render(&ctx, t)
}
fn output(rt: &CompiledSetup) -> serde_json::Value {
    json!(rt.visualizations())["battery-arrows"].clone()
}
#[test]
fn full_cycle_lights_exactly_four_arrows_and_preserves_the_wash() {
    let mut doc = pulse();
    let wash: SetupDocument =
        serde_json::from_str(include_str!("../examples/temperature-wash.json")).unwrap();
    doc.field_signals = wash.field_signals;
    doc.layers.insert(0, wash.layers[0].clone());
    let mut rt = CompiledSetup::compile(&doc).unwrap();
    battery(&mut rt, 10000);
    rt.set_preview_readings(|id| {
        (id == "temperature").then_some(ReadingSample::Field(FieldSample::Ready(
            Milli::new(4800).unwrap(),
        )))
    });
    for (ms, level) in [(0, 38), (3000, 255), (6000, 38)] {
        let frame = draw(&mut rt, Duration::from_millis(ms), false, 180);
        assert_eq!(output(&rt)["period_ms"], 6000);
        assert_eq!(output(&rt)["brightness"], level);
        let arrow = Color::new(52, 211, 153).scale(level).scale(180);
        for row in 0..6 {
            for col in 0..21 {
                let rgb = match (row, col) {
                    (4, 15) | (5, 14..=16) => arrow,
                    (_, 17..) => Color::BLACK,
                    _ => Color::new(33, 151, 143),
                };
                assert_eq!(frame.get(row, col), rgb, "{row},{col}");
            }
        }
    }
    rt.set_metric_snapshot(Default::default());
    assert_eq!(
        draw(&mut rt, Duration::from_secs(7), false, 180).get(4, 15),
        Color::new(33, 151, 143)
    );
    assert!(output(&rt)["period_ms"].is_null());
    assert!(!output(&rt)["active"].as_bool().unwrap());
}

#[test]
fn timing_matches_at_30_and_60_fps_and_changes_rate_without_restarting() {
    let mut slow = CompiledSetup::compile(&pulse()).unwrap();
    let mut fast = CompiledSetup::compile(&pulse()).unwrap();
    for tick in 0..=360 {
        let level = if tick < 90 { 10000 } else { 0 };
        let now = Duration::from_nanos(tick * 1_000_000_000 / 60);
        battery(&mut fast, level);
        let frame = draw(&mut fast, now, false, 255);
        if tick % 2 == 0 {
            battery(&mut slow, level);
            assert_eq!(draw(&mut slow, now, false, 255), frame);
            assert_eq!(draw(&mut slow, now, false, 255), frame);
        }
        if tick == 90 {
            let v = output(&fast);
            assert_eq!(v["period_ms"], 1500);
            assert!((146..=147).contains(&v["brightness"].as_u64().unwrap()));
        }
        if tick == 158 {
            assert_eq!(output(&fast)["brightness"], 38);
        }
    }
    let _ = draw(&mut fast, Duration::from_secs(6), true, 255);
    assert_eq!(output(&fast)["brightness"], 255);
    let _ = draw(&mut fast, Duration::from_secs(6), false, 255);
    assert_ne!(output(&fast)["brightness"], 255);
}

#[test]
fn stale_battery_and_reactivation_restart_at_the_floor() {
    let mut rt = CompiledSetup::compile(&pulse()).unwrap();
    let registry = Registry::default();
    let samples = MetricSnapshot::capture(rt.requirements().metrics, |metric| {
        assert_eq!(metric, Metric::BatteryLevel);
        MetricObservation {
            sample: MetricSample::ready(5000).unwrap(),
            age: Some(Duration::ZERO),
            sequence: 1,
        }
    });
    rt.set_metric_snapshot(samples);
    let floor = draw(&mut rt, Duration::ZERO, false, 255);
    assert_eq!(output(&rt)["period_ms"], 3750);
    assert_ne!(draw(&mut rt, Duration::from_secs(2), false, 255), floor);
    rt.observe(
        &registry.snapshot(),
        &registry.events_since(0),
        Duration::from_secs(15),
    );
    assert_eq!(
        draw(&mut rt, Duration::from_secs(15), false, 255),
        Frame::black()
    );
    assert_eq!(output(&rt)["health"], "stale");
    rt.set_metric_snapshot(samples);
    assert_eq!(draw(&mut rt, Duration::from_secs(17), false, 255), floor);
    assert_ne!(draw(&mut rt, Duration::from_secs(18), false, 255), floor);
    rt.baseline(&registry.snapshot(), Duration::from_secs(19));
    assert_eq!(draw(&mut rt, Duration::from_secs(19), false, 255), floor);
}

#[test]
fn custom_signed_range_can_reverse_the_mapping_and_clamps() {
    let mut doc: SetupDocument =
        serde_json::from_str(include_str!("../examples/temperature-wash.json")).unwrap();
    doc.layers = pulse().layers;
    doc.schema_version = 8;
    let Renderer::SignalPulse { signal_id, pulse } = &mut doc.layers[0].renderer else {
        panic!()
    };
    *signal_id = "temperature".into();
    std::mem::swap(&mut pulse.period_at_min_ms, &mut pulse.period_at_max_ms);
    let mut rt = CompiledSetup::compile(&doc).unwrap();
    for (value, ms) in [
        (-15000, 6000),
        (-10000, 6000),
        (12500, 3750),
        (35000, 1500),
        (95000, 1500),
    ] {
        rt.set_preview_readings(|_| {
            Some(ReadingSample::Field(FieldSample::Ready(
                Milli::new(value).unwrap(),
            )))
        });
        draw(&mut rt, Duration::ZERO, false, 255);
        assert_eq!(output(&rt)["period_ms"], ms);
    }
}
#[test]
fn validates_settings_even_when_disabled_and_round_trips() {
    let mut doc = pulse();
    assert_eq!(
        SetupDocument::from_toml(&doc.to_toml().unwrap()).unwrap(),
        doc
    );
    doc.layers[0].enabled = false;
    assert_eq!(doc.minimum_schema_version(), 8);
    doc.schema_version = 7;
    assert!(doc.validate().is_err());
    doc.schema_version = 8;
    for config in [
        SignalPulse {
            period_at_min_ms: 999,
            ..Default::default()
        },
        SignalPulse {
            period_at_max_ms: 30001,
            ..Default::default()
        },
        SignalPulse {
            low_brightness: 255,
            ..Default::default()
        },
        SignalPulse {
            high_brightness: 20,
            ..Default::default()
        },
    ] {
        doc.layers[0].renderer = Renderer::SignalPulse {
            signal_id: "charge".into(),
            pulse: config,
        };
        assert!(doc.validate().is_err());
    }
    doc.layers.clear();
    assert_eq!(doc.minimum_schema_version(), 3);
}

#[test]
fn retiming_a_running_pulse_does_not_jump_back_to_the_floor() {
    let mut doc = pulse();
    let mut rt = CompiledSetup::compile(&doc).unwrap();
    battery(&mut rt, 10000);
    let floor = draw(&mut rt, Duration::ZERO, false, 255);
    let t = Duration::from_millis(1500);
    let rising = draw(&mut rt, t, false, 255);
    assert_ne!(rising, floor);
    let Renderer::SignalPulse { pulse, .. } = &mut doc.layers[0].renderer else {
        unreachable!()
    };
    pulse.period_at_max_ms = 2000;
    let registry = Registry::default();
    rt.reconfigure(
        CompiledSetup::compile(&doc).unwrap(),
        &registry.snapshot(),
        &registry.events_since(0),
        t,
    );
    assert_eq!(draw(&mut rt, t, false, 255), rising);
    assert_eq!(output(&rt)["period_ms"], 2000);
    draw(&mut rt, t + Duration::from_millis(500), false, 255);
    assert_eq!(output(&rt)["brightness"], 255);
}
