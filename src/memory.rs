//! Whole-machine physical RAM. No process enumeration, swap or container limits.
use crate::monitor::Provider;
use std::time::Duration;
use underglow::meter::MetricSample;
use underglow::setup::Metric;

#[derive(Default)]
pub(crate) struct Memory;

impl Provider for Memory {
    const METRIC: Metric = Metric::MemoryUsage;
    const THREAD: &'static str = "underglow-memory";

    fn sample(&mut self, _: Option<Duration>) -> [MetricSample; 1] {
        [
            counters().map_or(MetricSample::UNAVAILABLE, |(used, total)| {
                usage(used, total)
            }),
        ]
    }
}

fn usage(used: u64, total: u64) -> MetricSample {
    if total == 0 || used > total {
        return MetricSample::UNAVAILABLE;
    }
    let total = u128::from(total);
    let bp = (u128::from(used) * 10_000 + total / 2) / total;
    MetricSample::ready(bp as u16).expect("validated RAM ratio")
}

#[cfg(not(target_os = "macos"))]
fn counters() -> Option<(u64, u64)> {
    // A failed refresh must not reuse the last successful set of counters.
    let mut system = sysinfo::System::new();
    system.refresh_memory_specifics(sysinfo::MemoryRefreshKind::nothing().with_ram());
    let total = system.total_memory();
    // Check before calling used_memory, which subtracts available on Linux.
    if total == 0 || system.available_memory() > total {
        return None;
    }
    Some((system.used_memory(), total))
}

#[cfg(target_os = "macos")]
fn counters() -> Option<(u64, u64)> {
    use std::mem::{MaybeUninit, size_of};
    use std::sync::OnceLock;
    // sysinfo 0.38 retains previous counters on a failed host_statistics64.
    // Read the same counters directly and keep one host right for process lifetime.
    static HOST: OnceLock<libc::mach_port_t> = OnceLock::new();
    let mut total = 0u64;
    let mut size = size_of::<u64>();
    let mut stats = MaybeUninit::<libc::vm_statistics64>::zeroed();
    let mut count = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: hw.memsize writes at most size bytes to total. The Mach count is
    // in integer_t units for the matching VM_INFO64 structure. Only read the
    // initialized fields after both calls return success and the expected sizes.
    let (vm, page_size) = unsafe {
        #[allow(deprecated)]
        let host = *HOST.get_or_init(|| libc::mach_host_self());
        if libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&raw mut total).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        ) != 0
            || size != size_of::<u64>()
            || libc::host_statistics64(
                host,
                libc::HOST_VM_INFO64,
                stats.as_mut_ptr().cast(),
                &mut count,
            ) != libc::KERN_SUCCESS
            || count != libc::HOST_VM_INFO64_COUNT
        {
            return None;
        }
        (stats.assume_init(), libc::sysconf(libc::_SC_PAGESIZE))
    };
    // Match sysinfo's macOS definition. Available pages overlap used pages.
    let used_pages = u64::from(vm.internal_page_count.checked_sub(vm.purgeable_count)?)
        + u64::from(vm.wire_count)
        + u64::from(vm.compressor_page_count);
    if page_size <= 0
        || (used_pages == 0 && vm.free_count == 0 && vm.active_count == 0 && vm.inactive_count == 0)
    {
        return None;
    }
    Some((used_pages.checked_mul(page_size as u64)?, total))
}

#[cfg(test)]
mod tests {
    use super::*;
    use underglow::meter::Health;

    #[test]
    fn ram_ratio_rounds_once_and_rejects_inconsistent_counters() {
        for (used, total, bp) in [
            (0, 1, 0),
            (1, 3, 3333),
            (2, 3, 6667),
            (1, 32, 313),
            (u64::MAX, u64::MAX, 10000),
        ] {
            assert_eq!(usage(used, total).value_bp(), Some(bp));
        }
        for (used, total) in [(0, 0), (12, 11)] {
            assert_eq!(usage(used, total).health(), Health::Unavailable);
        }
    }

    #[test]
    fn ram_needs_no_priming_or_cpu_worker() {
        use crate::ingress::SharedSources;
        use underglow::meter::MetricSet;
        let sources = SharedSources::default();
        let mut required = MetricSet::default();
        sources.metrics(required);
        assert!(!sources.memory.started());
        required.insert(Metric::MemoryUsage);
        let _ = sources.metrics(required);
        assert!(sources.memory.started());
        assert!(!sources.cpu.started());
        assert_eq!(Memory.sample(None)[0].health(), Health::Ready);
    }
}
