//! One system battery snapshot supplies two independently usable readings.
use crate::monitor::Provider;
use std::time::Duration;
use underglow::meter::{MetricSample, UnavailableReason as Reason};
use underglow::setup::Metric;

#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

const MAX_SOURCES: usize = 64;

struct Pack {
    capacity: Result<(u64, u64), Reason>,
    // Only energy counters in the same units can be summed across packs.
    energy: bool,
    charging: Result<bool, Reason>,
}

fn level(packs: &[Pack]) -> Result<u16, Reason> {
    let (mut remaining, mut full) = (0u128, 0u128);
    for pack in packs {
        let (now, max) = pack.capacity?;
        if max == 0 || now > max {
            return Err(Reason::MissingField);
        }
        if packs.len() > 1 && !pack.energy {
            return Err(Reason::IncompatibleUnits);
        }
        remaining += u128::from(now);
        full += u128::from(max);
    }
    Ok(((remaining * 10000 + full / 2) / full) as u16)
}

fn readings(result: Result<Vec<Pack>, Reason>) -> [MetricSample; 2] {
    let packs = match result {
        Err(reason) => return [MetricSample::unavailable(reason); 2],
        Ok(packs) if packs.is_empty() => return [MetricSample::unavailable(Reason::NoBattery); 2],
        Ok(packs) => packs,
    };
    let charging = if packs.iter().any(|p| p.charging == Ok(true)) {
        Ok(10000)
    } else if let Some(reason) = packs.iter().find_map(|p| p.charging.err()) {
        Err(reason)
    } else {
        Ok(0)
    };
    [level(&packs), charging].map(|value| match value {
        Ok(bp) => MetricSample::ready(bp).expect("validated battery value"),
        Err(reason) => MetricSample::unavailable(reason),
    })
}

#[derive(Default)]
pub(crate) struct Battery;

impl Provider<2> for Battery {
    const METRIC: Metric = Metric::BatteryLevel;
    const THREAD: &'static str = "underglow-battery";

    fn sample(&mut self, _: Option<Duration>) -> [MetricSample; 2] {
        #[cfg(target_os = "macos")]
        let result = macos::snapshot();
        #[cfg(target_os = "linux")]
        let result = linux::snapshot(std::path::Path::new("/sys/class/power_supply"));
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        let result = Err(Reason::ReadFailed);
        readings(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingress::SharedSources;
    use underglow::meter::MetricSet;

    #[test]
    fn invalid_capacity_does_not_mask_charging_or_turn_into_zero() {
        for (now, max, expected) in [
            (0, 0, None),
            (2, 1, None),
            (0, 1, Some(0)),
            (1, 32, Some(313)),
            (u64::MAX, u64::MAX, Some(10000)),
        ] {
            let pack = Pack {
                capacity: Ok((now, max)),
                energy: false,
                charging: Ok(true),
            };
            let pair = readings(Ok(vec![pack]));
            assert_eq!(pair.map(|s| s.value_bp()), [expected, Some(10000)]);
        }
        assert!(
            readings(Err(Reason::ReadFailed))
                .iter()
                .all(|s| s.reason() == Some(Reason::ReadFailed))
        );
    }

    #[test]
    fn charging_alone_renews_the_same_worker_as_level() {
        let sources = SharedSources::default();
        let mut required = MetricSet::default();
        sources.metrics(required);
        assert!(!sources.battery.started());
        required.insert(Metric::BatteryCharging);
        sources.metrics(required);
        assert!(sources.battery.started());
        assert!(!sources.cpu.started() && !sources.memory.started());
        required.insert(Metric::BatteryLevel);
        let snapshot = sources.clone().metrics(required);
        let level = snapshot.get(Metric::BatteryLevel);
        let charging = snapshot.get(Metric::BatteryCharging);
        assert_eq!(
            (level.sequence, level.age),
            (charging.sequence, charging.age)
        );
    }
}
