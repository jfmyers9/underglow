//! One instance per engine generation. Reviews, test receipts, grants and
//! preview leases never enter the setup, source store or engine state file.
use super::{
    live::Live,
    output::Output,
    runner, scheduler,
    store::{Field, Source, Store},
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
        command::{Builder, Format, Operation, Purpose},
    },
    meter::FieldProvider,
    setup::SetupDocument,
    setup_library::SetupLibrary,
};

#[derive(PartialEq, Clone)]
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

struct Preparing {
    token: String,
    guard: Guard,
    result: std::sync::mpsc::Receiver<source_store::Result<Source>>,
    expires: Instant,
}

#[derive(Default)]
pub(crate) struct Studio {
    preparing: Option<Preparing>,
    drafts: BTreeMap<String, (Source, Guard)>,
    live: Live,
    reviews: BTreeMap<String, Review>,
    clock: Option<(Instant, SystemTime)>,
    next_check: Option<Instant>,
    next_probe: Option<Instant>,
    probe: Option<std::sync::mpsc::Receiver<Vec<Source>>>,
}

impl Studio {
    pub fn attach(&self, sources: &mut crate::ingress::SharedSources, hardware: bool) {
        self.live.attach(sources, hardware);
    }

    // Called under the setup/source review lock. Validate the entire set
    // before arming any entry. No workers start until the next engine tick.
    pub fn arm(&mut self, dir: &Path, doc: &SetupDocument) -> Result<(), Error> {
        let now = Instant::now();
        self.expire(now, SystemTime::now());
        self.refresh(dir, now)?;
        let mut state = self.live.scheduler();
        for signal in doc.required_fields(FieldProvider::Command) {
            if !state.entries.get(&signal.connection_id).is_some_and(|e| {
                e.approved
                    && e.source
                        .fields
                        .iter()
                        .any(|f| f.field_id == signal.field_id)
            }) {
                return Err(super::UNAVAILABLE.into());
            }
        }
        for signal in doc.required_fields(FieldProvider::Command) {
            state
                .entries
                .get_mut(&signal.connection_id)
                .unwrap()
                .hardware = true;
        }
        Ok(())
    }

    pub fn disarm(&self) {
        let mut state = self.live.scheduler();
        for e in state.entries.values_mut() {
            e.hardware = false;
        }
        state.expire(Instant::now(), false);
    }

    fn stop(&mut self, id: Option<&str>) {
        if id.is_none() {
            self.preparing = None;
        }
        self.drafts.retain(|k, _| id.is_some_and(|id| id != k));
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
        self.reviews.retain(|_, r| {
            r.guard.store == store.revision
                && (r.source.fields.is_empty() || store.sources.contains(&r.source))
        });
        self.drafts.retain(|_, (_, g)| g.store == store.revision);
        let mut sources = store.sources.clone();
        sources.extend(self.drafts.values().map(|(s, _)| s.clone()));
        self.live.scheduler().configure(&sources, now);
        Ok(store)
    }

    // A selected path can be slow or disappear. Background identity checks
    // must never hold the scheduler lock or block the engine's frame loop.
    // Workers independently verify each invocation before and after execution.
    fn probe_identities(&mut self, now: Instant) {
        if runner::simulated() {
            return;
        }
        if let Some(rx) = &self.probe {
            let failed = match rx.try_recv() {
                Ok(failed) => failed,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => {
                    self.probe = None;
                    self.stop(None);
                    return;
                }
            };
            self.probe = None;
            for source in failed {
                let id = &source.connection_id;
                if self.live.scheduler().entries.get(id).is_some_and(|e| {
                    e.source.same_execution(&source) && (e.approved || e.test.is_some())
                }) {
                    self.stop(Some(id));
                    if let Some(e) = self.live.scheduler().entries.get_mut(id) {
                        e.reason = Some("identity_changed".into());
                    }
                }
            }
        }
        if self.next_probe.is_some_and(|next| now < next) {
            return;
        }
        self.next_probe = Some(now + Duration::from_millis(500));
        let mut active = self
            .live
            .scheduler()
            .entries
            .values()
            .filter(|e| e.approved || e.test.is_some())
            .map(|e| e.source.clone())
            .collect::<Vec<_>>();
        if active.is_empty() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.probe = Some(rx);
        let _ = std::thread::Builder::new()
            .name("command-identities".into())
            .spawn(move || {
                active.retain(|s| runner::unchanged(s).is_err());
                let _ = tx.send(active);
            });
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
        if self
            .preparing
            .as_ref()
            .is_some_and(|p| wake || now >= p.expires)
        {
            self.preparing = None;
        }
        if !self.drafts.is_empty() {
            let state = self.live.scheduler();
            self.drafts
                .retain(|k, _| state.entries.get(k).is_some_and(|e| e.test.is_some()));
        }
    }

    pub fn advance(&mut self, dir: &Path) {
        let now = Instant::now();
        self.expire(now, SystemTime::now());
        self.probe_identities(now);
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

    pub fn read(&mut self, dir: &Path, keys: &[FieldKey], observe: bool) -> Vec<FieldReading> {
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
        self.read_fields(dir, keys, now, observe)
    }

    fn read_fields(
        &mut self,
        dir: &Path,
        keys: &[FieldKey],
        now: Instant,
        observe: bool,
    ) -> Vec<FieldReading> {
        if !observe {
            let mut state = self.live.scheduler();
            for k in keys {
                if let Some(e) = state.entries.get_mut(&k.connection_id) {
                    e.demand(&k.field_id, now);
                }
            }
            drop(state);
            self.live.admit(dir, now);
        }
        let state = self.live.scheduler();
        keys.iter()
            .map(|k| match state.entries.get(&k.connection_id) {
                Some(e) => e.reading(scheduler::empty(k), now),
                None => scheduler::empty(k),
            })
            .collect()
    }

    fn ticket(
        &mut self,
        s: &Source,
        purpose: Purpose,
        guard: Guard,
        now: Instant,
        refs: std::collections::BTreeSet<String>,
    ) -> Result<Value, Error> {
        let connection_id = s.connection_id.clone();
        let fixture = runner::simulated();
        let ticket = source_store::id("review")?;
        self.reviews
            .retain(|_, r| r.source.connection_id != connection_id);
        self.reviews.insert(
            ticket.clone(),
            Review {
                guard,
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
            "mount":s.mount,"volume": [s.volume.0.to_string(), s.volume.1.to_string()],
            "reader": s.reader, "format":s.format,"references":refs, "fields": s.fields,
            "interval_seconds": s.interval_seconds, "timeout_seconds": s.timeout_seconds,
        }))
    }

    pub fn handle(
        &mut self,
        dir: &Path,
        active: Option<&SetupDocument>,
        library: Option<&SetupLibrary>,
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
                library: library.ok_or("Library unavailable")?.revision,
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
        let references = |id: &str| {
            let mut names = std::collections::BTreeSet::new();
            for doc in active
                .into_iter()
                .chain(library.into_iter().flat_map(|l| l.documents.iter()))
            {
                if doc
                    .fields_for(FieldProvider::Command)
                    .any(|s| s.connection_id == id)
                {
                    names.insert(doc.name.clone());
                }
            }
            names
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
                            "hardware": e.hardware,
                            "interval_seconds":s.interval_seconds,"timeout_seconds":s.timeout_seconds,
                            "format":s.format.kind_name(),
                            "references":references(&s.connection_id),
                            "tested": e.tested(),
                            "running": e.pending.is_some(),
                            "reason": e.reason,
                        })
                    })
                    .collect::<Vec<_>>();
                Ok(
                    json!({"revision":store.revision.to_string(),"library_revision":guard()?.library.to_string(),"fixture":fixture,"sources":sources}),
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
                self.ticket(s, purpose, guard()?, now, references(&connection_id))
            }
            Operation::Confirm { ticket } => {
                let review = self
                    .reviews
                    .remove(&ticket)
                    .ok_or("Unknown or expired review")?;
                let s = &review.source;
                let draft = s.fields.is_empty();
                if review.guard != guard()? || (!draft && s != source(&s.connection_id)?) {
                    return Err("Review changed. Review again.".into());
                }
                runner::unchanged(s)?;
                match review.purpose {
                    Purpose::Test => {
                        let job = source_store::id("test")?;
                        // The worker rechecks the execution under its own lock.
                        drop(lock);
                        if draft {
                            let mut sources = store.sources.clone();
                            sources.extend(self.drafts.values().map(|(s, _)| s.clone()));
                            sources.push(s.clone());
                            self.live.scheduler().configure(&sources, now);
                        }
                        self.live.test(dir, s, job.clone(), now)?;
                        if draft {
                            self.drafts
                                .insert(s.connection_id.clone(), (s.clone(), review.guard));
                        }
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
                let entry = state
                    .entries
                    .values()
                    .find(|e| e.test.as_ref().is_some_and(|t| t.job == job))
                    .ok_or("Unknown or expired test")?;
                Ok(match &entry.test.as_ref().unwrap().result {
                    None => json!({"state":"running","fixture":fixture}),
                    Some(Err(err)) => {
                        json!({"state":"failed","fixture":fixture,"reason":err.to_string()})
                    }
                    Some(Ok(out)) => {
                        let mut value = json!({"state":"ready","fixture":fixture,"nodes":out.nodes,"truncated":out.truncated});
                        if entry.source.format == Format::Disk {
                            value["mount"] =
                                json!(entry.source.mount.as_deref().unwrap_or(runner::MOUNT));
                            value["used_percent_milli"] = json!(out.nodes[0].milli);
                            value["available_gib_milli"] = json!(out.nodes[1].milli);
                        }
                        value
                    }
                })
            }
            Operation::Build { request } => match *request {
                Builder::Example { form } => {
                    if !super::store::valid_form(&form) {
                        return Err("Check the paths, arguments and timing.".into());
                    }
                    let out = Output::example(&form.format)?;
                    Ok(json!({"state":"example","nodes":out.nodes,"truncated":out.truncated}))
                }
                Builder::Review { form, revision } => {
                    if store.revision.to_string() != revision {
                        return Err("Sources changed. Refresh and review again.".into());
                    }
                    if !super::store::valid_form(&form) {
                        return Err("Check the paths, arguments and timing.".into());
                    }
                    if self.preparing.is_some() {
                        return Err("Another command is being reviewed. Try again shortly.".into());
                    }
                    let token = source_store::id("prepare")?;
                    let (tx, result) = std::sync::mpsc::sync_channel(1);
                    // Path checks and executable hashing must never block a frame.
                    std::thread::Builder::new()
                        .name("review-program".into())
                        .spawn(move || {
                            let _ = tx.send(Source::capture(form));
                        })?;
                    self.preparing = Some(Preparing {
                        token: token.clone(),
                        guard: guard()?,
                        result,
                        expires: now + Duration::from_secs(15),
                    });
                    Ok(json!({"token":token}))
                }
                Builder::Prepared { token } => {
                    let p = self
                        .preparing
                        .as_ref()
                        .filter(|p| p.token == token)
                        .ok_or("Review expired")?;
                    let result = match p.result.try_recv() {
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            return Ok(json!({"state":"pending"}));
                        }
                        other => other,
                    };
                    let p = self.preparing.take().unwrap();
                    if p.guard != guard()? {
                        return Err("Sources changed. Review again.".into());
                    }
                    let s = result.map_err(|_| "Program check interrupted")?.map_err(
                        |_| "Check the executable, its permissions and working directory.",
                    )?;
                    if self.reviews.len() >= 36 {
                        return Err("Too many pending reviews.".into());
                    }
                    self.ticket(&s, Purpose::Test, p.guard, now, Default::default())
                }
                Builder::Save { job, selected } => {
                    let s = {
                        let state = self.live.scheduler();
                        let e = state
                            .entries
                            .values()
                            .find(|e| e.test.as_ref().is_some_and(|t| t.job == job))
                            .ok_or("Test expired. Run once again.")?;
                        let output = e
                            .test
                            .as_ref()
                            .and_then(|t| t.result.as_ref()?.as_ref().ok())
                            .ok_or("A successful test is required.")?;
                        if !e.source.fields.is_empty() {
                            if selected.len() != e.source.fields.len()
                                || selected.iter().zip(&e.source.fields).any(|(i, f)| {
                                    output.selector(&e.source.format, *i).as_deref()
                                        != Some(f.selector.as_str())
                                })
                            {
                                return Err(
                                    "This test was already saved with a different field selection."
                                        .into(),
                                );
                            }
                            return Ok(json!({"saved":e.source.connection_id}));
                        }
                        let (draft, base) = self
                            .drafts
                            .get(&e.source.connection_id)
                            .ok_or("Test expired")?;
                        if base != &guard()? || draft != &e.source {
                            return Err("The source or library changed. Test again.".into());
                        }
                        let mut s = draft.clone();
                        if !(1..=32).contains(&selected.len()) {
                            return Err("Choose one to 32 numeric fields.".into());
                        }
                        for i in selected {
                            let selector = output
                                .selector(&s.format, i)
                                .ok_or("Select a numeric field.")?;
                            if s.fields.iter().any(|f| f.selector == selector) {
                                return Err("Duplicate field.".into());
                            }
                            s.fields.push(Field {
                                field_id: source_store::id("field")?,
                                selector,
                                unit: output.nodes[i].unit.clone().unwrap_or_default(),
                            });
                        }
                        s
                    };
                    runner::unchanged(&s)?;
                    let mut next = store.clone();
                    next.sources.push(s.clone());
                    let mut current = store;
                    current.commit(dir, next)?;
                    let id = s.connection_id.clone();
                    self.drafts.remove(&id);
                    // Carry only the matching one-shot receipt across field selection.
                    self.live.scheduler().entries.get_mut(&id).unwrap().source = s;
                    Ok(json!({"saved":id}))
                }
                Builder::Details { connection_id } => {
                    let s = source(&connection_id)?;
                    Ok(json!({"form":s.form(),"revision":s.revision.to_string()}))
                }
                Builder::Delete {
                    connection_id,
                    revision,
                    library_revision,
                } => {
                    if revision != store.revision.to_string()
                        || library_revision != guard()?.library.to_string()
                    {
                        return Err("Sources changed. Refresh before deleting.".into());
                    }
                    source(&connection_id)?;
                    if !references(&connection_id).is_empty() {
                        return Err("Remove this source from all saved setups first.".into());
                    }
                    let mut next = store.clone();
                    next.sources.retain(|s| s.connection_id != connection_id);
                    let mut current = store;
                    current.commit(dir, next)?;
                    self.stop(Some(&connection_id));
                    Ok(json!({"state":"deleted"}))
                }
            },
            Operation::Read { connection_id } => {
                let keys = source(&connection_id)?
                    .fields
                    .iter()
                    .map(|f| FieldKey {
                        connection_id: connection_id.clone(),
                        field_id: f.field_id.clone(),
                    })
                    .collect::<Vec<_>>();
                Ok(json!({"fixture":fixture,"fields":self.read_fields(dir,&keys,now,false)}))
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
                Ok(super::super::Fixture::MacosData.sample().unwrap().into()),
            );
            assert!(studio.reviews.is_empty());
            assert!(!state.entries[&id].tested());
        }
    }
}
