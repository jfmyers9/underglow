//! One lazy worker per system provider. Subscribers only touch the latest cache.
//! Each worker owns its OS reader and parks when its demand lease expires.
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};
use underglow::meter::{Health, MetricObservation, MetricSample};
use underglow::setup::Metric;

pub(crate) trait Provider<const N: usize = 1>: Default + 'static {
    const METRIC: Metric;
    const THREAD: &'static str;
    fn interval() -> Duration {
        Self::METRIC.provider().poll_interval()
    }
    fn sample(&mut self, since_previous: Option<Duration>) -> [MetricSample; N];
}

const MIN_LEASE: Duration = Duration::from_secs(5);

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
struct Slot<const N: usize> {
    demand: Option<(Stamp, Duration)>,
    latest: Option<(Stamp, [MetricSample; N])>,
    sequence: u64,
    reset: bool,
    stop: bool,
}

impl<const N: usize> Slot<N> {
    fn demanded(&self, now: Stamp) -> bool {
        self.demand
            .is_some_and(|(last, lease)| now.since(last).is_some_and(|age| age < lease))
    }

    fn renew(&mut self, now: Stamp, metric: Metric) -> [MetricObservation; N] {
        if !self.demanded(now) {
            self.reset = true;
            self.latest = None;
            self.sequence += 1;
        }
        let lease = MIN_LEASE.max(metric.provider().poll_interval() * 2);
        self.demand = Some((now, lease));
        let age = self.latest.and_then(|(at, _)| now.since(at));
        let samples = self
            .latest
            .map_or([MetricSample::WARMING; N], |(_, samples)| samples);
        samples.map(|sample| {
            let expired = self.latest.is_some() && age.is_none_or(|age| age >= metric.max_age());
            MetricObservation {
                sample: if expired && sample.health() != Health::Unavailable {
                    MetricSample::STALE
                } else {
                    sample
                },
                sequence: self.sequence,
                age,
            }
        })
    }

    fn publish(&mut self, at: Stamp, sample: [MetricSample; N]) {
        // An in-flight result from before a lease renewal must not become current.
        if !self.reset && self.demanded(at) {
            self.sequence += 1;
            self.latest = Some((at, sample));
        }
    }
}

fn run<const N: usize, P: Provider<N>>(slot: Arc<Mutex<Slot<N>>>) {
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
        let gap = provider.as_ref().and(gap);
        let sample = provider.get_or_insert_with(P::default).sample(gap);
        let mut state = slot.lock().unwrap();
        let done = Stamp::now();
        let slow = done
            .since(now)
            .is_none_or(|elapsed| elapsed >= P::METRIC.max_age());
        let sample = if slow {
            [MetricSample::STALE; N]
        } else {
            sample
        };
        state.publish(done, sample);
        drop(state);
        if sample
            .iter()
            .all(|s| matches!(s.health(), Health::Unavailable | Health::Stale))
        {
            provider = None;
        }
        // A spurious wake or an unconsumed unpark must not cause a tight
        // retry loop on machines without batteries.
        previous = Some(done);
        // Start the next interval after the read. Never catch up missed ticks.
        thread::park_timeout(interval);
    }
}

struct Worker<const N: usize> {
    slot: Arc<Mutex<Slot<N>>>,
    handle: Option<JoinHandle<()>>,
}

impl<const N: usize> Worker<N> {
    fn start<P: Provider<N>>() -> Self {
        let slot = Arc::new(Mutex::new(Slot::default()));
        let state = slot.clone();
        let handle = thread::Builder::new()
            .name(P::THREAD.into())
            .spawn(move || run::<N, P>(state))
            .ok();
        Self { slot, handle }
    }
}

impl<const N: usize> Drop for Worker<N> {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.slot.lock().unwrap_or_else(|e| e.into_inner()).stop = true;
            handle.thread().unpark();
            // OS reads run outside the slot lock and cannot be cancelled.
            // Join healthy workers, but don't hold up shutdown indefinitely
            // if a platform call hangs. A late worker still sees stop.
            let deadline = Instant::now() + Duration::from_millis(250);
            while !handle.is_finished() {
                if Instant::now() >= deadline {
                    return;
                }
                thread::sleep(Duration::from_millis(1));
            }
            let _ = handle.join();
        }
    }
}

#[derive(Clone)]
pub(crate) struct Monitor<const N: usize = 1> {
    worker: Arc<OnceLock<Worker<N>>>,
    start: fn() -> Worker<N>,
    metric: Metric,
}

impl Monitor<1> {
    pub fn read(&self) -> MetricObservation {
        self.read_all()[0]
    }
}

impl<const N: usize> Monitor<N> {
    pub fn new<P: Provider<N>>() -> Self {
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

    pub fn read_all(&self) -> [MetricObservation; N] {
        let worker = self.worker.get_or_init(self.start);
        let Some(handle) = worker.handle.as_ref().filter(|h| !h.is_finished()) else {
            return [MetricObservation::default(); N];
        };
        let Ok(mut slot) = worker.slot.lock() else {
            return [MetricObservation::default(); N];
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
        let mut slot = Slot::<1>::default();
        let start = Stamp::now();
        assert!(!slot.demanded(start));
        assert_eq!(
            slot.renew(start, Metric::CpuUsage)[0].sample.health(),
            Health::Warming
        );
        slot.reset = false;
        slot.publish(start, [MetricSample::ready(0).unwrap()]);
        let first = slot.renew(later(start, 1), Metric::CpuUsage)[0];
        let second = slot.renew(later(start, 2), Metric::CpuUsage)[0];
        assert_eq!(first.sequence, second.sequence);
        assert_eq!(second.age, Some(Duration::from_secs(2)));
        assert_eq!(second.sample.value_bp(), Some(0));
        let stale = slot.renew(later(start, 3), Metric::CpuUsage)[0];
        assert_eq!(stale.sample.health(), Health::Stale);
        assert!(stale.sample.value_bp().is_none());
        slot.publish(later(start, 4), [MetricSample::UNAVAILABLE]);
        assert_eq!(
            slot.renew(later(start, 4), Metric::CpuUsage)[0]
                .sample
                .health(),
            Health::Unavailable
        );
        assert!(slot.demanded(later(start, 8)));
        assert!(!slot.demanded(later(start, 9)));
        let renewed = slot.renew(later(start, 9), Metric::CpuUsage)[0];
        assert!(renewed.sequence > first.sequence);
        assert_eq!(renewed.sample.health(), Health::Warming);
        slot.publish(later(start, 9), [MetricSample::ready(8000).unwrap()]);
        assert!(slot.latest.is_none());
        slot.reset = false;
        slot.publish(later(start, 10), [MetricSample::ready(6000).unwrap()]);
        assert_eq!(
            slot.renew(later(start, 10), Metric::CpuUsage)[0]
                .sample
                .value_bp(),
            Some(6000)
        );
        let mut wake = later(start, 11);
        wake.wall += Duration::from_secs(3600);
        assert_eq!(
            slot.renew(wake, Metric::CpuUsage)[0].sample.health(),
            Health::Warming
        );
    }

    #[test]
    fn ram_stales_after_six_seconds_and_reset_discards_inflight_results() {
        let mut slot = Slot::<1>::default();
        let start = Stamp::now();
        let ram = Metric::MemoryUsage;
        slot.renew(start, ram);
        slot.reset = false;
        slot.publish(start, [MetricSample::ready(4200).unwrap()]);
        let first = slot.renew(later(start, 3), ram)[0];
        let second = slot.renew(later(start, 5), ram)[0];
        assert_eq!(first.sequence, second.sequence);
        assert_eq!(second.sample.value_bp(), Some(4200));
        assert_eq!(
            slot.renew(later(start, 6), ram)[0].sample.health(),
            Health::Stale
        );
        let mut wake = later(start, 7);
        wake.wall += Duration::from_secs(120);
        assert_eq!(slot.renew(wake, ram)[0].sample.health(), Health::Warming);
        slot.publish(wake, [MetricSample::ready(7777).unwrap()]);
        assert!(slot.latest.is_none());
    }

    #[test]
    fn battery_fields_share_a_lease_epoch_and_expire_together() {
        let mut slot = Slot::<2>::default();
        let start = Stamp::now();
        let metric = Metric::BatteryLevel;
        slot.renew(start, metric);
        slot.reset = false;
        let pair = [
            MetricSample::ready(7500).unwrap(),
            MetricSample::ready(0).unwrap(),
        ];
        slot.publish(start, pair);
        assert!(slot.demanded(later(start, 6)));
        let [level, charging] = slot.renew(later(start, 8), metric);
        assert_eq!(level.sequence, charging.sequence);
        assert_eq!(level.age, charging.age);
        assert_eq!(charging.sample.value_bp(), Some(0));
        assert_eq!(level.sample.value_bp(), Some(7500));
        let stale = slot.renew(later(start, 15), metric);
        assert!(stale.iter().all(|s| s.sample.health() == Health::Stale));
        assert!(!slot.demanded(later(start, 25)));
        let mut wake = later(start, 16);
        wake.wall += Duration::from_secs(60);
        assert!(
            slot.renew(wake, metric)
                .iter()
                .all(|s| s.sample.health() == Health::Warming)
        );
        slot.publish(wake, pair);
        assert!(slot.latest.is_none());
    }

    #[test]
    fn a_stalled_provider_cannot_block_engine_shutdown() {
        use std::sync::mpsc;
        let (release, blocked) = mpsc::channel();
        let (finished, done) = mpsc::channel();
        let slot = Arc::new(Mutex::new(Slot::<1>::default()));
        let state = slot.clone();
        let handle = thread::spawn(move || {
            let _ = blocked.recv_timeout(Duration::from_secs(5));
            finished.send(state.lock().unwrap().stop).unwrap();
        });
        let worker = Worker {
            slot,
            handle: Some(handle),
        };
        let start = Instant::now();
        drop(worker);
        assert!(start.elapsed() < Duration::from_secs(2));
        release.send(()).unwrap();
        assert!(done.recv_timeout(Duration::from_secs(2)).unwrap());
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
