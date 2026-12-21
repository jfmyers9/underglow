use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicUsize, Ordering},
};
/// Process-wide cap: switching profiles cannot accumulate unbounded detached jobs.
/// There is deliberately no queue; a saturated source retries admission next tick.
pub(crate) const MAX_BACKGROUND_POLLS: usize = 4;

#[derive(Debug)]
pub(crate) struct WorkerBudget {
    pub(crate) active: AtomicUsize,
    pub(crate) limit: usize,
}

impl WorkerBudget {
    pub(crate) fn reserve(self: &Arc<Self>) -> Option<WorkerPermit> {
        self.active
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |active| {
                (active < self.limit).then_some(active + 1)
            })
            .ok()?;
        Some(WorkerPermit(self.clone()))
    }
}

pub(crate) struct WorkerPermit(Arc<WorkerBudget>);
impl Drop for WorkerPermit {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(crate) fn shared() -> Arc<WorkerBudget> {
    static BUDGET: OnceLock<Arc<WorkerBudget>> = OnceLock::new();
    BUDGET
        .get_or_init(|| {
            Arc::new(WorkerBudget {
                active: AtomicUsize::new(0),
                limit: MAX_BACKGROUND_POLLS,
            })
        })
        .clone()
}
