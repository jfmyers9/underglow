//! The engine owns admissions. A slot is released only after its worker
//! finishes process cleanup, even when the job has already been invalidated.
use super::{
    output::Output,
    runner::{self, Error},
    scheduler::Scheduler,
    store::Source,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

struct Worker {
    id: String,
    serial: u64,
    test: bool,
    deadline: Instant,
    cancel: Arc<AtomicBool>,
    result: Receiver<Result<Output, Error>>,
}

#[derive(Default)]
pub(super) struct Live {
    state: Arc<Mutex<Scheduler>>,
    workers: Vec<Worker>,
}

impl Live {
    pub fn attach(&self, sources: &mut crate::ingress::SharedSources, hardware: bool) {
        let state = self.state.clone();
        sources.command_reader = Some(Arc::new(move |id| {
            let scheduler = state.try_lock().ok()?;
            let entry = scheduler.entries.get(id)?;
            // A later preview grant cannot revive a stopped hardware binding.
            if hardware && !entry.hardware {
                return None;
            }
            entry.peek(Instant::now())
        }));
    }
    pub fn scheduler(&self) -> std::sync::MutexGuard<'_, Scheduler> {
        self.state
            .lock()
            .expect("engine owns the command scheduler")
    }
    fn launch(&mut self, dir: PathBuf, source: Source, serial: u64, test: bool, now: Instant) {
        let id = source.connection_id.clone();
        let deadline = now + Duration::from_secs(source.timeout_seconds);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let (tx, result) = mpsc::sync_channel(1);
        // A failed spawn disconnects the receiver, like a worker panic.
        let _ = thread::Builder::new()
            .name("command-reader".into())
            .spawn(move || {
                // Instrument only scheduled fixture jobs. Exercise the normal
                // deadline and cleanup paths without spawning a slow program.
                let profile = (!test && runner::simulated())
                    .then(|| std::env::var("UNDERGLOW_FIXTURE_BENCH").ok())
                    .flatten();
                let stalled = profile.as_deref() == Some("command-stalled");
                let measure = stalled || profile.as_deref() == Some("command");
                if measure {
                    eprintln!("command-start");
                }
                if stalled {
                    while !stop.load(Ordering::Acquire) && Instant::now() < deadline {
                        thread::sleep(Duration::from_millis(5));
                    }
                }
                let start = Instant::now();
                let result = runner::reviewed(&dir, &source, now, &stop);
                if measure {
                    eprintln!(
                        "command-end {} {}",
                        now.elapsed().as_nanos(),
                        if result.is_ok() {
                            start.elapsed().as_nanos()
                        } else {
                            0
                        }
                    );
                }
                let _ = tx.send(result);
            });
        self.workers.push(Worker {
            id,
            serial,
            test,
            deadline,
            cancel,
            result,
        });
    }
    pub fn test(
        &mut self,
        dir: &Path,
        source: &Source,
        job: String,
        now: Instant,
    ) -> Result<(), &'static str> {
        if self.workers.len() >= 2
            || self
                .workers
                .iter()
                .any(|w| w.test || w.id == source.connection_id)
        {
            return Err("Command workers are busy");
        }
        let serial = self.scheduler().test(&source.connection_id, job, now)?;
        self.launch(dir.into(), source.clone(), serial, true, now);
        Ok(())
    }
    pub fn admit(&mut self, dir: &Path, now: Instant) {
        while self.workers.len() < 2 {
            let (source, serial) = {
                let mut state = self.scheduler();
                let Some((id, serial)) =
                    state.admit(now, |id| self.workers.iter().any(|w| w.id == id))
                else {
                    break;
                };
                (state.entries[&id].source.clone(), serial)
            };
            self.launch(dir.into(), source, serial, false, now);
        }
    }

    pub fn poll(&mut self, now: Instant) -> Vec<(String, u64, Result<Output, Error>)> {
        let mut done = vec![];
        let mut state = self
            .state
            .lock()
            .expect("engine owns the command scheduler");
        self.workers.retain(|worker| {
            let active = state
                .entries
                .get(&worker.id)
                .is_some_and(|e| e.pending == Some(worker.serial));
            if !active || now >= worker.deadline {
                worker.cancel.store(true, Ordering::Release);
                if active {
                    state.finish(&worker.id, worker.serial, now, Err(Error::Timeout));
                }
            }
            let result = match worker.result.try_recv() {
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => Err(Error::Io),
                Ok(result) => result,
            };
            done.push((worker.id.clone(), worker.serial, result));
            false
        });
        done
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        for worker in &self.workers {
            worker.cancel.store(true, Ordering::Release);
        }
        let end = Instant::now() + Duration::from_millis(250);
        for worker in &self.workers {
            let _ = worker
                .result
                .recv_timeout(end.saturating_duration_since(Instant::now()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command_sources::Fixture;

    #[test]
    fn timed_out_worker_holds_slot_until_cleanup_and_cannot_publish() {
        let mut live = Live::default();
        let now = Instant::now();
        let source =
            crate::command_sources::store::fixture_disk("first".into(), "Disk".into()).unwrap();
        let id = &source.connection_id;
        let serial = {
            let mut scheduler = live.scheduler();
            scheduler.configure(std::slice::from_ref(&source), now);
            let e = scheduler.entries.get_mut(id).unwrap();
            e.approved = true;
            e.demand(&source.fields[0].field_id, now);
            scheduler.admit(now, |_| false).unwrap().1
        };
        let (tx, result) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let deadline = now + Duration::from_secs(3);
        live.workers.push(Worker {
            id: id.clone(),
            serial,
            test: false,
            deadline,
            cancel: cancel.clone(),
            result,
        });
        assert!(live.poll(deadline).is_empty());
        assert!(cancel.load(Ordering::Acquire));
        assert_eq!(live.workers.len(), 1);
        assert!(!live.scheduler().entries[id].approved);
        assert!(
            live.test(Path::new("."), &source, "test".into(), deadline)
                .is_err()
        );
        tx.send(Ok(Fixture::MacosData.sample().unwrap().into()))
            .unwrap();
        for (id, serial, result) in live.poll(deadline) {
            live.scheduler().finish(&id, serial, deadline, result);
        }
        assert!(live.workers.is_empty());
        assert!(live.scheduler().entries[id].peek(deadline).is_none());
    }
}
