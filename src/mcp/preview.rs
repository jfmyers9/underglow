use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use underglow::device::DeviceInfo;
use underglow::key_targets;
use underglow::layer_runtime::CompiledSetup;
use underglow::layout::{KeyboardLayout, MatrixCoord};
use underglow::meter::MetricSample;
use underglow::render::{Color, Frame, RenderContext};
use underglow::setup::{Metric, SetupDocument};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    pub proposal_id: String,
    signal_id: String,
    value_bp: u16,
}

pub fn result(doc: &SetupDocument, args: Preview) -> Result<Value, String> {
    let signal = doc
        .signals
        .iter()
        .find(|signal| signal.id == args.signal_id)
        .ok_or("Choose a system signal ID from get_setup.")?;
    if signal.metric == Metric::BatteryCharging && !matches!(args.value_bp, 0 | 10000) {
        return Err("A charging preview accepts 0 (off) or 10000 (on).".into());
    }
    let sample = MetricSample::ready(args.value_bp)?;
    let info = DeviceInfo::synthetic_80he();
    let layout = KeyboardLayout::for_device(&info);
    let context = RenderContext {
        info: &info,
        layout: &layout,
        brightness: underglow::DEFAULT_BRIGHTNESS,
        palette: Default::default(),
        animation_seconds: 0.0,
        tick: 0,
    };
    let mut setup = CompiledSetup::compile(doc)?;
    setup.set_preview_samples(|id| (id == args.signal_id).then_some(sample));
    setup.preview_tick(0);
    let frame = setup.render(&context, Duration::ZERO);
    let mut named_keys = key_targets::names()
        .into_iter()
        .filter_map(|name| {
            let coord = key_targets::canonical_coord(&name)?;
            Some((coord, name))
        })
        .collect::<Vec<_>>();
    named_keys.sort_by_key(|(coord, _)| (coord.row, coord.column));
    let lit_keys = named_keys
        .iter()
        .filter(|(coord, _)| frame.get_coord(*coord) != Color::BLACK)
        .map(|(_, name)| name)
        .collect::<Vec<_>>();
    let png = encode_png(&layout, &frame, &named_keys)?;
    let mut response = super::tools::result(json!({
        "proposal_id": args.proposal_id,
        "signal_id": args.signal_id,
        "simulated_value_bp": args.value_bp,
        "lit_keys": lit_keys
    }));
    response["content"]
        .as_array_mut()
        .expect("text content")
        .push(json!({
            "type": "image",
            "data": STANDARD.encode(png),
            "mimeType": "image/png"
        }));
    Ok(response)
}

fn encode_png(
    layout: &KeyboardLayout,
    frame: &Frame,
    named_keys: &[(MatrixCoord, String)],
) -> Result<Vec<u8>, String> {
    const CELL: f32 = 36.0;
    const PADDING: usize = 12;
    const KEY: usize = 27;
    let width = (layout.width * CELL).ceil() as usize + 2 * PADDING + KEY;
    let height = (layout.height * CELL).ceil() as usize + 2 * PADDING + KEY;
    let mut pixels = [13u8, 16, 22].repeat(width * height);
    for key in layout.keys() {
        if !named_keys.iter().any(|(coord, _)| *coord == key.coord) {
            continue;
        }
        let x = PADDING + (key.x * CELL).round() as usize;
        let y = PADDING + (key.y * CELL).round() as usize;
        let color = frame.get_coord(key.coord);
        let fill = if color == Color::BLACK {
            [33, 39, 51]
        } else {
            [color.red, color.green, color.blue]
        };
        for row in y..(y + KEY).min(height) {
            let start = (row * width + x) * 3;
            let end = (row * width + (x + KEY).min(width)) * 3;
            if let Some(rect) = pixels.get_mut(start..end) {
                for pixel in rect.chunks_exact_mut(3) {
                    pixel.copy_from_slice(&fill);
                }
            }
        }
    }
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgb);
    {
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer
            .write_image_data(&pixels)
            .map_err(|e| e.to_string())?;
        writer.finish().map_err(|e| e.to_string())?;
    }
    Ok(png)
}
