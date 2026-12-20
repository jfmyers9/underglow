//! Pure CPU meter inputs and physical 80HE ANSI ramp. No clock, provider or SDK.
use crate::key_targets::canonical_coord;
use crate::layout::MatrixCoord;
use crate::render::{Color, Frame};
use crate::setup::SignalDefinition;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

pub const MAX_SAMPLE_AGE: std::time::Duration = std::time::Duration::from_secs(3);

pub const KEYS: [&str; 12] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
];

/// Physical order is independent of selector order and matrix row stride.
pub static COORDS: LazyLock<[MatrixCoord; KEYS.len()]> =
    LazyLock::new(|| KEYS.map(|key| canonical_coord(key).expect("canonical F-key")));

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Health {
    Warming,
    Ready,
    Stale,
    Unavailable,
}

/// The caller owns freshness. A missing observation has no numeric value.
#[derive(Clone, Copy, Debug)]
pub struct CpuSample {
    health: Health,
    value_bp: Option<u16>,
}

impl CpuSample {
    pub const WARMING: Self = Self {
        health: Health::Warming,
        value_bp: None,
    };
    pub const STALE: Self = Self {
        health: Health::Stale,
        value_bp: None,
    };
    pub const UNAVAILABLE: Self = Self {
        health: Health::Unavailable,
        value_bp: None,
    };

    pub fn health(self) -> Health {
        self.health
    }

    pub fn value_bp(self) -> Option<u16> {
        self.value_bp
    }

    pub(crate) fn is_ready(self) -> bool {
        self.value_bp.is_some()
    }

    pub fn ready(value_bp: u16) -> Result<Self, &'static str> {
        if value_bp > 10_000 {
            return Err("CPU usage must be 0–10000 basis points");
        }
        Ok(Self {
            health: Health::Ready,
            value_bp: Some(value_bp),
        })
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct MeterReading<'a> {
    pub signal_id: &'a str,
    pub signal_name: &'a str,
    pub health: Health,
    pub value_bp: Option<u16>,
    pub normalized_bp: Option<u16>,
    pub lit_count: usize,
    #[serde(skip)]
    coordinates: &'a [MatrixCoord],
}

impl<'a> MeterReading<'a> {
    pub(crate) fn new(
        signal: &'a SignalDefinition,
        sample: CpuSample,
        coordinates: &'a [MatrixCoord],
    ) -> Self {
        let span = u32::from(signal.max_bp - signal.min_bp);
        let value = sample
            .value_bp
            .map(|raw| u32::from(raw.clamp(signal.min_bp, signal.max_bp) - signal.min_bp));
        // Compute coverage from the exact fraction, never a rounded percentage.
        Self {
            signal_id: &signal.id,
            signal_name: &signal.name,
            health: sample.health,
            value_bp: sample.value_bp,
            normalized_bp: value.map(|v| ((10_000 * v + span / 2) / span) as u16),
            coordinates,
            lit_count: value.map_or(0, |v| (coordinates.len() as u32 * v / span) as usize),
        }
    }

    pub(crate) fn frame(self, colors: &[[u8; 3]; 3], brightness: u8) -> Frame {
        let mut frame = Frame::transparent();
        // A single key fills only at full scale and uses the high stop.
        let last = self.coordinates.len().saturating_sub(1);
        for (i, &coord) in self.coordinates.iter().take(self.lit_count).enumerate() {
            let position = if last == 0 {
                255
            } else {
                ((i * 255 + last / 2) / last) as u8
            };
            let [r, g, b] = crate::ripple::color_gradient(colors, position);
            frame.set_coord(coord, Color::new(r, g, b).scale(brightness));
            frame.set_alpha_coord(coord, 255);
        }
        frame
    }
}
