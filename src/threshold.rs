//! Discrete, inclusive lower bounds in the signal's native thousandths.
use crate::{color_scale::ColorStop, meter::Milli};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Threshold {
    pub bands: Vec<ColorStop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_color: Option<[u8; 3]>,
    #[serde(default)]
    pub deadband_milli: i64,
}

impl Threshold {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !(1..=8).contains(&self.bands.len()) {
            return Err("a threshold indicator requires 1 to 8 bands");
        }
        if !(0..=Milli::LIMIT).contains(&self.deadband_milli) {
            return Err("exit margin must be between 0 and one billion units");
        }
        for band in &self.bands {
            Milli::new(band.value_milli)?;
        }
        if self
            .bands
            .windows(2)
            .any(|p| p[0].value_milli >= p[1].value_milli)
        {
            return Err("thresholds must be strictly increasing");
        }
        Ok(())
    }

    /// Rising readings enter immediately. On the way down, test each
    /// previously crossed boundary with the exit margin, even on large jumps.
    pub fn resolve(&self, value: Milli, previous: Option<usize>) -> Option<usize> {
        self.bands.iter().enumerate().rev().find_map(|(i, b)| {
            let margin = if previous.is_some_and(|p| p >= i) {
                self.deadband_milli
            } else {
                0
            };
            (value.get() >= b.value_milli - margin).then_some(i)
        })
    }

    pub fn color(&self, band: Option<usize>) -> Option<[u8; 3]> {
        band.map(|i| self.bands[i].color).or(self.idle_color)
    }
}
