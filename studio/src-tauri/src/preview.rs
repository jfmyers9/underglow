//! Render live or simulated values privately using the bundled CPU setup.
use serde::Serialize;
use std::sync::Mutex;
use std::time::Duration;
use underglow::device::DeviceInfo;
use underglow::layer_runtime::CompiledSetup;
use underglow::layout::KeyboardLayout;
use underglow::meter::{COORDS, CpuSample, KEYS};
use underglow::render::RenderContext;
use underglow::setup::SetupDocument;

pub struct Preview {
    runtime: Mutex<CompiledSetup>,
    info: DeviceInfo,
    layout: KeyboardLayout,
}

#[derive(Serialize)]
pub struct MeterFrame {
    value_bp: u16,
    brightness: u8,
    lit_count: usize,
    rgb: [[u8; 3]; KEYS.len()],
}

impl Preview {
    pub fn new() -> Result<Self, String> {
        let document: SetupDocument =
            serde_json::from_str(include_str!("../../../examples/cpu-meter.json"))
                .map_err(|e| e.to_string())?;
        let runtime = CompiledSetup::compile(&document)?;
        let info = DeviceInfo::synthetic_80he();
        runtime.validate_device(&info)?;
        let layout = KeyboardLayout::for_device(&info);
        Ok(Self {
            runtime: Mutex::new(runtime),
            info,
            layout,
        })
    }

    fn render(&self, value_bp: u16, brightness: u8) -> Result<MeterFrame, &'static str> {
        let sample = CpuSample::ready(value_bp)?;
        let mut runtime = self.runtime.lock().map_err(|_| "preview unavailable")?;
        runtime.set_cpu_sample(sample);
        let ctx = RenderContext {
            info: &self.info,
            layout: &self.layout,
            brightness,
            palette: Default::default(),
            tick: 0,
            animation_seconds: 0.0,
        };
        let frame = runtime.render(&ctx, Duration::ZERO);
        let reading = runtime.meter_reading("meter").ok_or("missing meter")?;
        Ok(MeterFrame {
            value_bp,
            brightness,
            lit_count: reading.lit_count,
            rgb: COORDS.map(|coord| {
                let pixel = frame.get_coord(coord);
                [pixel.red, pixel.green, pixel.blue]
            }),
        })
    }
}

#[tauri::command]
pub fn preview_meter(
    preview: tauri::State<'_, Preview>,
    value_bp: u16,
    brightness: u8,
) -> Result<MeterFrame, &'static str> {
    preview.render(value_bp, brightness)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_preview_packs_only_the_canonical_function_row() {
        let preview = Preview::new().unwrap();
        let half = preview.render(5000, 255).unwrap();
        assert_eq!(half.lit_count, 6);
        assert_eq!(half.rgb[0], [45, 212, 191]);
        assert_eq!(half.rgb[5], [231, 191, 73]);
        assert_eq!(half.rgb[6..], [[0; 3]; 6]);
        assert_eq!(preview.render(10000, 255).unwrap().rgb[11], [246, 79, 97]);
        assert_eq!(preview.render(10000, 128).unwrap().rgb[11], [123, 39, 48]);
        assert_eq!(preview.render(0, 255).unwrap().rgb, [[0; 3]; 12]);
        assert!(preview.render(10001, 255).is_err());
    }
}
