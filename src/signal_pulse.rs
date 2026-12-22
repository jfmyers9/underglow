//! A signal controls the duration of a full dim → bright → dim cycle.
//! No provider work, time source or frame-rate assumptions live here.
use crate::meter::SignalReading;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalPulse {
    pub color: [u8; 3],
    pub period_at_min_ms: u32,
    pub period_at_max_ms: u32,
    pub low_brightness: u8,
    pub high_brightness: u8,
}

impl Default for SignalPulse {
    fn default() -> Self {
        Self {
            color: [52, 211, 153],
            period_at_min_ms: 1500,
            period_at_max_ms: 6000,
            low_brightness: 38,
            high_brightness: 255,
        }
    }
}

impl SignalPulse {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !(1000..=30000).contains(&self.period_at_min_ms)
            || !(1000..=30000).contains(&self.period_at_max_ms)
        {
            return Err("Signal pulse periods must be 1 to 30 seconds.");
        }
        if self.low_brightness >= self.high_brightness {
            return Err("Pulse low brightness must be below high brightness.");
        }
        Ok(())
    }

    pub(crate) fn period_ms(self, reading: SignalReading<'_>) -> Option<u32> {
        let (offset, span) = reading.fraction()?;
        let sum = (span - offset) * i128::from(self.period_at_min_ms)
            + offset * i128::from(self.period_at_max_ms);
        Some(((sum + span / 2) / span) as u32)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Breath {
    anchor: Duration,
    phase: f64,
    pub period_ms: u32,
    pub brightness: u8,
}

impl Breath {
    /// Anchor only at activation and rate changes. Sampling a frame twice or
    /// skipping intermediate frames cannot change the phase at the next tick.
    pub fn sample(
        previous: Option<Self>,
        now: Duration,
        pulse: SignalPulse,
        period_ms: u32,
        steady: bool,
    ) -> Self {
        let mut state = previous.filter(|s| s.anchor <= now).unwrap_or(Self {
            anchor: now,
            phase: 0.,
            period_ms,
            brightness: pulse.low_brightness,
        });
        let cycle_ns = u128::from(state.period_ms) * 1_000_000;
        let delta_ns = (now - state.anchor).as_nanos() % cycle_ns;
        let phase = (state.phase + delta_ns as f64 / cycle_ns as f64).fract();
        if period_ms != state.period_ms {
            state.anchor = now;
            state.phase = phase;
            state.period_ms = period_ms;
        }
        let weight = (1.0 - (phase * std::f64::consts::TAU).cos()) / 2.0;
        state.brightness = if steady {
            pulse.high_brightness
        } else {
            pulse.low_brightness
                + (weight * f64::from(pulse.high_brightness - pulse.low_brightness)).round() as u8
        };
        state
    }
}
