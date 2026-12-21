//! Monotonic admission and publication rules. No threads, I/O or wall clock.
use super::{output::Output, runner::Error, store::Source};
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};
use underglow::{
    control::api::{FieldKey, FieldReading},
    meter::{FieldBatch, FieldProvider, FieldSample, Health},
};

const LEASE: Duration = Duration::from_secs(5);
const TEST_TTL: Duration = Duration::from_secs(300);
const TEST_SPACING: Duration = Duration::from_secs(2);

pub(super) struct Test {
    pub job: String,
    expires: Instant,
    pub result: Option<Result<Output, Error>>,
}

pub(super) struct Entry {
    pub source: Source,
    pub test: Option<Test>,
    pub approved: bool,
    pub pending: Option<u64>,
    pub reason: Option<String>,
    // Hardware demand belongs to this grant, independent of preview leases.
    pub hardware: bool,
    lease: Option<Instant>,
    next: Instant,
    sequence: u64,
    last: Option<(Instant, FieldBatch)>,
}

impl Entry {
    fn new(source: &Source, now: Instant) -> Self {
        Self {
            source: source.clone(),
            test: None,
            approved: false,
            pending: None,
            reason: None,
            hardware: false,
            lease: None,
            next: now,
            sequence: 0,
            last: None,
        }
    }
    pub fn stop(&mut self, reason: &str) {
        self.approved = false;
        self.hardware = false;
        self.test = None;
        self.pending = None;
        self.lease = None;
        self.last = None;
        self.reason = Some(reason.into());
        // Deliberately retain cadence and sequence across reapproval.
    }
    pub fn tested(&self) -> bool {
        self.test
            .as_ref()
            .is_some_and(|t| matches!(t.result, Some(Ok(_))))
    }
    pub fn allow(&mut self) -> Result<(), &'static str> {
        if !self.tested() {
            return Err("Run a successful reviewed test first");
        }
        self.test = None;
        self.approved = true;
        self.reason = None;
        Ok(())
    }
    fn expire(&mut self, now: Instant, wake: bool) {
        if self.test.as_ref().is_some_and(|t| wake || now >= t.expires) {
            self.stop("test_expired");
        }
        if self.lease.is_some_and(|until| wake || now >= until) {
            self.lease = None;
        }
        if self.approved && (wake || (!self.hardware && self.lease.is_none())) {
            self.pending = None;
        }
        if wake {
            self.last = None;
        }
    }
    fn due(&self, now: Instant) -> bool {
        self.approved
            && self.pending.is_none()
            && (self.hardware || self.lease.is_some_and(|end| now < end))
            && now >= self.next
    }
    pub fn peek(&self, now: Instant) -> Option<FieldBatch> {
        let (received, batch) = self.last.as_ref()?;
        let age = now.saturating_duration_since(*received);
        if !self.approved || age >= batch.max_age {
            return None;
        }
        Some(FieldBatch {
            age,
            ..batch.clone()
        })
    }
    pub fn demand(&mut self, field: &str, now: Instant) {
        if self.approved && self.source.fields.iter().any(|f| f.field_id == field) {
            self.lease = Some(now + LEASE);
        }
    }
    pub fn reading(&self, mut r: FieldReading, now: Instant) -> FieldReading {
        r.revision = self.source.execution_revision.to_string();
        if !self
            .source
            .fields
            .iter()
            .any(|f| f.field_id == r.key.field_id)
        {
            return r;
        }
        r.sequence = self.sequence.to_string();
        r.max_age_ms = self.source.interval_seconds * 2000;
        if !self.approved {
            r.reason = Some(
                self.reason
                    .clone()
                    .unwrap_or_else(|| "review_required".into()),
            );
            return r;
        }
        r.hardware = self.hardware;
        r.next_run_ms = Some(self.next.saturating_duration_since(now).as_millis() as u64);
        if let Some((received, batch)) = &self.last {
            let age = now.saturating_duration_since(*received).as_millis() as u64;
            r.age_ms = Some(age);
            if age >= r.max_age_ms {
                r.health = Health::Stale;
                r.reason = Some("stale".into());
            } else if let Some(FieldSample::Ready(value)) = batch.fields.get(&r.key.field_id) {
                r.health = Health::Ready;
                r.reason = None;
                r.value_milli = Some(value.get());
            } else {
                r.reason = Some("missing_field".into());
            }
        } else {
            r.health = Health::Warming;
            r.reason = Some(
                if self.pending.is_some() {
                    "running"
                } else {
                    "waiting"
                }
                .into(),
            );
        }
        r
    }
}

pub(super) fn empty(key: &FieldKey) -> FieldReading {
    FieldReading {
        weather: false,
        provider: Some(FieldProvider::Command),
        key: key.clone(),
        revision: "0".into(),
        sequence: "0".into(),
        age_ms: None,
        max_age_ms: 0,
        next_run_ms: None,
        hardware: false,
        health: Health::Unavailable,
        value_milli: None,
        reason: Some("missing".into()),
    }
}

#[derive(Default)]
pub(super) struct Scheduler {
    pub entries: BTreeMap<String, Entry>,
    cursor: String,
    serial: u64,
    next_test: Option<Instant>,
}

impl Scheduler {
    pub fn configure(&mut self, sources: &[Source], now: Instant) {
        self.entries
            .retain(|id, _| sources.iter().any(|s| s.connection_id == *id));
        for source in sources {
            let e = self
                .entries
                .entry(source.connection_id.clone())
                .or_insert_with(|| Entry::new(source, now));
            if !e.source.same_execution(source) {
                e.stop("changed");
            }
            if e.source != *source {
                e.source = source.clone();
            }
        }
    }
    pub fn expire(&mut self, now: Instant, wake: bool) {
        for entry in self.entries.values_mut() {
            entry.expire(now, wake);
        }
    }
    pub fn test(&mut self, id: &str, job: String, now: Instant) -> Result<u64, &'static str> {
        if self.next_test.is_some_and(|next| now < next) {
            return Err("Wait before testing again");
        }
        if self
            .entries
            .iter()
            .filter(|(k, e)| k.as_str() != id && e.test.is_some())
            .count()
            >= 4
        {
            return Err("Cancel a previous test first");
        }
        let e = self.entries.get_mut(id).ok_or("Unknown source")?;
        if e.approved || e.pending.is_some() {
            return Err("Stop this source before testing");
        }
        self.next_test = Some(now + TEST_SPACING);
        self.serial += 1;
        e.pending = Some(self.serial);
        e.reason = None;
        e.test = Some(Test {
            job,
            expires: now + TEST_TTL,
            result: None,
        });
        Ok(self.serial)
    }

    // Walk from the last admission, including when a slot was held for
    // cleanup. Missed intervals never accumulate as queued work.
    pub fn admit(&mut self, now: Instant, busy: impl Fn(&str) -> bool) -> Option<(String, u64)> {
        let id = self
            .entries
            .iter()
            .filter(|(id, e)| e.due(now) && !busy(id))
            .min_by_key(|(id, _)| (*id <= &self.cursor, *id))?
            .0
            .clone();
        let e = self.entries.get_mut(&id)?;
        self.cursor.clone_from(&id);
        self.serial += 1;
        e.next = now + Duration::from_secs(e.source.interval_seconds);
        e.pending = Some(self.serial);
        Some((id, self.serial))
    }
    pub fn finish(&mut self, id: &str, serial: u64, now: Instant, result: Result<Output, Error>) {
        let Some(e) = self.entries.get_mut(id) else {
            return;
        };
        e.expire(now, false);
        if e.pending != Some(serial) {
            return;
        }
        e.pending = None;
        if let Some(t) = &mut e.test {
            t.result = Some(result);
            return;
        }
        if !e.approved || (!e.hardware && e.lease.is_none()) {
            return;
        }
        match result {
            Ok(disk) => {
                e.sequence += 1;
                let fields = e
                    .source
                    .fields
                    .iter()
                    .map(|f| {
                        (
                            f.field_id.clone(),
                            disk.sample(&e.source.format, &f.selector),
                        )
                    })
                    .collect();
                e.last = Some((
                    now,
                    FieldBatch {
                        fields: Arc::new(fields),
                        sequence: e.sequence,
                        age: Duration::ZERO,
                        max_age: Duration::from_secs(e.source.interval_seconds * 2),
                    },
                ));
            }
            Err(err) => e.stop(&err.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_sources::Fixture;

    fn disk() -> Result<Output, Error> {
        Ok(Fixture::MacosData.sample()?.into())
    }
    fn source() -> Source {
        crate::command_sources::store::fixture_disk("disk".into(), "Disk".into()).unwrap()
    }
    fn approved(s: &mut Scheduler, source: &Source, now: Instant) {
        let id = &source.connection_id;
        let serial = s.test(id, "test".into(), now).unwrap();
        s.finish(id, serial, now, disk());
        assert!(s.entries[id].peek(now).is_none());
        s.entries.get_mut(id).unwrap().allow().unwrap();
    }
    fn demand(s: &mut Scheduler, source: &Source, now: Instant) {
        let e = s.entries.get_mut(&source.connection_id).unwrap();
        for f in &source.fields {
            e.demand(&f.field_id, now);
        }
    }

    #[test]
    fn two_clients_two_fields_and_sixty_fps_share_ten_starts_in_ten_minutes() {
        let start = Instant::now();
        let source = source();
        let mut s = Scheduler::default();
        s.configure(std::slice::from_ref(&source), start);
        demand(&mut s, &source, start);
        assert!(s.admit(start, |_| false).is_none());
        approved(&mut s, &source, start);
        assert!(s.admit(start, |_| false).is_none());
        let mut starts = vec![];
        for frame in 0..600 * 60 {
            let now = start + Duration::from_millis(frame * 1000 / 60);
            s.expire(now, false);
            if frame % 30 == 0 {
                for _ in 0..2 {
                    demand(&mut s, &source, now);
                }
            }
            if let Some((id, serial)) = s.admit(now, |_| false) {
                assert!(s.admit(now, |_| false).is_none());
                starts.push(frame);
                s.finish(&id, serial, now, disk());
            }
            let batch = s.entries[&source.connection_id].peek(now).unwrap();
            assert_eq!(batch.fields.len(), 2);
            assert_eq!(batch.sequence, frame / 3600 + 1);
        }
        assert_eq!(starts, (0..10).map(|n| 3600 * n).collect::<Vec<_>>());
        let later = start + Duration::from_secs(700);
        s.expire(later, false);
        assert!(s.admit(later, |_| false).is_none());
        assert!(s.entries[&source.connection_id].peek(later).is_none());
    }

    #[test]
    fn keyboard_demand_outlives_preview_but_never_survives_revocation() {
        let now = Instant::now();
        let source = source();
        let id = &source.connection_id;
        let mut s = Scheduler::default();
        s.configure(std::slice::from_ref(&source), now);
        approved(&mut s, &source, now);
        s.entries.get_mut(id).unwrap().hardware = true;
        demand(&mut s, &source, now);
        let (_, first) = s.admit(now, |_| false).unwrap();
        s.finish(id, first, now, disk());
        let later = now + Duration::from_secs(source.interval_seconds);
        s.expire(later, false);
        let (_, second) = s.admit(later, |_| false).unwrap();
        assert!(s.admit(later, |_| false).is_none());
        s.finish(id, second, later, disk());
        assert_eq!(s.entries[id].peek(later).unwrap().sequence, 2);
        let due = later + Duration::from_secs(source.interval_seconds);
        let (_, pending) = s.admit(due, |_| false).unwrap();
        s.entries.get_mut(id).unwrap().hardware = false;
        s.expire(due, false);
        s.finish(id, pending, due, disk());
        assert_eq!(s.entries[id].peek(due).unwrap().sequence, 2);
        s.entries.get_mut(id).unwrap().hardware = true;
        s.entries.get_mut(id).unwrap().stop("stopped");
        approved(&mut s, &source, due);
        assert!(!s.entries[id].hardware);
        assert!(s.admit(due + Duration::from_secs(300), |_| false).is_none());
    }

    #[test]
    fn expiry_stop_wake_replacement_and_errors_discard_late_jobs() {
        let now = Instant::now();
        for cause in ["stop", "wake", "lease", "changed", "timeout", "failed"] {
            let mut source = source();
            let id = source.connection_id.clone();
            let mut s = Scheduler::default();
            s.configure(std::slice::from_ref(&source), now);
            approved(&mut s, &source, now);
            demand(&mut s, &source, now);
            let (_, serial) = s.admit(now, |_| false).unwrap();
            source.name = "Renamed".into();
            source.revision += 1;
            s.configure(std::slice::from_ref(&source), now);
            assert!(s.entries[&id].approved);
            let later = now + LEASE;
            match cause {
                "stop" => s.entries.get_mut(&id).unwrap().stop("stopped"),
                "wake" => s.expire(now, true),
                "lease" => s.expire(later, false),
                "changed" => {
                    source.sha256 = "1".repeat(64);
                    s.configure(std::slice::from_ref(&source), now);
                }
                "timeout" => s.finish(&id, serial, now, Err(Error::Timeout)),
                _ => s.finish(&id, serial, now, Err(Error::Exit(Some(1)))),
            }
            demand(&mut s, &source, later);
            s.finish(&id, serial, later, disk());
            assert!(s.entries[&id].peek(later).is_none());
            if !matches!(cause, "lease" | "wake") {
                assert!(!s.entries[&id].approved);
                assert!(s.entries.get_mut(&id).unwrap().allow().is_err());
                approved(&mut s, &source, later);
                demand(&mut s, &source, later);
            }
            assert!(s.admit(later, |_| false).is_none());
            let due = now + Duration::from_secs(300);
            s.expire(due, false);
            demand(&mut s, &source, due);
            let (_, serial) = s.admit(due, |_| false).unwrap();
            s.finish(&id, serial, due, disk());
            assert_eq!(s.entries[&id].peek(due).unwrap().sequence, 1);
            assert!(s.admit(due, |_| false).is_none());
        }
    }

    #[test]
    fn fair_admission_and_field_local_failure() {
        let now = Instant::now();
        let mut s = Scheduler::default();
        let sources = [source(), source(), source()];
        s.configure(&sources, now);
        for source in &sources {
            s.entries.get_mut(&source.connection_id).unwrap().approved = true;
            demand(&mut s, source, now);
        }
        let (id, serial) = s.admit(now, |_| false).unwrap();
        let mut sample = disk().unwrap();
        sample.nodes[1].milli = None;
        s.finish(&id, serial, now, Ok(sample));
        let e = &s.entries[&id];
        let get = |index: usize| {
            e.reading(
                empty(&FieldKey {
                    connection_id: id.clone(),
                    field_id: e.source.fields[index].field_id.clone(),
                }),
                now,
            )
        };
        assert_eq!(get(0).value_milli, Some(44000));
        assert_eq!(get(1).reason.as_deref(), Some("missing_field"));
        let later = now + Duration::from_secs(61);
        for source in &sources {
            demand(&mut s, source, later);
        }
        assert_ne!(s.admit(later, |_| false).unwrap().0, id);
        assert_ne!(s.admit(later, |_| false).unwrap().0, id);
        assert!(s.admit(later, |k| k == id).is_none());
    }
}
