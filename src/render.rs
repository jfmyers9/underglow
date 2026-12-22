use crate::device::DeviceInfo;
use crate::layout::{KeyboardLayout, LIGHT_BAR_LEN, MatrixCoord};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::fmt;

pub const MAX_ROWS: usize = 6;
pub const MAX_COLUMNS: usize = 21;
pub const RGB_CHANNELS: usize = 3;
pub const FRAME_BYTES: usize = MAX_ROWS * MAX_COLUMNS * RGB_CHANNELS;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Color {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl Color {
    pub const BLACK: Self = Self::new(0, 0, 0);

    pub const fn new(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }

    pub fn scale(self, max_channel: u8) -> Self {
        let scale = |value: u8| ((u16::from(value) * u16::from(max_channel)) / 255) as u8;
        Self::new(scale(self.red), scale(self.green), scale(self.blue))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Frame {
    bytes: [u8; FRAME_BYTES],
    /// Renderer coverage, independent of RGB. Existing frames remain opaque.
    alpha: [u8; MAX_ROWS * MAX_COLUMNS],
    light_bar: [Color; LIGHT_BAR_LEN],
    light_bar_alpha: [u8; LIGHT_BAR_LEN],
}

impl Frame {
    pub fn black() -> Self {
        Self {
            bytes: [0; FRAME_BYTES],
            alpha: [255; MAX_ROWS * MAX_COLUMNS],
            light_bar: [Color::BLACK; LIGHT_BAR_LEN],
            light_bar_alpha: [0; LIGHT_BAR_LEN],
        }
    }

    pub fn transparent() -> Self {
        Self {
            bytes: [0; FRAME_BYTES],
            alpha: [0; MAX_ROWS * MAX_COLUMNS],
            light_bar: [Color::BLACK; LIGHT_BAR_LEN],
            light_bar_alpha: [0; LIGHT_BAR_LEN],
        }
    }

    pub fn alpha(&self, row: usize, column: usize) -> u8 {
        if row >= MAX_ROWS || column >= MAX_COLUMNS {
            return 0;
        }
        self.alpha[row * MAX_COLUMNS + column]
    }

    pub fn alpha_coord(&self, coord: MatrixCoord) -> u8 {
        if let Some(i) = coord.light_bar_index() {
            return self.light_bar_alpha[i];
        }
        self.alpha(usize::from(coord.row), usize::from(coord.column))
    }

    pub fn set_alpha(&mut self, row: usize, column: usize, alpha: u8) {
        if row < MAX_ROWS && column < MAX_COLUMNS {
            self.alpha[row * MAX_COLUMNS + column] = alpha;
        }
    }

    pub fn set_alpha_coord(&mut self, coord: MatrixCoord, alpha: u8) {
        if let Some(i) = coord.light_bar_index() {
            self.light_bar_alpha[i] = alpha;
            return;
        }
        self.set_alpha(usize::from(coord.row), usize::from(coord.column), alpha);
    }

    pub fn set(&mut self, row: usize, column: usize, color: Color) {
        if row >= MAX_ROWS || column >= MAX_COLUMNS {
            return;
        }

        let offset = ((row * MAX_COLUMNS) + column) * RGB_CHANNELS;
        self.bytes[offset] = color.red;
        self.bytes[offset + 1] = color.green;
        self.bytes[offset + 2] = color.blue;
    }

    pub fn set_coord(&mut self, coord: MatrixCoord, color: Color) {
        if let Some(i) = coord.light_bar_index() {
            self.light_bar[i] = color;
            return;
        }
        self.set(usize::from(coord.row), usize::from(coord.column), color);
    }

    pub fn get(&self, row: usize, column: usize) -> Color {
        if row >= MAX_ROWS || column >= MAX_COLUMNS {
            return Color::BLACK;
        }

        let offset = ((row * MAX_COLUMNS) + column) * RGB_CHANNELS;
        Color::new(
            self.bytes[offset],
            self.bytes[offset + 1],
            self.bytes[offset + 2],
        )
    }

    pub fn get_coord(&self, coord: MatrixCoord) -> Color {
        if let Some(i) = coord.light_bar_index() {
            return self.light_bar[i];
        }
        self.get(usize::from(coord.row), usize::from(coord.column))
    }

    pub fn light_bar_colors(&self) -> Option<[[u8; 3]; LIGHT_BAR_LEN]> {
        self.light_bar_alpha
            .iter()
            .any(|&alpha| alpha != 0)
            .then(|| {
                std::array::from_fn(|i| {
                    let c = if self.light_bar_alpha[i] == 0 {
                        Color::BLACK
                    } else {
                        self.light_bar[i]
                    };
                    [c.red, c.green, c.blue]
                })
            })
    }

    /// Legacy single-color previews only describe a uniform strip.
    pub fn light_bar(&self) -> Option<Color> {
        let colors = self.light_bar_colors()?;
        let [r, g, b] = colors[0];
        colors
            .iter()
            .all(|c| *c == colors[0])
            .then_some(Color::new(r, g, b))
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, Eq, PartialEq, ValueEnum)]
#[serde(rename_all = "kebab-case")]
#[derive(Default)]
pub enum PaletteName {
    #[default]
    Wooting,
    Cyberpunk,
    Ocean,
    Heat,
    Terminal,
}

impl fmt::Display for PaletteName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}",
            self.to_possible_value()
                .expect("palette has value")
                .get_name()
        )
    }
}

#[derive(Clone, Debug)]
pub struct Palette {
    colors: &'static [[u8; 3]],
}

impl PaletteName {
    pub fn palette(self) -> Palette {
        let name = match self {
            Self::Wooting => "wooting",
            Self::Cyberpunk => "cyberpunk",
            Self::Ocean => "ocean",
            Self::Heat => "heat",
            Self::Terminal => "terminal",
        };
        Palette {
            colors: crate::ripple::palette_colors(name),
        }
    }
}

impl Palette {
    pub fn color_count(&self) -> usize {
        self.colors.len()
    }
    pub fn sample(&self, tick: u32) -> Color {
        let [r, g, b] = self.colors[usize::try_from(tick).unwrap_or(0) % self.colors.len()];
        Color::new(r, g, b)
    }

    pub fn gradient(&self, position: u8) -> Color {
        let [r, g, b] = crate::ripple::color_gradient(self.colors, position);
        Color::new(r, g, b)
    }
}

#[derive(Clone, Debug)]
pub struct RenderContext<'a> {
    /// Speed-adjusted elapsed seconds for decorative effects; never a frame count.
    pub animation_seconds: f64,
    pub info: &'a DeviceInfo,
    pub layout: &'a KeyboardLayout,
    pub brightness: u8,
    pub palette: PaletteName,
    pub tick: u32,
}

pub fn pulse_wave(tick: u32, period: u32) -> u8 {
    let period = period.max(2);
    let phase = tick % period;
    let half = period / 2;
    if phase < half {
        ((phase * 255) / half) as u8
    } else {
        (((period - phase) * 255) / half) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_uses_official_full_matrix_size() {
        assert_eq!(Frame::black().as_bytes().len(), 6 * 21 * 3);
    }

    #[test]
    fn frame_ignores_out_of_bounds_writes() {
        let mut frame = Frame::black();

        frame.set(MAX_ROWS, 0, Color::new(255, 0, 0));
        frame.set(0, MAX_COLUMNS, Color::new(0, 255, 0));

        assert!(frame.as_bytes().iter().all(|channel| *channel == 0));
        assert_eq!(frame.get(MAX_ROWS, 0), Color::BLACK);
    }

    #[test]
    fn palette_gradient_samples_endpoints() {
        let palette = PaletteName::Heat.palette();
        assert_eq!(palette.gradient(0), Color::new(80, 0, 0));
        assert_eq!(palette.gradient(255), Color::new(255, 220, 64));
    }
}
