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

struct Example;
impl ApiTransport for Example {
    fn fetch(&self, request: &Request, _: &AtomicBool) -> Result<Document> {
        let mut doc = studio::fixture(request)?;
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

pub(crate) struct Live(Scheduler);
impl Live {
    pub fn new(dir: &Path) -> Self {
        Self(Scheduler::new(
            if simulation() {
                Arc::new(Example)
            } else {
                Arc::new(Https {
                    dir: dir.into(),
                    live: None,
                })
            },
            Instant::now(),
        ))
    }

    pub fn refresh(&mut self, dir: &Path) {
        self.0.retain(&Store::load(dir).unwrap_or_default());
    }

    pub fn advance(&mut self, now: Instant) {
        self.0.tick(now);
    }

    pub fn read(&mut self, dir: &Path, keys: &[FieldKey]) -> Vec<FieldReading> {
        let loaded = Store::load(dir);
        let failed = loaded.is_err();
        let store = loaded.unwrap_or_default();
        self.0.retain(&store);
        let mut batches = BTreeMap::new();
        let now = Instant::now();
        keys.iter()
            .map(|key| {
                let mut reading = FieldReading {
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
                if !source.fields.iter().any(|f| f.field_id == key.field_id) {
                    return reading;
                }
                if !source.approved() {
                    reading.reason = Some("disabled".into());
                    return reading;
                }
                let batch = batches.entry(id).or_insert_with(|| {
                    self.0.configure(source, now);
                    self.0.read(id, now)
                });
                reading.sequence = self.0.sequence(id).to_string();
                reading.reason = None;
                if let Some(batch) = batch {
                    reading.age_ms = Some(batch.age.as_millis() as u64);
                    reading.max_age_ms = batch.max_age.as_millis() as u64;
                    match batch.fields.get(&key.field_id) {
                        Some(FieldSample::Ready(value)) => {
                            reading.health = Health::Ready;
                            reading.value_milli = Some(value.get());
                            if self.0.error(id).is_some() {
                                reading.reason = Some("retrying".into());
                            }
                        }
                        Some(FieldSample::Unavailable(UnavailableReason::IncompatibleUnits)) => {
                            reading.reason = Some("units".into())
                        }
                        _ => reading.reason = Some("field".into()),
                    }
                } else {
                    match self.0.error(id) {
                        Some(Error::WeatherTime) => reading.health = Health::Stale,
                        Some(Error::Cooldown(_)) => reading.reason = Some("cooldown".into()),
                        Some(Error::Offline | Error::Timeout | Error::Http(429 | 500..=599, _)) => {
                            reading.reason = Some("retrying".into())
                        }
                        Some(_) => reading.reason = Some("failed".into()),
                        None if self.0.sequence(id) > 0 => reading.health = Health::Stale,
                        None => reading.health = Health::Warming,
                    }
                }
                reading
            })
            .collect()
    }
}
