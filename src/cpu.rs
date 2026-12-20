//! One lazy, process-local CPU sampler per shared source set. No external
//! publisher can write this slot. Only the worker touches the OS provider.
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};
use underglow::meter::{CpuSample, Health, MAX_SAMPLE_AGE};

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

#[derive(Clone, Copy)]
pub(crate) struct Reading {
    pub sample: CpuSample,
    pub sequence: u64,
    pub age: Option<Duration>,
}

#[derive(Default)]
struct Slot {
    demand: Option<Stamp>,
    latest: Option<(Stamp, CpuSample)>,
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

    fn renew(&mut self, now: Stamp) -> Reading {
        if !self.demanded(now) {
            self.reset = true;
            self.latest = None;
            self.sequence += 1;
        }
        self.demand = Some(now);
        let age = self.latest.and_then(|(at, _)| now.since(at));
        let sample = match self.latest {
            None => CpuSample::WARMING,
            Some((_, sample)) if sample.health() == Health::Unavailable => sample,
            Some((_, sample)) if age.is_some_and(|age| age < MAX_SAMPLE_AGE) => sample,
            _ => CpuSample::STALE,
        };
        Reading {
            sample,
            sequence: self.sequence,
            age,
        }
    }

    fn publish(&mut self, at: Stamp, sample: CpuSample) {
        // An in-flight result from before a lease renewal must not become current.
        if !self.reset && self.demanded(at) {
            self.sequence += 1;
            self.latest = Some((at, sample));
        }
    }
}

fn system_provider() -> impl FnMut() -> Option<f32> {
    let mut system = sysinfo::System::new();
    move || {
        if !sysinfo::IS_SUPPORTED_SYSTEM {
            return None;
        }
        system.refresh_cpu_usage();
        (!system.cpus().is_empty()).then(|| system.global_cpu_usage())
    }
}

fn measure(
    previous: Option<Stamp>,
    now: Stamp,
    provider: &mut impl FnMut() -> Option<f32>,
) -> CpuSample {
    let Some(percent) = provider().filter(|value| (0.0..=100.0).contains(value)) else {
        return CpuSample::UNAVAILABLE;
    };
    if previous
        .and_then(|at| now.since(at))
        .is_none_or(|gap| gap >= MAX_SAMPLE_AGE)
    {
        return CpuSample::WARMING;
    }
    CpuSample::ready((percent * 100.0).round() as u16).unwrap_or(CpuSample::UNAVAILABLE)
}

fn run(slot: Arc<Mutex<Slot>>) {
    let interval = Duration::from_secs(1).max(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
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
        if let Some(age) = previous.and_then(|at| now.since(at))
            && age < interval
        {
            thread::park_timeout(interval - age);
            continue;
        }
        let sample = measure(previous, now, provider.get_or_insert_with(system_provider));
        let mut state = slot.lock().unwrap();
        let done = Stamp::now();
        let slow = done
            .since(now)
            .is_none_or(|elapsed| elapsed >= MAX_SAMPLE_AGE);
        let sample = if slow { CpuSample::STALE } else { sample };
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
    fn start() -> Self {
        let slot = Arc::new(Mutex::new(Slot::default()));
        let state = slot.clone();
        let handle = thread::Builder::new()
            .name("underglow-cpu".into())
            .spawn(move || run(state))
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

#[derive(Clone, Default)]
pub(crate) struct Monitor(Arc<OnceLock<Worker>>);

impl Monitor {
    pub fn read(&self) -> Reading {
        let worker = self.0.get_or_init(Worker::start);
        let unavailable = Reading {
            sample: CpuSample::UNAVAILABLE,
            sequence: 0,
            age: None,
        };
        let Some(handle) = worker.handle.as_ref().filter(|h| !h.is_finished()) else {
            return unavailable;
        };
        let Ok(mut slot) = worker.slot.lock() else {
            return unavailable;
        };
        let reading = slot.renew(Stamp::now());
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
    fn provider_needs_a_valid_interval_and_rejects_invalid_observations() {
        let start = Stamp::now();
        let next = later(start, 1);
        let read = |value| measure(Some(start), next, &mut || value);
        assert_eq!(
            measure(None, start, &mut || Some(99.0)).health(),
            Health::Warming
        );
        assert_eq!(read(Some(0.0)).value_bp(), Some(0));
        assert_eq!(read(Some(50.006)).value_bp(), Some(5001));
        assert_eq!(read(Some(100.0)).value_bp(), Some(10000));
        for value in [
            None,
            Some(-1.0),
            Some(100.1),
            Some(f32::NAN),
            Some(f32::INFINITY),
        ] {
            let sample = read(value);
            assert_eq!(sample.health(), Health::Unavailable);
            assert_eq!(sample.value_bp(), None);
        }
        let mut suspended = next;
        suspended.wall += Duration::from_secs(60);
        for now in [suspended, later(start, 3)] {
            assert_eq!(
                measure(Some(start), now, &mut || Some(75.0)).health(),
                Health::Warming
            );
            assert_eq!(
                measure(Some(now), later(now, 1), &mut || Some(75.0)).value_bp(),
                Some(7500)
            );
        }
    }

    #[test]
    fn clients_share_latest_until_expiry_and_late_publications_are_discarded() {
        let mut slot = Slot::default();
        let start = Stamp::now();
        assert!(!slot.demanded(start));
        assert_eq!(slot.renew(start).sample.health(), Health::Warming);
        slot.reset = false;
        slot.publish(start, CpuSample::ready(0).unwrap());
        let first = slot.renew(later(start, 1));
        let second = slot.renew(later(start, 2));
        assert_eq!(first.sequence, second.sequence);
        assert_eq!(second.age, Some(Duration::from_secs(2)));
        assert_eq!(second.sample.value_bp(), Some(0));
        let stale = slot.renew(later(start, 3));
        assert_eq!(stale.sample.health(), Health::Stale);
        assert!(stale.sample.value_bp().is_none());
        slot.publish(later(start, 4), CpuSample::UNAVAILABLE);
        assert_eq!(
            slot.renew(later(start, 4)).sample.health(),
            Health::Unavailable
        );
        assert!(slot.demanded(later(start, 8)));
        assert!(!slot.demanded(later(start, 9)));
        let renewed = slot.renew(later(start, 9));
        assert!(renewed.sequence > first.sequence);
        assert_eq!(renewed.sample.health(), Health::Warming);
        slot.publish(later(start, 9), CpuSample::ready(8000).unwrap());
        assert!(slot.latest.is_none());
        slot.reset = false;
        slot.publish(later(start, 10), CpuSample::ready(6000).unwrap());
        assert_eq!(slot.renew(later(start, 10)).sample.value_bp(), Some(6000));
        let mut wake = later(start, 11);
        wake.wall += Duration::from_secs(3600);
        assert_eq!(slot.renew(wake).sample.health(), Health::Warming);
    }

    #[test]
    fn cloned_monitors_only_start_one_worker_on_demand() {
        let monitor = Monitor::default();
        let other = monitor.clone();
        assert!(monitor.0.get().is_none());
        assert_eq!(monitor.read().sample.health(), Health::Warming);
        other.read();
        assert!(std::ptr::eq(
            monitor.0.get().unwrap(),
            other.0.get().unwrap()
        ));
    }

    #[test]
    fn only_an_enabled_live_meter_requests_the_shared_signal() {
        use crate::ingress::SharedSources;
        use crate::signals::{SignalProgram, setup::SetupProgram};
        use std::sync::atomic::AtomicBool;
        use underglow::setup::SetupDocument;

        let mut doc: SetupDocument =
            serde_json::from_str(include_str!("../examples/cpu-meter.json")).unwrap();
        let sources = SharedSources::default();
        let interrupted = AtomicBool::new(false);
        doc.layers[0].enabled = false;
        let mut disabled = SetupProgram::new(&doc, Some(sources.clone()), 30).unwrap();
        disabled.initialize().unwrap();
        disabled.tick(&interrupted).unwrap();
        disabled.shutdown(false).unwrap();
        doc.layers[0].enabled = true;
        let mut program = SetupProgram::new(&doc, Some(sources.clone()), 30).unwrap();
        program.preview_tick(0);
        assert!(sources.cpu.0.get().is_none());
        program.initialize().unwrap();
        program.tick(&interrupted).unwrap();
        let health = |program: &mut SetupProgram| {
            program
                .setup_runtime()
                .unwrap()
                .meter_reading("meter")
                .unwrap()
                .health
        };
        assert_eq!(health(&mut program), Health::Warming);
        assert!(sources.cpu.0.get().is_some());
        let deadline = Instant::now() + Duration::from_secs(8);
        while health(&mut program) != Health::Ready {
            assert!(Instant::now() < deadline, "no live CPU reading");
            thread::sleep(Duration::from_millis(100));
            program.tick(&interrupted).unwrap();
        }
        program.shutdown(false).unwrap();
        assert_eq!(health(&mut program), Health::Unavailable);
    }
}
