//! One lazy worker per system provider. Subscribers only touch the latest cache.
//! Each worker owns its OS reader and parks when its demand lease expires.
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};
use underglow::meter::{Health, MetricObservation, MetricSample};
use underglow::setup::Metric;

pub(crate) trait Provider: Default + 'static {
    const METRIC: Metric;
    const THREAD: &'static str;
    fn interval() -> Duration {
        Self::METRIC.provider().poll_interval()
    }
    fn sample(&mut self, since_previous: Option<Duration>) -> MetricSample;
}

const LEASE: Duration = Duration::from_secs(5);

#[derive(Clone, Copy)]
struct Stamp {
    monotonic: Instant,
    wall: SystemTime,
}

impl Stamp {
    fn now() -> Self {
        Self {
            monotonic: Instant::now(),
            wall: SystemTime::now(),
        }
    }

    // Instant can pause during suspend. Discard the interval if the clocks
    // diverge instead of publishing a misleading average across sleep.
    fn since(self, previous: Self) -> Option<Duration> {
        let elapsed = self.monotonic.checked_duration_since(previous.monotonic)?;
        let wall = self.wall.duration_since(previous.wall).ok()?;
        (wall.abs_diff(elapsed) < Duration::from_secs(1)).then_some(elapsed)
    }
}

#[derive(Default)]
struct Slot {
    demand: Option<Stamp>,
    latest: Option<(Stamp, MetricSample)>,
    sequence: u64,
    reset: bool,
    stop: bool,
}

impl Slot {
    fn demanded(&self, now: Stamp) -> bool {
        self.demand
            .and_then(|last| now.since(last))
            .is_some_and(|age| age < LEASE)
    }

    fn renew(&mut self, now: Stamp, metric: Metric) -> MetricObservation {
        if !self.demanded(now) {
            self.reset = true;
            self.latest = None;
            self.sequence += 1;
        }
        self.demand = Some(now);
        let age = self.latest.and_then(|(at, _)| now.since(at));
        let sample = match self.latest {
            None => MetricSample::WARMING,
            Some((_, sample)) if sample.health() == Health::Unavailable => sample,
            Some((_, sample)) if age.is_some_and(|age| age < metric.max_age()) => sample,
            _ => MetricSample::STALE,
        };
        MetricObservation {
            sample,
            sequence: self.sequence,
            age,
        }
    }

    fn publish(&mut self, at: Stamp, sample: MetricSample) {
        // An in-flight result from before a lease renewal must not become current.
        if !self.reset && self.demanded(at) {
            self.sequence += 1;
            self.latest = Some((at, sample));
        }
    }
}

fn run<P: Provider>(slot: Arc<Mutex<Slot>>) {
    let interval = P::interval();
    let mut provider = None;
    let mut previous = None;
    loop {
        let mut state = slot.lock().unwrap();
        if state.stop {
            return;
        }
        let now = Stamp::now();
        if !state.demanded(now) {
            drop(state);
            provider = None;
            previous = None;
            thread::park();
            continue;
        }
        if std::mem::take(&mut state.reset) {
            previous = None;
        }
        drop(state);
        let gap = previous.and_then(|at| now.since(at));
        if let Some(age) = gap
            && age < interval
        {
            thread::park_timeout(interval - age);
            continue;
        }
        let sample = provider.get_or_insert_with(P::default).sample(gap);
        let mut state = slot.lock().unwrap();
        let done = Stamp::now();
        let slow = done
            .since(now)
            .is_none_or(|elapsed| elapsed >= P::METRIC.max_age());
        let sample = if slow { MetricSample::STALE } else { sample };
        state.publish(done, sample);
        drop(state);
        if matches!(sample.health(), Health::Unavailable | Health::Stale) {
            provider = None;
            previous = None;
        } else {
            previous = Some(done);
        }
        // Start the next interval after the read. Never catch up missed ticks.
        thread::park_timeout(interval);
    }
}

struct Worker {
    slot: Arc<Mutex<Slot>>,
    handle: Option<JoinHandle<()>>,
}

impl Worker {
    fn start<P: Provider>() -> Self {
        let slot = Arc::new(Mutex::new(Slot::default()));
        let state = slot.clone();
        let handle = thread::Builder::new()
            .name(P::THREAD.into())
            .spawn(move || run::<P>(state))
            .ok();
        Self { slot, handle }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.slot.lock().unwrap_or_else(|e| e.into_inner()).stop = true;
            handle.thread().unpark();
            let _ = handle.join();
        }
    }
}

#[derive(Clone)]
pub(crate) struct Monitor {
    worker: Arc<OnceLock<Worker>>,
    start: fn() -> Worker,
    metric: Metric,
}

impl Monitor {
    pub fn new<P: Provider>() -> Self {
        Self {
            worker: Arc::default(),
            start: Worker::start::<P>,
            metric: P::METRIC,
        }
    }

    #[cfg(test)]
    pub fn started(&self) -> bool {
        self.worker.get().is_some()
    }

    pub fn read(&self) -> MetricObservation {
        let worker = self.worker.get_or_init(self.start);
        let Some(handle) = worker.handle.as_ref().filter(|h| !h.is_finished()) else {
            return MetricObservation::default();
        };
        let Ok(mut slot) = worker.slot.lock() else {
            return MetricObservation::default();
        };
        let reading = slot.renew(Stamp::now(), self.metric);
        if slot.reset {
            handle.thread().unpark();
        }
        reading
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn later(base: Stamp, seconds: u64) -> Stamp {
        let delta = Duration::from_secs(seconds);
        Stamp {
            monotonic: base.monotonic + delta,
            wall: base.wall + delta,
        }
    }

    #[test]
    fn clients_share_latest_until_expiry_and_late_publications_are_discarded() {
        let mut slot = Slot::default();
        let start = Stamp::now();
        assert!(!slot.demanded(start));
        assert_eq!(
            slot.renew(start, Metric::CpuUsage).sample.health(),
            Health::Warming
        );
        slot.reset = false;
        slot.publish(start, MetricSample::ready(0).unwrap());
        let first = slot.renew(later(start, 1), Metric::CpuUsage);
        let second = slot.renew(later(start, 2), Metric::CpuUsage);
        assert_eq!(first.sequence, second.sequence);
        assert_eq!(second.age, Some(Duration::from_secs(2)));
        assert_eq!(second.sample.value_bp(), Some(0));
        let stale = slot.renew(later(start, 3), Metric::CpuUsage);
        assert_eq!(stale.sample.health(), Health::Stale);
        assert!(stale.sample.value_bp().is_none());
        slot.publish(later(start, 4), MetricSample::UNAVAILABLE);
        assert_eq!(
            slot.renew(later(start, 4), Metric::CpuUsage)
                .sample
                .health(),
            Health::Unavailable
        );
        assert!(slot.demanded(later(start, 8)));
        assert!(!slot.demanded(later(start, 9)));
        let renewed = slot.renew(later(start, 9), Metric::CpuUsage);
        assert!(renewed.sequence > first.sequence);
        assert_eq!(renewed.sample.health(), Health::Warming);
        slot.publish(later(start, 9), MetricSample::ready(8000).unwrap());
        assert!(slot.latest.is_none());
        slot.reset = false;
        slot.publish(later(start, 10), MetricSample::ready(6000).unwrap());
        assert_eq!(
            slot.renew(later(start, 10), Metric::CpuUsage)
                .sample
                .value_bp(),
            Some(6000)
        );
        let mut wake = later(start, 11);
        wake.wall += Duration::from_secs(3600);
        assert_eq!(
            slot.renew(wake, Metric::CpuUsage).sample.health(),
            Health::Warming
        );
    }

    #[test]
    fn ram_stales_after_six_seconds_and_reset_discards_inflight_results() {
        let mut slot = Slot::default();
        let start = Stamp::now();
        let ram = Metric::MemoryUsage;
        slot.renew(start, ram);
        slot.reset = false;
        slot.publish(start, MetricSample::ready(4200).unwrap());
        let first = slot.renew(later(start, 3), ram);
        let second = slot.renew(later(start, 5), ram);
        assert_eq!(first.sequence, second.sequence);
        assert_eq!(second.sample.value_bp(), Some(4200));
        assert_eq!(
            slot.renew(later(start, 6), ram).sample.health(),
            Health::Stale
        );
        let mut wake = later(start, 7);
        wake.wall += Duration::from_secs(120);
        assert_eq!(slot.renew(wake, ram).sample.health(), Health::Warming);
        slot.publish(wake, MetricSample::ready(7777).unwrap());
        assert!(slot.latest.is_none());
    }

    #[test]
    fn cloned_monitors_only_start_one_worker_on_demand() {
        let monitor = Monitor::new::<crate::cpu::Cpu>();
        let other = monitor.clone();
        assert!(monitor.worker.get().is_none());
        assert_eq!(monitor.read().sample.health(), Health::Warming);
        other.read();
        assert!(std::ptr::eq(
            monitor.worker.get().unwrap(),
            other.worker.get().unwrap()
        ));
    }
}
