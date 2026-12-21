//! One instance per engine generation. Reviews, test receipts, grants and
//! preview leases never enter the setup, source store or engine state file.
use super::{
    live::Live,
    runner, scheduler,
    store::{Source, Store},
};
use crate::{ownership::Error, source_store};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant, SystemTime},
};
use underglow::{
    control::{
        api::{FieldKey, FieldReading},
        command::{Operation, Purpose},
    },
    meter::FieldSample,
    setup::SetupDocument,
};

#[derive(PartialEq)]
struct Guard {
    library: u64,
    active: Option<(String, u64)>,
    store: u64,
}

struct Review {
    guard: Guard,
    source: Source,
    purpose: Purpose,
    expires: Instant,
}

#[derive(Default)]
pub(crate) struct Studio {
    live: Live,
    reviews: BTreeMap<String, Review>,
    clock: Option<(Instant, SystemTime)>,
    next_check: Option<Instant>,
}

impl Studio {
    pub fn attach(&self, sources: &mut crate::ingress::SharedSources) {
        self.live.attach(sources);
    }

    fn stop(&mut self, id: Option<&str>) {
        self.reviews
            .retain(|_, r| id.is_some_and(|k| k != r.source.connection_id));
        for (key, e) in &mut self.live.scheduler().entries {
            if id.is_none_or(|k| k == key) {
                e.stop("stopped");
            }
        }
    }

    fn refresh(&mut self, dir: &Path, now: Instant) -> Result<Store, Error> {
        self.next_check = Some(now + Duration::from_millis(500));
        let store = match Store::load(dir) {
            Ok(store) => store,
            Err(error) => {
                self.stop(None);
                return Err(error.into());
            }
        };
        self.reviews
            .retain(|_, r| r.guard.store == store.revision && store.sources.contains(&r.source));
        self.live.scheduler().configure(&store.sources, now);
        for s in &store.sources {
            let checking = {
                let state = self.live.scheduler();
                let e = &state.entries[&s.connection_id];
                e.approved || e.test.is_some()
            };
            if checking && runner::unchanged(s).is_err() {
                // A source can disappear between invocations without any
                // mutation of the saved definition.
                self.reviews
                    .retain(|_, r| r.source.connection_id != s.connection_id);
                self.live
                    .scheduler()
                    .entries
                    .get_mut(&s.connection_id)
                    .unwrap()
                    .stop("identity_changed");
            }
        }
        Ok(store)
    }

    fn expire(&mut self, now: Instant, wall: SystemTime) {
        let wake = self.clock.replace((now, wall)).is_some_and(|(prev, then)| {
            let elapsed = now.saturating_duration_since(prev);
            elapsed >= Duration::from_secs(5)
                || wall.duration_since(then).map_or(true, |real| {
                    real.abs_diff(elapsed) >= Duration::from_secs(1)
                })
        });
        self.reviews.retain(|_, r| !wake && now < r.expires);
        self.live.scheduler().expire(now, wake);
    }

    pub fn advance(&mut self, dir: &Path) {
        let now = Instant::now();
        self.expire(now, SystemTime::now());
        let done = self.live.poll(now);
        let check = self.next_check.is_some_and(|t| now >= t)
            && self
                .live
                .scheduler()
                .entries
                .values()
                .any(|e| e.approved || e.test.is_some());
        if check || !done.is_empty() {
            // Reconcile replacement/removal before accepting any receipt.
            if self.refresh(dir, now).is_ok() {
                let mut state = self.live.scheduler();
                for (id, serial, result) in done {
                    state.finish(&id, serial, now, result);
                }
            }
        }
        self.live.admit(dir, now);
    }

    pub fn read(&mut self, dir: &Path, keys: &[FieldKey]) -> Vec<FieldReading> {
        let now = Instant::now();
        self.expire(now, SystemTime::now());
        if self.refresh(dir, now).is_err() {
            return keys
                .iter()
                .map(|k| FieldReading {
                    reason: Some("store".into()),
                    ..scheduler::empty(k)
                })
                .collect();
        }
        self.demand(dir, keys, now)
    }

    fn demand(&mut self, dir: &Path, keys: &[FieldKey], now: Instant) -> Vec<FieldReading> {
        {
            let mut state = self.live.scheduler();
            for k in keys {
                if let Some(e) = state.entries.get_mut(&k.connection_id) {
                    e.demand(&k.field_id, now);
                }
            }
        }
        self.live.admit(dir, now);
        let state = self.live.scheduler();
        keys.iter()
            .map(|k| match state.entries.get(&k.connection_id) {
                Some(e) => e.reading(scheduler::empty(k), now),
                None => scheduler::empty(k),
            })
            .collect()
    }

    pub fn handle(
        &mut self,
        dir: &Path,
        active: Option<&SetupDocument>,
        library: Option<u64>,
        op: Operation,
    ) -> Result<Value, Error> {
        let now = Instant::now();
        self.expire(now, SystemTime::now());
        if let Operation::Stop { connection_id } = op {
            self.stop(connection_id.as_deref());
            self.advance(dir);
            return Ok(json!({"state":"stopped"}));
        }
        if let Operation::Cancel { job } = op {
            let id = self
                .live
                .scheduler()
                .entries
                .iter()
                .find(|(_, e)| e.test.as_ref().is_some_and(|t| t.job == job))
                .map(|(k, _)| k.clone())
                .ok_or("Unknown or expired test")?;
            self.stop(Some(&id));
            self.advance(dir);
            return Ok(json!({"state":"cancelled"}));
        }

        let lock = matches!(op, Operation::Confirm { .. } | Operation::Review { .. })
            .then(|| source_store::lock(dir))
            .transpose()?;
        let store = self.refresh(dir, now)?;
        let guard = || -> Result<Guard, Error> {
            Ok(Guard {
                library: library.ok_or("Library unavailable")?,
                active: active.map(|doc| (doc.id.clone(), doc.revision)),
                store: store.revision,
            })
        };
        let source = |id: &str| {
            store
                .sources
                .iter()
                .find(|s| s.connection_id == id)
                .ok_or("Unknown command source")
        };
        let fixture = runner::simulated();
        match op {
            Operation::List => {
                let state = self.live.scheduler();
                let sources = store
                    .sources
                    .iter()
                    .map(|s| {
                        let e = &state.entries[&s.connection_id];
                        json!({
                            "connection_id": s.connection_id,
                            "name": s.name,
                            "revision": s.revision.to_string(),
                            "execution_revision": s.execution_revision.to_string(),
                            "fields": s.fields,
                            "approved": e.approved,
                            "tested": e.tested(),
                            "running": e.pending.is_some(),
                            "reason": e.reason,
                        })
                    })
                    .collect::<Vec<_>>();
                Ok(
                    json!({"revision":store.revision.to_string(),"fixture":fixture,"sources":sources}),
                )
            }
            Operation::Review {
                connection_id,
                purpose,
            } => {
                let s = source(&connection_id)?;
                runner::unchanged(s)?;
                {
                    let state = self.live.scheduler();
                    let e = &state.entries[&connection_id];
                    if e.approved || e.pending.is_some() {
                        return Err("Stop this source before reviewing again".into());
                    }
                    if purpose == Purpose::Live && !e.tested() {
                        return Err("Run a successful reviewed test first".into());
                    }
                }
                let ticket = source_store::id("review")?;
                self.reviews
                    .retain(|_, r| r.source.connection_id != connection_id);
                self.reviews.insert(
                    ticket.clone(),
                    Review {
                        guard: guard()?,
                        source: s.clone(),
                        purpose,
                        expires: now + Duration::from_secs(60),
                    },
                );
                Ok(json!({
                    "ticket": ticket, "purpose": purpose, "expires_in_seconds": 60,
                    "fixture": fixture, "connection_id": connection_id, "name": s.name,
                    "execution_revision": s.execution_revision.to_string(),
                    "program": s.program, "args": s.args, "working_dir": s.working_dir,
                    "environment": s.environment, "sha256": s.sha256,
                    "volume": [s.volume.0.to_string(), s.volume.1.to_string()],
                    "reader": s.reader, "fields": s.fields,
                    "interval_seconds": s.interval_seconds, "timeout_seconds": s.timeout_seconds,
                }))
            }
            Operation::Confirm { ticket } => {
                let review = self
                    .reviews
                    .remove(&ticket)
                    .ok_or("Unknown or expired review")?;
                let s = source(&review.source.connection_id)?;
                if review.guard != guard()? || review.source != *s {
                    return Err("Review changed. Review again.".into());
                }
                runner::unchanged(s)?;
                match review.purpose {
                    Purpose::Test => {
                        let job = source_store::id("test")?;
                        // The worker rechecks the execution under its own lock.
                        drop(lock);
                        self.live.test(dir, s, job.clone(), now)?;
                        Ok(json!({"state":"running","job":job,"fixture":fixture}))
                    }
                    Purpose::Live => {
                        self.live
                            .scheduler()
                            .entries
                            .get_mut(&s.connection_id)
                            .ok_or("Unknown source")?
                            .allow()?;
                        Ok(json!({"state":"approved","fixture":fixture}))
                    }
                }
            }
            Operation::Result { job } => {
                let state = self.live.scheduler();
                let test = state
                    .entries
                    .values()
                    .filter_map(|e| e.test.as_ref())
                    .find(|t| t.job == job)
                    .ok_or("Unknown or expired test")?;
                let value = |sample| match sample {
                    FieldSample::Ready(n) => Some(n.get()),
                    _ => None,
                };
                Ok(match &test.result {
                    None => json!({"state":"running","fixture":fixture}),
                    Some(Err(err)) => {
                        json!({"state":"failed","fixture":fixture,"reason":err.to_string()})
                    }
                    Some(Ok(disk)) => {
                        json!({"state":"ready","fixture":fixture,"used_percent_milli":value(disk.used_percent),"available_gib_milli":value(disk.available_gib)})
                    }
                })
            }
            Operation::Read { connection_id } => {
                let keys = source(&connection_id)?
                    .fields
                    .iter()
                    .map(|f| FieldKey {
                        connection_id: connection_id.clone(),
                        field_id: f.field_id.clone(),
                    })
                    .collect::<Vec<_>>();
                Ok(json!({"fixture":fixture,"fields":self.demand(dir,&keys,now)}))
            }
            Operation::Cancel { .. } | Operation::Stop { .. } => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tickets_expire_and_wake_cancels_a_test_even_if_monotonic_time_paused() {
        let now = Instant::now();
        let wall = SystemTime::now();
        for sleep in [false, true] {
            let mut studio = Studio::default();
            let source =
                crate::command_sources::store::fixture_disk("first".into(), "Disk".into()).unwrap();
            let id = source.connection_id.clone();
            studio.expire(now, wall);
            studio
                .live
                .scheduler()
                .configure(std::slice::from_ref(&source), now);
            studio.reviews.insert(
                "ticket".into(),
                Review {
                    guard: Guard {
                        library: 1,
                        active: None,
                        store: 1,
                    },
                    source,
                    purpose: Purpose::Test,
                    expires: now + Duration::from_secs(60),
                },
            );
            let serial = studio
                .live
                .scheduler()
                .test(&id, "job".into(), now)
                .unwrap();
            if sleep {
                studio.expire(now, wall + Duration::from_secs(2));
            } else {
                for sec in 1..=300 {
                    let elapsed = Duration::from_secs(sec);
                    studio.expire(now + elapsed, wall + elapsed);
                    assert_eq!(studio.reviews.is_empty(), sec >= 60);
                }
            }
            let mut state = studio.live.scheduler();
            state.finish(
                &id,
                serial,
                now,
                Ok(super::super::Fixture::MacosData.sample().unwrap()),
            );
            assert!(studio.reviews.is_empty());
            assert!(!state.entries[&id].tested());
        }
    }
}
