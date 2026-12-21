//! Whole-machine CPU utilization over a real measurement interval.
use crate::monitor::Provider;
use std::time::Duration;
use underglow::meter::MetricSample;
use underglow::setup::Metric;

#[derive(Default)]
pub(crate) struct Cpu(sysinfo::System);

impl Provider for Cpu {
    const METRIC: Metric = Metric::CpuUsage;
    const THREAD: &'static str = "underglow-cpu";

    fn interval() -> Duration {
        Self::METRIC
            .provider()
            .poll_interval()
            .max(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL)
    }

    fn sample(&mut self, gap: Option<Duration>) -> [MetricSample; 1] {
        if !sysinfo::IS_SUPPORTED_SYSTEM {
            return [MetricSample::UNAVAILABLE];
        }
        self.0.refresh_cpu_usage();
        let percent = (!self.0.cpus().is_empty()).then(|| self.0.global_cpu_usage());
        [measure(gap, percent)]
    }
}

fn measure(gap: Option<Duration>, percent: Option<f32>) -> MetricSample {
    let Some(percent) = percent.filter(|value| (0.0..=100.0).contains(value)) else {
        return MetricSample::UNAVAILABLE;
    };
    if gap.is_none_or(|gap| gap >= Metric::CpuUsage.max_age()) {
        return MetricSample::WARMING;
    }
    MetricSample::ready((percent * 100.0).round() as u16).unwrap_or(MetricSample::UNAVAILABLE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Instant;
    use underglow::meter::Health;

    #[test]
    fn provider_needs_a_valid_interval_and_rejects_invalid_observations() {
        let read = |value| measure(Some(Duration::from_secs(1)), value);
        for gap in [None, Some(Duration::from_secs(3))] {
            assert_eq!(measure(gap, Some(99.0)).health(), Health::Warming);
        }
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
        assert!(!sources.cpu.started());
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
        assert!(sources.cpu.started());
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
