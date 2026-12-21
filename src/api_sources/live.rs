//! Studio leases only reviewed, approved connections. A batch renews each
//! connection once, regardless of how many meters share its fields.
use super::{
    scheduler::Scheduler,
    store::Store,
    transport::{ApiTransport, Https},
    *,
};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};
use underglow::{
    control::api::{FieldKey, FieldReading},
    meter::{FieldSample, Health, UnavailableReason},
};

struct Example {
    benchmark: Option<String>,
}
impl ApiTransport for Example {
    fn fetch(&self, request: &Request, cancel: &AtomicBool) -> Result<Document> {
        // Only the offline fixture reports timings. Keep the real scheduler,
        // worker permits, cancellation and renderer in the benchmark path.
        if let Some(mode) = &self.benchmark {
            eprintln!("fixture-start");
            if mode == "stalled" {
                let start = Instant::now();
                while start.elapsed() < DEADLINE
                    && !cancel.load(std::sync::atomic::Ordering::Acquire)
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                eprintln!("fixture-timeout");
                return Err(Error::Timeout);
            }
        }
        let started = Instant::now();
        let mut doc = studio::fixture(request)?;
        if self.benchmark.is_some() {
            eprintln!("fixture-parse-ns {}", started.elapsed().as_nanos());
        }
        if request.weather
            && let Document::Object(root) = &mut doc
        {
            // Stamp only this offline copy so the weather TTL checks stay active.
            let t = time::OffsetDateTime::now_utc();
            root.insert("utc_offset_seconds".into(), Document::parse(b"0")?);
            if let Some(Document::Object(current)) = root.get_mut("current") {
                current.insert(
                    "time".into(),
                    Document::Text(format!(
                        "{:04}-{:02}-{:02}T{:02}:{:02}",
                        t.year(),
                        t.month() as u8,
                        t.day(),
                        t.hour(),
                        t.minute()
                    )),
                );
            }
        }
        Ok(doc)
    }
}

pub(crate) struct Live(Arc<std::sync::Mutex<Scheduler>>);
impl Live {
    pub fn new(dir: &Path) -> Self {
        Self(Arc::new(std::sync::Mutex::new(Scheduler::new(
            if simulation() {
                Arc::new(Example {
                    benchmark: std::env::var("UNDERGLOW_FIXTURE_BENCH")
                        .ok()
                        .filter(|mode| {
                            matches!(
                                mode.as_str(),
                                "healthy" | "stalled" | "command" | "command-stalled"
                            )
                        }),
                })
            } else {
                Arc::new(Https {
                    dir: dir.into(),
                    live: None,
                })
            },
            Instant::now(),
        ))))
    }

    // Hardware frames and companion previews only read the latest immutable
    // publication. Demand and access checks happen separately from rendering.
    pub fn attach(&self, sources: &mut crate::ingress::SharedSources) {
        let cache = self.0.clone();
        sources.api_reader = Some(Arc::new(move |id| {
            cache.lock().ok()?.peek(id, Instant::now())
        }));
    }

    fn scheduler(&self) -> std::sync::MutexGuard<'_, Scheduler> {
        self.0.lock().expect("engine owns the API scheduler")
    }

    pub fn refresh(&mut self, dir: &Path) {
        self.scheduler()
            .retain(&Store::load(dir).unwrap_or_default());
    }

    // Engine status must never renew a preview lease or initiate a request.
    pub fn weather_wait(&self, doc: &SetupDocument) -> Option<underglow::control::WeatherWait> {
        let now = Instant::now();
        let scheduler = self.scheduler();
        doc.required_fields(underglow::meter::FieldProvider::Api)
            .filter_map(|field| scheduler.weather_wait(&field.connection_id, now))
            .min_by_key(|wait| wait.next_run_ms)
    }

    pub fn advance(&mut self, now: Instant) {
        self.scheduler().tick(now);
    }

    pub fn read(&mut self, dir: &Path, keys: &[FieldKey]) -> Vec<FieldReading> {
        let loaded = Store::load(dir);
        let failed = loaded.is_err();
        let store = loaded.unwrap_or_default();
        let mut scheduler = self.scheduler();
        scheduler.retain(&store);
        let mut batches = BTreeMap::new();
        let now = Instant::now();
        keys.iter()
            .map(|key| {
                let mut reading = FieldReading {
                    weather: false,
                    provider: None,
                    next_run_ms: None,
                    hardware: false,
                    key: key.clone(),
                    revision: "0".into(),
                    sequence: "0".into(),
                    age_ms: None,
                    max_age_ms: 0,
                    health: Health::Unavailable,
                    value_milli: None,
                    reason: Some(if failed { "store" } else { "missing" }.into()),
                };
                let id = &key.connection_id;
                let Ok(source) = store.get(id) else {
                    return reading;
                };
                reading.revision = source.revision.to_string();
                reading.weather = source.request.weather;
                if !source.fields.iter().any(|f| f.field_id == key.field_id) {
                    return reading;
                }
                if !source.approved() {
                    reading.reason = Some("disabled".into());
                    return reading;
                }
                let batch = batches.entry(id).or_insert_with(|| {
                    scheduler.configure(source, now);
                    scheduler.read(id, now)
                });
                reading.sequence = scheduler.sequence(id).to_string();
                reading.next_run_ms = scheduler.next_run_ms(id, now);
                reading.reason = None;
                if let Some(batch) = batch {
                    reading.age_ms = Some(batch.age.as_millis() as u64);
                    reading.max_age_ms = batch.max_age.as_millis() as u64;
                    match batch.fields.get(&key.field_id) {
                        Some(FieldSample::Ready(value)) => {
                            reading.health = Health::Ready;
                            reading.value_milli = Some(value.get());
                            if scheduler.error(id).is_some() {
                                reading.reason = Some("retrying".into());
                            }
                        }
                        Some(FieldSample::Unavailable(UnavailableReason::IncompatibleUnits)) => {
                            reading.reason = Some("units".into())
                        }
                        _ => reading.reason = Some("field".into()),
                    }
                } else {
                    match scheduler.error(id) {
                        Some(Error::WeatherTime) => reading.health = Health::Stale,
                        Some(Error::Cooldown(_)) => reading.reason = Some("cooldown".into()),
                        Some(Error::Offline | Error::Timeout | Error::Http(429 | 500..=599, _)) => {
                            reading.reason = Some("retrying".into())
                        }
                        Some(_) => reading.reason = Some("failed".into()),
                        None if scheduler.sequence(id) > 0 => reading.health = Health::Stale,
                        None => reading.health = Health::Warming,
                    }
                }
                reading
            })
            .collect()
    }
}

use underglow::setup::SetupDocument;

pub(crate) fn required(doc: &SetupDocument) -> Vec<FieldKey> {
    doc.required_fields(underglow::meter::FieldProvider::Api)
        .map(|s| FieldKey {
            connection_id: s.connection_id.clone(),
            field_id: s.field_id.clone(),
        })
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

// The engine holds the shared source directory lock during review.
pub(crate) fn revision(dir: &Path) -> Option<u64> {
    Some(Store::load(dir).ok()?.revision)
}

pub(crate) fn authorization(dir: &Path, doc: &SetupDocument) -> Option<BTreeMap<String, u64>> {
    let mut approved = BTreeMap::new();
    let keys = required(doc);
    if !keys.is_empty() {
        let store = Store::load(dir).ok()?;
        for key in keys {
            let source = store.get(&key.connection_id).ok()?;
            if !source.approved() || !source.fields.iter().any(|f| f.field_id == key.field_id) {
                return None;
            }
            approved.insert(key.connection_id, source.revision);
        }
    }
    Some(approved)
}
