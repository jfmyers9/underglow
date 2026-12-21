//! Signed fixed-point measurements. Conversion happens at the provider boundary,
//! before rendering, and never passes through a floating-point representation.
use serde_json::value::RawValue;

/// Thousandths of a declared unit, bounded to ±1 billion whole units.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Milli(i64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParsedMilli {
    pub value: Milli,
    pub rounded: bool,
}

impl Milli {
    pub const LIMIT: i64 = 1_000_000_000_000;

    /// Basis points are hundredths of a percent. Even u16::MAX fits exactly.
    pub(super) fn from_basis_points(bp: u16) -> Self {
        Self(i64::from(bp) * 10)
    }

    pub fn new(scaled: i64) -> Result<Self, &'static str> {
        if !(-Self::LIMIT..=Self::LIMIT).contains(&scaled) {
            return Err("measurement exceeds one billion units");
        }
        Ok(Self(scaled))
    }

    pub fn get(self) -> i64 {
        self.0
    }

    /// Validate a single JSON token, including exponent syntax. Strings and
    /// booleans are not numbers. Preserve the original digits at rounding ties.
    pub fn parse_json(input: &str) -> Result<ParsedMilli, &'static str> {
        let token = serde_json::from_str::<&RawValue>(input)
            .map_err(|_| "invalid JSON number")?
            .get();
        let unsigned = token.strip_prefix('-').unwrap_or(token);
        if !unsigned.as_bytes()[0].is_ascii_digit() {
            return Err("expected a JSON number");
        }
        let (mantissa, exponent) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, "0"));
        // JSON syntax was checked above. Exponents outside i64 are necessarily
        // overflow or underflow for a nonzero mantissa of any supported length.
        let exponent = exponent.parse::<i64>().unwrap_or_else(|_| {
            if exponent.starts_with('-') {
                i64::MIN
            } else {
                i64::MAX
            }
        });
        let whole = mantissa.find('.').unwrap_or(mantissa.len());
        let mut digits = mantissa
            .bytes()
            .filter(|&b| b != b'.')
            .map(|b| i64::from(b - b'0'))
            .peekable();
        let mut leading = 0;
        while digits.next_if_eq(&0).is_some() {
            leading += 1;
        }
        if digits.peek().is_none() {
            return Ok(ParsedMilli {
                value: Self(0),
                rounded: false,
            });
        }

        // Number of significant decimal places to retain after scaling by 1000.
        // At most 13 digits can fit. Never compute an unbounded power of ten.
        let places = (whole as i64 - leading + 3).saturating_add(exponent);
        if places > 13 {
            return Err("measurement exceeds one billion units");
        }
        if places < 0 {
            return Ok(ParsedMilli {
                value: Self(0),
                rounded: true,
            });
        }
        let mut scaled = 0;
        for _ in 0..places {
            scaled = scaled * 10 + digits.next().unwrap_or(0);
        }
        let next = digits.next().unwrap_or(0);
        let rounded = next != 0 || digits.any(|d| d != 0);
        if scaled == Self::LIMIT && rounded {
            return Err("measurement exceeds one billion units");
        }
        if next >= 5 {
            scaled += 1;
        }
        let value = Self::new(if token.starts_with('-') {
            -scaled
        } else {
            scaled
        })?;
        Ok(ParsedMilli { value, rounded })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NumericRange {
    pub(super) min: Milli,
    pub(super) max: Milli,
}

impl NumericRange {
    pub fn min(self) -> Milli {
        self.min
    }
    pub fn max(self) -> Milli {
        self.max
    }
    pub fn new(min: Milli, max: Milli) -> Result<Self, &'static str> {
        if min >= max {
            return Err("minimum must be less than maximum after rounding");
        }
        Ok(Self { min, max })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_conversion_preserves_ties_signs_and_precision_loss() {
        for (input, expected, rounded) in [
            ("-3.5", -3500, false),
            ("0.0005", 1, true),
            ("-0.0005", -1, true),
            ("-0.00049", 0, true),
            ("4.800000", 4800, false),
            ("5e-4", 1, true),
            (" 2.01E+2 ", 201000, false),
            ("0.000000123e6", 123, false),
            ("-12345.678499999999999999", -12345678, true),
            ("-12345.678500000000000001", -12345679, true),
            ("1e-999999999999999999999", 0, true),
            ("-0e999999999999999999999", 0, false),
            ("1e9", Milli::LIMIT, false),
            ("-999999999.9995", -Milli::LIMIT, true),
        ] {
            let result = Milli::parse_json(input).unwrap();
            assert_eq!(
                (result.value.get(), result.rounded),
                (expected, rounded),
                "{input}"
            );
        }
    }

    #[test]
    fn rejects_non_numbers_out_of_bounds_and_collapsed_ranges() {
        for token in [
            "",
            "01",
            "+1",
            "1.",
            "NaN",
            "Infinity",
            "null",
            "true",
            "[]",
            "{}",
            r#""42""#,
            "1 2",
            "1e999999999999999999999",
            "1000000000.0001",
            "-1000000001",
        ] {
            assert!(Milli::parse_json(token).is_err(), "{token}");
        }
        assert!(Milli::new(i64::MIN).is_err());
        let a = Milli::parse_json("0.0011").unwrap().value;
        let b = Milli::parse_json("0.0014").unwrap().value;
        assert!(NumericRange::new(a, b).is_err());
        assert!(NumericRange::new(a, Milli::new(-1).unwrap()).is_err());
    }
}
