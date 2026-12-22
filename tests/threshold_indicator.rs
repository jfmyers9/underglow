use serde_json::{Value, json};
use std::time::Duration;
use underglow::{
    device::DeviceInfo,
    external::Registry,
    layer_runtime::CompiledSetup,
    layout::KeyboardLayout,
    meter::{
        FieldBatch, FieldProvider, FieldSample, MetricSample, MetricSnapshot, Milli, ReadingSample,
    },
    render::RenderContext,
    setup::{Metric, Renderer, SetupDocument},
};

fn dashboard() -> SetupDocument {
    let mut doc: Value =
        serde_json::from_str(include_str!("../examples/temperature-wash.json")).unwrap();
    let cpu: Value = serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
    doc["schema_version"] = json!(7);
    doc["signals"].as_array_mut().unwrap().extend([
        cpu["signals"][0].clone(),
        json!({
            "source":"command","id":"disk","connection_id":"drive","field_id":"used",
            "name":"Disk used","unit":"%","min_milli":0,"max_milli":100000
        }),
    ]);
    let mut alert = cpu["layers"][0].clone();
    alert["id"] = json!("alert");
    alert["target"]["keys"] = json!(["Escape"]);
    alert["renderer"] = json!({"kind":"threshold-indicator","signal_id":"disk","threshold":{
        "bands":[{"value_milli":80000,"color":[255,170,0]},{"value_milli":90000,"color":[255,35,35]}]
    }});
    doc["layers"]
        .as_array_mut()
        .unwrap()
        .extend([cpu["layers"][0].clone(), alert]);
    serde_json::from_value(doc).unwrap()
}

fn feed(runtime: &mut CompiledSetup, disk: Option<i64>) {
    let mut reads = 0;
    runtime.set_readings(
        MetricSnapshot::single(Metric::CpuUsage, MetricSample::ready(5000).unwrap()),
        |provider, _| {
            let (id, n) = match provider {
                FieldProvider::Command => {
                    reads += 1;
                    ("used", disk?)
                }
                FieldProvider::Api => ("local-temperature-id", 4800),
            };
            Some(FieldBatch {
                sequence: 1,
                age: Duration::ZERO,
                max_age: Duration::from_secs(2),
                fields: std::collections::BTreeMap::from([(
                    id.into(),
                    FieldSample::Ready(Milli::new(n).unwrap()),
                )])
                .into(),
            })
        },
    );
    assert_eq!(reads, 1);
}

#[test]
fn only_escape_changes_at_the_inclusive_boundaries() {
    let doc = dashboard();
    let mut rt = CompiledSetup::compile(&doc).unwrap();
    let info = DeviceInfo::synthetic_80he();
    let layout = KeyboardLayout::for_device(&info);
    let ctx = RenderContext {
        info: &info,
        layout: &layout,
        brightness: 180,
        palette: Default::default(),
        tick: 0,
        animation_seconds: 0.0,
    };
    feed(&mut rt, None);
    let mut expected = rt.render(&ctx, Duration::ZERO).as_bytes().to_vec();
    assert_eq!(&expected[..6], &[33, 151, 143, 31, 149, 134]);
    for (value, band, escape) in [
        (Some(79999), None, [33, 151, 143]),
        (Some(80000), Some(0), [180, 120, 0]),
        (Some(89999), Some(0), [180, 120, 0]),
        (Some(90000), Some(1), [180, 24, 24]),
        (Some(100000), Some(1), [180, 24, 24]),
        (None, None, [33, 151, 143]),
    ] {
        feed(&mut rt, value);
        let view = json!(rt.visualizations());
        assert_eq!(view["alert"]["band"], json!(band));
        assert_eq!(view["alert"]["active"], band.is_some());
        expected[..3].copy_from_slice(&escape);
        assert_eq!(rt.render(&ctx, Duration::ZERO).as_bytes(), expected);
    }
}

#[test]
fn exit_margin_is_private_to_each_input_and_clears_after_loss() {
    let mut doc = dashboard();
    let Renderer::ThresholdIndicator { threshold, .. } = &mut doc.layers[2].renderer else {
        panic!()
    };
    threshold.deadband_milli = 2000;
    threshold.idle_color = Some([0, 0, 0]);
    let mut disk = doc.layers[1].clone();
    disk.id = "disk-meter".into();
    let Renderer::GradientMeter { signal_id, .. } = &mut disk.renderer else {
        panic!()
    };
    *signal_id = "disk".into();
    doc.layers.push(disk);
    let mut rt = CompiledSetup::compile(&doc).unwrap();
    let alert = |rt: &CompiledSetup| json!(rt.visualizations())["alert"].clone();
    for (value, band) in [
        (79000, None),
        (80000, Some(0)),
        (90000, Some(1)),
        (88000, Some(1)),
        (87999, Some(0)),
        (78000, Some(0)),
        (77999, None),
        (79000, None),
    ] {
        feed(&mut rt, Some(value));
        assert_eq!(alert(&rt)["band"], json!(band));
    }
    assert_eq!(alert(&rt)["resolved_rgb"], json!([0, 0, 0]));
    for value in [90000, 89000] {
        rt.set_preview_readings(|id| {
            (id == "disk").then_some(ReadingSample::Field(FieldSample::Ready(
                Milli::new(value).unwrap(),
            )))
        });
        assert_eq!(alert(&rt)["band"], 1);
    }
    rt.set_preview_readings(|_| None);
    assert!(alert(&rt)["band"].is_null());
    feed(&mut rt, Some(91000));
    assert_eq!(rt.meter_reading("disk-meter").unwrap().lit_count, 10);
    let registry = Registry::default();
    rt.observe(
        &registry.snapshot(),
        &registry.events_since(0),
        Duration::from_secs(2),
    );
    assert_eq!(alert(&rt)["health"], "stale");
    assert!(alert(&rt)["resolved_rgb"].is_null());
    feed(&mut rt, Some(79000));
    assert!(alert(&rt)["band"].is_null());
}

#[test]
fn version_and_validation_include_disabled_indicators() {
    let mut doc = dashboard();
    doc.layers[2].enabled = false;
    assert_eq!(doc.minimum_schema_version(), 7);
    assert_eq!(
        SetupDocument::from_toml(&doc.to_toml().unwrap()).unwrap(),
        doc
    );
    doc.schema_version = 6;
    assert!(doc.validate().is_err());
    doc.schema_version = 7;
    for invalid in [
        json!([]),
        json!([1, 1]),
        json!([2, 1]),
        json!([1000000000001i64]),
        json!([0, 1, 2, 3, 4, 5, 6, 7, 8]),
    ] {
        let mut broken = json!(doc);
        broken["layers"][2]["renderer"]["threshold"]["bands"] = Value::Array(
            invalid
                .as_array()
                .unwrap()
                .iter()
                .map(|v| json!({"value_milli":v,"color":[1,2,3]}))
                .collect(),
        );
        assert!(
            serde_json::from_value::<SetupDocument>(broken)
                .and_then(|d| d.validate().map_err(serde::de::Error::custom))
                .is_err()
        );
    }
    doc.layers.pop();
    assert_eq!(doc.minimum_schema_version(), 6);
}

#[test]
fn battery_pulse_only_replaces_arrows_over_weather_cpu_and_disk_alert() {
    let mut doc = dashboard();
    let pulse: SetupDocument =
        serde_json::from_str(include_str!("../examples/battery-pulse.json")).unwrap();
    doc.schema_version = pulse.schema_version;
    doc.signals.extend(pulse.signals);
    doc.layers.extend(pulse.layers);
    let mut rt = CompiledSetup::compile(&doc).unwrap();
    let info = DeviceInfo::synthetic_80he();
    let layout = KeyboardLayout::for_device(&info);
    let ctx = RenderContext {
        info: &info,
        layout: &layout,
        brightness: 255,
        palette: Default::default(),
        tick: 0,
        animation_seconds: 0.0,
    };
    feed(&mut rt, Some(90000));
    let background = rt.render(&ctx, Duration::ZERO);
    assert_eq!(&background.as_bytes()[..6], &[255, 35, 35, 45, 212, 191]);
    rt.set_preview_samples(|id| (id == "charge").then(|| MetricSample::ready(0).unwrap()));
    for ms in [0, 375, 750, 1125, 1500] {
        let t = Duration::from_millis(ms);
        rt.prepare_render(&ctx, t);
        let frame = rt.render(&ctx, t);
        for row in 0..6 {
            for col in 0..21 {
                let arrow = matches!((row, col), (4, 15) | (5, 14..=16));
                assert_eq!(
                    frame.get(row, col) != background.get(row, col),
                    arrow,
                    "at {row},{col}"
                );
            }
        }
    }
    rt.set_preview_samples(|_| None);
    rt.prepare_render(&ctx, Duration::from_secs(2));
    assert_eq!(rt.render(&ctx, Duration::from_secs(2)), background);
}
