//! Map one raw reading to a uniform color. Stop positions belong to the layer,
//! so a meter sharing the same signal can clamp at a different maximum.
use crate::{
    compositor::KeyMask,
    layout::KeyboardLayout,
    meter::{Milli, ReadingSample},
    render::{Color, Frame},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColorStop {
    pub value_milli: i64,
    pub color: [u8; 3],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TemperatureUnit {
    Celsius,
    Fahrenheit,
}

/// An immutable, validated ramp. Construction happens outside the frame loop.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub struct ColorScale {
    stops: Box<[ColorStop]>,
}

impl<'de> Deserialize<'de> for ColorScale {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let stops = Vec::<ColorStop>::deserialize(deserializer)?;
        Self::new(&stops).map_err(serde::de::Error::custom)
    }
}

impl ColorScale {
    pub fn new(stops: &[ColorStop]) -> Result<Self, &'static str> {
        if !(2..=8).contains(&stops.len()) {
            return Err("a color scale requires 2 to 8 stops");
        }
        for stop in stops {
            Milli::new(stop.value_milli)?;
        }
        if stops
            .windows(2)
            .any(|s| s[0].value_milli >= s[1].value_milli)
        {
            return Err("color stop values must be strictly increasing");
        }
        Ok(Self {
            stops: stops.into(),
        })
    }

    pub fn stops(&self) -> &[ColorStop] {
        &self.stops
    }

    /// Choose stops in the source's unit, without converting the observation.
    pub fn temperature(unit: TemperatureUnit) -> Self {
        let stops = [
            (-10, [50, 100, 245]),
            (0, [34, 211, 238]),
            (15, [74, 222, 128]),
            (25, [245, 158, 11]),
            (35, [244, 63, 94]),
        ]
        .map(|(celsius, color)| ColorStop {
            value_milli: match unit {
                TemperatureUnit::Celsius => celsius * 1000,
                TemperatureUnit::Fahrenheit => celsius * 1800 + 32_000,
            },
            color,
        });
        Self::new(&stops).expect("valid temperature preset")
    }

    /// Interpolate encoded RGB directly in the stop interval. Nonnegative
    /// weights round ties up even when a channel decreases across the stop.
    pub fn resolve(&self, value: Milli) -> Color {
        let x = i128::from(value.get());
        let right = self.stops.partition_point(|s| s.value_milli < value.get());
        let [r, g, b] = if right == 0 {
            self.stops[0].color
        } else if right == self.stops.len() {
            self.stops[right - 1].color
        } else {
            let left = self.stops[right - 1];
            let right = self.stops[right];
            let a = i128::from(left.value_milli);
            let b = i128::from(right.value_milli);
            let span = b - a;
            std::array::from_fn(|i| {
                let sum =
                    i128::from(left.color[i]) * (b - x) + i128::from(right.color[i]) * (x - a);
                ((sum + span / 2) / span) as u8
            })
        };
        Color::new(r, g, b)
    }

    /// Draw a compositor contribution at the combined layer/global brightness.
    /// Missing data leaves the layer transparent. Ready black still covers keys.
    pub fn render(
        &self,
        sample: ReadingSample,
        layout: &KeyboardLayout,
        mask: &KeyMask,
        brightness: u8,
    ) -> Frame {
        let mut frame = Frame::transparent();
        let Some(value) = sample.value_milli() else {
            return frame;
        };
        let color = self.resolve(value).scale(brightness);
        for key in layout.keys().iter().filter(|key| mask.contains(key)) {
            frame.set_coord(key.coord, color);
            frame.set_alpha_coord(key.coord, 255);
        }
        frame
    }
}
