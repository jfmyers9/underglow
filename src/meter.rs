//! Pure meter inputs and physical 80HE ANSI ramp. No clock, provider or SDK.
use crate::key_targets::canonical_coord;
use crate::layout::MatrixCoord;
use crate::render::{Color, Frame};
use crate::setup::{Metric, MetricKind};

mod numeric;
mod readings;
pub use numeric::{Milli, NumericRange, ParsedMilli};
pub use readings::{
    FieldBatch, FieldProvider, FieldSample, FieldSignal, ReadingKey, ReadingSample,
};
pub(crate) use readings::{Readings, SignalSlot};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use std::time::Duration;

/// Dense, process-local slots. Only enabled consumers create demand.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MetricSet([bool; Metric::ALL.len()]);

impl MetricSet {
    pub fn insert(&mut self, metric: Metric) {
        self.0[metric as usize] = true;
    }

    pub fn contains(self, metric: Metric) -> bool {
        self.0[metric as usize]
    }
}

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

/// Stable, non-sensitive causes for unavailable system readings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnavailableReason {
    NoBattery,
    MissingField,
    IncompatibleUnits,
    ReadFailed,
}

/// A missing observation has no numeric value. Ready zero is a valid reading.
#[derive(Clone, Copy, Debug)]
pub struct MetricSample {
    health: Health,
    reason: Option<UnavailableReason>,
    value_bp: Option<u16>,
}

impl MetricSample {
    pub const WARMING: Self = Self {
        health: Health::Warming,
        reason: None,
        value_bp: None,
    };
    pub const STALE: Self = Self {
        health: Health::Stale,
        reason: None,
        value_bp: None,
    };
    pub const UNAVAILABLE: Self = Self {
        health: Health::Unavailable,
        reason: None,
        value_bp: None,
    };

    pub fn unavailable(reason: UnavailableReason) -> Self {
        Self {
            reason: Some(reason),
            ..Self::UNAVAILABLE
        }
    }

    pub fn reason(self) -> Option<UnavailableReason> {
        self.reason
    }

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
            return Err("metric value must be 0–10000 basis points");
        }
        Ok(Self {
            health: Health::Ready,
            reason: None,
            value_bp: Some(value_bp),
        })
    }
}

/// Provider metadata travels with the exact sample used to produce the frame.
#[derive(Clone, Copy, Debug)]
pub struct MetricObservation {
    pub sample: MetricSample,
    pub sequence: u64,
    pub age: Option<Duration>,
}

impl Default for MetricObservation {
    fn default() -> Self {
        Self {
            sample: MetricSample::UNAVAILABLE,
            sequence: 0,
            age: None,
        }
    }
}

impl MetricObservation {
    fn advance(&mut self, metric: Metric, elapsed: Duration) {
        if let Some(age) = &mut self.age {
            *age = age.saturating_add(elapsed);
            if self.sample.is_ready() && *age >= metric.max_age() {
                self.sample = MetricSample::STALE;
            }
        }
    }
}

/// One immutable frame of raw observations, shared across named ranges and layers.
#[derive(Clone, Copy, Debug, Default)]
pub struct MetricSnapshot([MetricObservation; Metric::ALL.len()]);

impl MetricSnapshot {
    /// Read each requested cache once. Missing slots always start unavailable.
    pub fn capture(required: MetricSet, mut read: impl FnMut(Metric) -> MetricObservation) -> Self {
        let mut snapshot = Self::default();
        for &metric in Metric::ALL {
            if required.contains(metric) {
                let mut reading = read(metric);
                if metric.kind() == MetricKind::Boolean
                    && reading
                        .sample
                        .value_bp()
                        .is_some_and(|bp| !matches!(bp, 0 | 10_000))
                {
                    reading.sample = MetricSample::UNAVAILABLE;
                }
                reading.advance(metric, Duration::ZERO);
                snapshot.0[metric as usize] = reading;
            }
        }
        snapshot
    }

    /// A private preview value has no provider clock or sequence.
    pub fn single(metric: Metric, sample: MetricSample) -> Self {
        let mut required = MetricSet::default();
        required.insert(metric);
        Self::capture(required, |_| MetricObservation {
            sample,
            ..Default::default()
        })
    }

    pub fn get(&self, metric: Metric) -> MetricObservation {
        self.0[metric as usize]
    }

    /// Advance the cached copy between frames without renewing provider demand.
    pub(crate) fn advance(&mut self, elapsed: Duration) {
        for &metric in Metric::ALL {
            self.0[metric as usize].advance(metric, elapsed);
        }
    }

    pub(crate) fn retained(&self, previous: MetricSet, required: MetricSet) -> Self {
        let mut retained = Self::default();
        for &metric in Metric::ALL {
            if previous.contains(metric) && required.contains(metric) {
                retained.0[metric as usize] = self.get(metric);
            }
        }
        retained
    }
}

/// Borrow the raw publication before any renderer-specific clamping.
/// System ranges are in basis points and field ranges are in thousandths.
#[derive(Clone, Copy, Debug)]
pub struct SignalReading<'a> {
    pub signal_id: &'a str,
    pub signal_name: &'a str,
    pub provider: Option<FieldProvider>,
    pub unit: Option<&'a str>,
    pub sample: ReadingSample,
    min: i64,
    max: i64,
}

impl<'a> SignalReading<'a> {
    fn new(signal: &'a readings::Binding, sample: ReadingSample) -> Self {
        Self {
            signal_id: &signal.id,
            signal_name: &signal.name,
            provider: signal.provider,
            unit: signal.unit.as_deref(),
            sample,
            min: signal.min,
            max: signal.max,
        }
    }

    /// Exact clamped input fraction shared by meters and pulse periods.
    pub(crate) fn fraction(self) -> Option<(i128, i128)> {
        let raw = match self.sample {
            ReadingSample::System(sample) => i64::from(sample.value_bp()?),
            ReadingSample::Field(_) => self.sample.value_milli()?.get(),
        };
        let min = i128::from(self.min);
        Some((
            i128::from(raw.clamp(self.min, self.max)) - min,
            i128::from(self.max) - min,
        ))
    }

    pub(crate) fn meter(self, coordinates: &'a [MatrixCoord]) -> MeterReading<'a> {
        let (value_bp, value_milli) = match self.sample {
            ReadingSample::System(sample) => (sample.value_bp(), None),
            ReadingSample::Field(_) => (None, self.sample.value_milli().map(Milli::get)),
        };
        let fraction = self.fraction();
        // Coverage uses the exact clamped fraction, never the display percentage.
        MeterReading {
            signal_id: self.signal_id,
            signal_name: self.signal_name,
            provider: self.provider,
            health: self.sample.health(),
            value_bp,
            value_milli,
            unit: self.unit,
            normalized_bp: fraction.map(|(v, span)| ((10_000 * v + span / 2) / span) as u16),
            lit_count: fraction.map_or(0, |(v, span)| {
                (coordinates.len() as i128 * v / span) as usize
            }),
            coordinates,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct MeterReading<'a> {
    pub signal_id: &'a str,
    pub signal_name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<FieldProvider>,
    pub health: Health,
    pub value_bp: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_milli: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<&'a str>,
    pub normalized_bp: Option<u16>,
    pub lit_count: usize,
    #[serde(skip)]
    coordinates: &'a [MatrixCoord],
}

impl MeterReading<'_> {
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
