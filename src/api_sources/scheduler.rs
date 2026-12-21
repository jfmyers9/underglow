//! Only the worker resolves, connects, parses or extracts. Clients share one
//! lease and immutable publication per approved connection.
use super::{fields::Publication, store::Source, transport::ApiTransport, *};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Instant,
};
use underglow::meter::FieldBatch;

const LEASE: Duration = Duration::from_secs(5);

pub(super) struct Job<T> {
    rx: mpsc::Receiver<Result<T>>,
    cancelled: Arc<AtomicBool>,
    started: Instant,
}
impl<T: Send + 'static> Job<T> {
    pub(super) fn start(
        now: Instant,
        task: impl FnOnce(&AtomicBool) -> Result<T> + Send + 'static,
    ) -> Result<Self> {
        let permit = crate::http_workers::shared().reserve().ok_or(Error::Busy)?;
        let (tx, rx) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        std::thread::Builder::new()
            .name("api-source".into())
            .spawn(move || {
                let _permit = permit;
                if !stop.load(Ordering::Acquire) {
                    let result = task(&stop);
                    let _ = tx.send(result);
                }
            })
            .map_err(|_| Error::Busy)?;
        Ok(Self {
            rx,
            cancelled,
            started: now,
        })
    }
    pub(super) fn result(&self, now: Instant) -> Option<Result<T>> {
        if now.saturating_duration_since(self.started) >= DEADLINE {
            return Some(Err(Error::Timeout));
        }
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(Error::Offline)),
        }
    }
}
impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

// A test never acquires a lease, populates the cache or retries. A single
// development session runs at most one test at a time.
pub fn once(
    transport: Arc<dyn ApiTransport>,
    request: Request,
    stop: &AtomicBool,
) -> Result<Document> {
    request.url()?;
    if stop.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    let job = Job::start(Instant::now(), move |cancel| {
        transport.fetch(&request, cancel)
    })?;
    loop {
        if stop.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        if let Some(result) = job.result(Instant::now()) {
            return result;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Entry {
    source: Source,
    demand: Option<Instant>,
    due: Instant,
    job: Option<Job<Publication>>,
    cache: Option<(Instant, FieldBatch)>,
    sequence: u64,
    failures: u32,
    blocked: bool,
    error: Option<Error>,
}
impl Entry {
    fn lapse(&mut self, now: Instant) {
        if self
            .demand
            .is_some_and(|last| now.saturating_duration_since(last) >= LEASE)
        {
            self.demand = None;
            self.job = None; // orphaned sender cannot publish to a new lease
        }
        if self
            .cache
            .as_ref()
            .is_some_and(|(at, batch)| now.saturating_duration_since(*at) >= batch.max_age)
        {
            self.cache = None;
        }
    }

    fn complete(&mut self, result: Result<Publication>, now: Instant) {
        let base = Duration::from_secs(self.source.request.interval_seconds);
        match result {
            Ok(p) => {
                self.failures = 0;
                self.error = None;
                self.sequence += 1;
                self.cache = Some((
                    now,
                    FieldBatch {
                        sequence: self.sequence,
                        age: Duration::ZERO,
                        max_age: p.ttl,
                        fields: Arc::new(p.values),
                    },
                ));
            }
            Err(e) => {
                self.error = Some(e);
                match e {
                    Error::Timeout | Error::Offline | Error::Http(429 | 500..=599, _) => {
                        self.failures = self.failures.saturating_add(1);
                        let jitter = u64::from(getrandom::u32().unwrap_or_default())
                            % (base.as_secs() / 4 + 1);
                        let mut delay = (base * self.failures.min(4) + Duration::from_secs(jitter))
                            .min(base * 4);
                        if let Error::Http(429, Some(retry)) = e {
                            delay = delay.max(retry)
                        }
                        match now.checked_add(delay) {
                            Some(due) => self.due = due,
                            None => self.blocked = true,
                        }
                    }
                    Error::Cooldown(seconds) => {
                        if let Some(due) = now.checked_add(Duration::from_secs(seconds)) {
                            self.due = due;
                        } else {
                            self.blocked = true;
                        }
                    }
                    Error::WeatherTime => self.cache = None,
                    _ => {
                        self.cache = None;
                        self.blocked = true;
                    }
                }
            }
        }
    }
}

pub struct Scheduler {
    entries: BTreeMap<String, Entry>,
    transport: Arc<dyn ApiTransport>,
    last_tick: Instant,
    cursor: usize,
}
impl Scheduler {
    pub fn new(transport: Arc<dyn ApiTransport>, now: Instant) -> Self {
        Self {
            entries: BTreeMap::new(),
            transport,
            last_tick: now,
            cursor: 0,
        }
    }
    // Replacing an entry drops its receiver, including on disable or revision
    // changes. Workers never write to shared state themselves.
    pub fn configure(&mut self, source: &Source, now: Instant) {
        let id = &source.connection_id;
        if !source.approved() {
            self.entries.remove(id);
            return;
        }
        if self.entries.get(id).is_some_and(|e| e.source == *source) {
            return;
        }
        let due = self.entries.get(id).map_or(now, |e| e.due);
        self.entries.insert(
            id.clone(),
            Entry {
                source: source.clone(),
                demand: None,
                due,
                job: None,
                cache: None,
                sequence: 0,
                failures: 0,
                blocked: false,
                error: None,
            },
        );
    }
    pub(super) fn retain(&mut self, store: &store::Store) {
        self.entries
            .retain(|id, e| store.get(id).is_ok_and(|s| s.approved() && s == &e.source));
    }

    pub fn read(&mut self, id: &str, now: Instant) -> Option<FieldBatch> {
        let entry = self.entries.get_mut(id)?;
        if now.saturating_duration_since(self.last_tick) > Duration::from_secs(30) {
            entry.cache = None;
            entry.job = None;
        }
        entry.lapse(now);
        entry.demand = Some(now);
        self.peek(id, now)
    }
    pub(super) fn peek(&self, id: &str, now: Instant) -> Option<FieldBatch> {
        let entry = self.entries.get(id)?;
        let (at, batch) = entry.cache.as_ref()?;
        if now.saturating_duration_since(*at) >= batch.max_age {
            return None;
        }
        let mut batch = batch.clone();
        batch.age = now.saturating_duration_since(*at);
        Some(batch)
    }
    pub(super) fn sequence(&self, id: &str) -> u64 {
        self.entries.get(id).map_or(0, |entry| entry.sequence)
    }

    #[cfg(test)]
    pub(super) fn in_flight(&self, id: &str) -> bool {
        self.entries
            .get(id)
            .is_some_and(|entry| entry.job.is_some())
    }

    /// Remaining delay on the existing schedule. This never renews a lease.
    pub(super) fn next_run_ms(&self, id: &str, now: Instant) -> Option<u64> {
        let entry = self.entries.get(id)?;
        if entry.demand.is_none() || entry.blocked || entry.job.is_some() {
            return None;
        }
        entry
            .due
            .saturating_duration_since(now)
            .as_millis()
            .try_into()
            .ok()
    }

    pub(super) fn weather_wait(
        &self,
        id: &str,
        now: Instant,
    ) -> Option<underglow::control::WeatherWait> {
        let entry = self.entries.get(id)?;
        if !entry.source.request.weather
            || entry.blocked
            || entry.demand.is_none()
            || self.peek(id, now).is_some()
        {
            return None;
        }
        Some(underglow::control::WeatherWait {
            next_run_ms: self.next_run_ms(id, now),
        })
    }

    pub fn error(&self, id: &str) -> Option<Error> {
        self.entries.get(id)?.error
    }
    pub fn tick(&mut self, now: Instant) {
        let wake = now.saturating_duration_since(self.last_tick) > Duration::from_secs(30);
        self.last_tick = now;
        let count = self.entries.len();
        if count == 0 {
            return;
        }
        self.cursor = (self.cursor + 1) % count;
        let mut entries: Vec<_> = self.entries.values_mut().collect();
        entries.rotate_left(self.cursor);
        for e in entries {
            e.lapse(now);
            if wake {
                e.job = None;
                e.cache = None;
                if e.failures == 0 {
                    e.due = now
                }
            }
            if e.demand.is_none() || e.blocked {
                continue;
            }
            if let Some(job) = &e.job {
                if let Some(result) = job.result(now) {
                    e.job = None;
                    e.complete(result, now);
                }
                continue;
            }
            if now < e.due {
                continue;
            }
            let source = e.source.clone();
            let transport = self.transport.clone();
            if let Ok(job) = Job::start(now, move |cancel| transport.publication(&source, cancel)) {
                e.job = Some(job);
                e.due = now + Duration::from_secs(e.source.request.interval_seconds);
            }
        }
    }
}
