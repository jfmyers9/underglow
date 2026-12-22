//! Declarative visibility rules for signal renderers. Compile names once and
//! evaluate against the same immutable samples the renderers consume.
use crate::meter::{FieldSignal, Milli, ReadingSample, Readings, SignalSlot};
use crate::setup::{MetricKind, SetupDocument};
use serde::{Deserialize, Serialize};

pub const MAX_CONDITIONS: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MatchMode {
    All,
    Any,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Pass,
    Fail,
    Unknown,
}

impl MatchMode {
    fn reduce(self, rows: &[Verdict]) -> Verdict {
        use Verdict::*;
        let (decisive, unanimous) = match self {
            Self::All => (Fail, Pass),
            Self::Any => (Pass, Fail),
        };
        if rows.contains(&decisive) {
            decisive
        } else if rows.contains(&Unknown) {
            Unknown
        } else {
            unanimous
        }
    }
}

/// Numeric operands are raw thousandths of the signal's displayed unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Comparison {
    Lt(Milli),
    Lte(Milli),
    Gt(Milli),
    Gte(Milli),
    Eq(Milli),
    Ne(Milli),
    IsOn,
    IsOff,
}

impl Comparison {
    fn validate(self, kind: Option<MetricKind>) -> Result<(), &'static str> {
        use Comparison::*;
        match (kind, self) {
            (Some(MetricKind::Boolean), IsOn | IsOff) => Ok(()),
            (Some(MetricKind::Boolean), _) => Err("charging requires is-on or is-off"),
            (_, IsOn | IsOff) => Err("is-on and is-off require a boolean signal"),
            (Some(MetricKind::Percentage), Lt(n) | Lte(n) | Gt(n) | Gte(n) | Eq(n) | Ne(n))
                if !(0..=100_000).contains(&n.get()) || n.get() % 10 != 0 =>
            {
                Err("percentage must be 0 to 100 with at most two decimal places")
            }
            _ => Ok(()),
        }
    }

    fn evaluate(self, sample: ReadingSample) -> Verdict {
        let Some(value) = sample.value_milli() else {
            return Verdict::Unknown;
        };
        let pass = match self {
            Self::Lt(n) => value < n,
            Self::Lte(n) => value <= n,
            Self::Gt(n) => value > n,
            Self::Gte(n) => value >= n,
            Self::Eq(n) => value == n,
            Self::Ne(n) => value != n,
            Self::IsOn | Self::IsOff => match value.get() {
                0 => self == Self::IsOff,
                100_000 => self == Self::IsOn,
                _ => return Verdict::Unknown,
            },
        };
        if pass { Verdict::Pass } else { Verdict::Fail }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "ConditionWire", into = "ConditionWire")]
pub struct Condition {
    pub signal_id: String,
    pub comparison: Comparison,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConditionGroup {
    #[serde(rename = "match")]
    pub mode: MatchMode,
    pub conditions: Vec<Condition>,
}

// A present key must contain a value. Serde's default Option handling
// would also accept explicit null and silently drop it on the next save.
pub(crate) fn present<'de, D, T>(de: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(de).map(Some)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Operator {
    Lt,
    Lte,
    Gt,
    Gte,
    Eq,
    Ne,
    IsOn,
    IsOff,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConditionWire {
    signal_id: String,
    op: Operator,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    value_milli: Option<i64>,
}

impl TryFrom<ConditionWire> for Condition {
    type Error = &'static str;

    fn try_from(row: ConditionWire) -> Result<Self, Self::Error> {
        use Operator::*;
        let comparison = match (row.op, row.value_milli.map(Milli::new).transpose()?) {
            (IsOn, None) => Comparison::IsOn,
            (IsOff, None) => Comparison::IsOff,
            (IsOn | IsOff, Some(_)) => return Err("boolean conditions cannot have value_milli"),
            (_, None) => return Err("numeric conditions require value_milli"),
            (Lt, Some(n)) => Comparison::Lt(n),
            (Lte, Some(n)) => Comparison::Lte(n),
            (Gt, Some(n)) => Comparison::Gt(n),
            (Gte, Some(n)) => Comparison::Gte(n),
            (Eq, Some(n)) => Comparison::Eq(n),
            (Ne, Some(n)) => Comparison::Ne(n),
        };
        Ok(Self {
            signal_id: row.signal_id,
            comparison,
        })
    }
}

impl Comparison {
    /// Use the same operator and numeric bounds as a saved condition.
    pub(crate) fn with_value(self, value: i64) -> Result<Self, &'static str> {
        let n = Milli::new(value)?;
        Ok(match self {
            Self::Lt(_) => Self::Lt(n),
            Self::Lte(_) => Self::Lte(n),
            Self::Gt(_) => Self::Gt(n),
            Self::Gte(_) => Self::Gte(n),
            Self::Eq(_) => Self::Eq(n),
            Self::Ne(_) => Self::Ne(n),
            Self::IsOn | Self::IsOff => return Err("Only numeric comparisons have thresholds."),
        })
    }

    pub fn parts(self) -> (Operator, Option<i64>) {
        use Comparison::*;
        match self {
            Lt(n) => (Operator::Lt, Some(n.get())),
            Lte(n) => (Operator::Lte, Some(n.get())),
            Gt(n) => (Operator::Gt, Some(n.get())),
            Gte(n) => (Operator::Gte, Some(n.get())),
            Eq(n) => (Operator::Eq, Some(n.get())),
            Ne(n) => (Operator::Ne, Some(n.get())),
            IsOn => (Operator::IsOn, None),
            IsOff => (Operator::IsOff, None),
        }
    }
}

impl From<Condition> for ConditionWire {
    fn from(row: Condition) -> Self {
        let (op, value_milli) = row.comparison.parts();
        Self {
            signal_id: row.signal_id,
            op,
            value_milli,
        }
    }
}

impl ConditionGroup {
    pub(crate) fn validate(
        &self,
        doc: &SetupDocument,
        fields: &[FieldSignal],
    ) -> Result<(), String> {
        if !(1..=MAX_CONDITIONS).contains(&self.conditions.len()) {
            return Err(format!("expected 1 to {MAX_CONDITIONS} conditions"));
        }
        for (i, row) in self.conditions.iter().enumerate() {
            let kind = if let Some(s) = doc.signals.iter().find(|s| s.id == row.signal_id) {
                Some(s.metric.kind())
            } else if doc
                .field_signals
                .iter()
                .chain(fields)
                .any(|s| s.id == row.signal_id)
            {
                None
            } else {
                return Err(format!(
                    "condition {i} references unknown signal {:?}",
                    row.signal_id
                ));
            };
            row.comparison
                .validate(kind)
                .map_err(|e| format!("condition {i}: {e}"))?;
        }
        Ok(())
    }

    pub(crate) fn bind(&self, mut bind: impl FnMut(&str) -> SignalSlot) -> CompiledGroup {
        CompiledGroup {
            mode: self.mode,
            rows: self
                .conditions
                .iter()
                .map(|c| (bind(&c.signal_id), c.comparison))
                .collect(),
            evaluation: Evaluation {
                result: Verdict::Unknown,
                rows: [Verdict::Unknown; MAX_CONDITIONS],
                len: self.conditions.len(),
            },
        }
    }
}

/// Row results are in declaration order, including rows after a decisive one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Evaluation {
    pub result: Verdict,
    rows: [Verdict; MAX_CONDITIONS],
    len: usize,
}

impl Evaluation {
    pub fn rows(&self) -> &[Verdict] {
        &self.rows[..self.len]
    }
}

pub(crate) struct CompiledGroup {
    mode: MatchMode,
    rows: Box<[(SignalSlot, Comparison)]>,
    pub evaluation: Evaluation,
}

#[derive(Debug, Serialize)]
pub struct ConditionReport {
    pub result: Verdict,
    pub rows: Vec<RowReport>,
}

#[derive(Debug, Serialize)]
pub struct RowReport {
    pub index: usize,
    pub signal_id: String,
    pub health: crate::meter::Health,
    pub value_milli: Option<i64>,
    pub result: Verdict,
}

impl CompiledGroup {
    /// Report against the same snapshot, without polling or evaluating again.
    pub fn report(&self, readings: &Readings) -> ConditionReport {
        let rows = self
            .rows
            .iter()
            .zip(self.evaluation.rows())
            .enumerate()
            .map(|(index, ((slot, _), result))| {
                let reading = readings.reading(*slot);
                RowReport {
                    index,
                    signal_id: reading.signal_id.into(),
                    health: reading.sample.health(),
                    value_milli: reading.sample.value_milli().map(Milli::get),
                    result: *result,
                }
            })
            .collect();
        ConditionReport {
            result: self.evaluation.result,
            rows,
        }
    }

    pub fn update(&mut self, readings: &Readings) {
        for (out, &(slot, comparison)) in self.evaluation.rows.iter_mut().zip(&self.rows) {
            *out = comparison.evaluate(readings.reading(slot).sample);
        }
        self.evaluation.result = self.mode.reduce(self.evaluation.rows());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meter::{FieldSample, MetricSample};
    use Comparison::*;
    use Verdict::*;

    #[test]
    fn all_and_any_resolve_every_pair_in_both_orders() {
        let all = [
            [Pass, Fail, Unknown],
            [Fail, Fail, Fail],
            [Unknown, Fail, Unknown],
        ];
        let any = [
            [Pass, Pass, Pass],
            [Pass, Fail, Unknown],
            [Pass, Unknown, Unknown],
        ];
        let states = [Pass, Fail, Unknown];
        for (i, a) in states.into_iter().enumerate() {
            for (j, b) in states.into_iter().enumerate() {
                assert_eq!(MatchMode::All.reduce(&[a, b]), all[i][j]);
                assert_eq!(MatchMode::Any.reduce(&[a, b]), any[i][j]);
            }
        }
    }

    #[test]
    fn signed_comparisons_use_exact_raw_thousandths() {
        let n = Milli::new(-1500).unwrap();
        for (op, expected) in [
            (Lt(n), [Pass, Fail, Fail]),
            (Lte(n), [Pass, Pass, Fail]),
            (Gt(n), [Fail, Fail, Pass]),
            (Gte(n), [Fail, Pass, Pass]),
            (Eq(n), [Fail, Pass, Fail]),
            (Ne(n), [Pass, Fail, Pass]),
        ] {
            assert_eq!(
                [-1501, -1500, -1499].map(|v| op.evaluate(ReadingSample::Field(
                    FieldSample::Ready(Milli::new(v).unwrap())
                ))),
                expected
            );
            for sample in [FieldSample::Warming, FieldSample::Stale] {
                assert_eq!(op.evaluate(ReadingSample::Field(sample)), Unknown);
            }
        }
    }

    #[test]
    fn boolean_requires_a_known_binary_value_even_in_preview() {
        for (sample, expected) in [
            (MetricSample::ready(0).unwrap(), [Fail, Pass]),
            (MetricSample::ready(10000).unwrap(), [Pass, Fail]),
            (MetricSample::ready(1).unwrap(), [Unknown, Unknown]),
            (MetricSample::WARMING, [Unknown, Unknown]),
            (MetricSample::UNAVAILABLE, [Unknown, Unknown]),
            (MetricSample::STALE, [Unknown, Unknown]),
        ] {
            assert_eq!(
                [IsOn, IsOff].map(|op| op.evaluate(ReadingSample::System(sample))),
                expected
            );
        }
    }
}
