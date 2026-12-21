//! Installed WebView probe. Only constructed by --smoke-test dashboard in
//! isolated simulation. Test values never cross the engine boundary.
use std::sync::Mutex;
use std::time::Instant;
use underglow::control::SampleBatch;
use underglow::meter::{Health, UnavailableReason};
use underglow::setup::Metric;

pub enum SmokeTest {
    Off,
    Api,
    Live,
    Dashboard(Mutex<Probe>),
}

#[derive(Default)]
pub struct Probe {
    received: Option<Instant>,
    latencies: Vec<u128>,
}

impl SmokeTest {
    pub fn sample(&self, batch: &mut SampleBatch) -> Result<(), ()> {
        let Self::Dashboard(probe) = self else {
            return Ok(());
        };
        if !Metric::ALL.iter().all(|m| batch.samples.contains_key(m)) {
            return Ok(());
        }
        let mut probe = probe.lock().map_err(|_| ())?;
        // Keep the first receipt time if rendering falls behind the next poll.
        probe.received.get_or_insert_with(Instant::now);
        let n = probe.latencies.len();
        for (metric, reading) in &mut batch.samples {
            let value = match metric {
                Metric::CpuUsage => Some(5000),
                Metric::MemoryUsage => Some(6000),
                Metric::BatteryLevel => (n % 4 != 3).then_some(7500),
                Metric::BatteryCharging => [Some(10000), Some(0), None, None][n % 4],
            };
            reading.sequence = (n + 1).to_string();
            reading.age_ms = Some(0);
            reading.value_bp = value;
            reading.health = if value.is_some() {
                Health::Ready
            } else {
                Health::Unavailable
            };
            reading.reason = value.is_none().then_some(if n % 4 == 3 {
                UnavailableReason::NoBattery
            } else {
                UnavailableReason::MissingField
            });
        }
        Ok(())
    }
}

// Called after React commits the keyboard and the WebView has had a paint opportunity.
#[tauri::command]
pub fn smoke_presented(
    app: tauri::AppHandle,
    smoke: tauri::State<'_, SmokeTest>,
    mut keys: Vec<String>,
    charging: Option<u16>,
    level: Option<u16>,
) -> Result<(), ()> {
    if matches!(smoke.inner(), SmokeTest::Api) {
        if keys == ["passed"] {
            println!("Studio API builder passed");
            app.exit(0);
        } else {
            eprintln!("Studio API builder failed at {keys:?}");
            app.exit(1);
        }
        return Ok(());
    }
    let SmokeTest::Dashboard(probe) = smoke.inner() else {
        return Err(());
    };
    let mut probe = probe.lock().map_err(|_| ())?;
    let received = probe.received.take().ok_or(())?;
    let elapsed = received.elapsed().as_micros();
    let case = probe.latencies.len() % 4;
    let mut expected = vec![
        "f1", "f2", "f3", "f4", "f5", "f6", "1", "2", "3", "4", "5", "6",
    ];
    if case != 3 {
        expected.extend(["arrowup", "arrowleft", "arrowdown"]);
    }
    if case == 0 {
        expected.push("space");
    }
    keys.sort();
    expected.sort();
    if keys != expected
        || level != (case != 3).then_some(7500)
        || charging != [Some(10000), Some(0), None, None][case]
    {
        eprintln!("Wrong dashboard case {case}: {keys:?}, level {level:?}, charging {charging:?}");
        app.exit(1);
        return Err(());
    }
    probe.latencies.push(elapsed);
    if probe.latencies.len() == 20 {
        probe.latencies.sort_unstable();
        println!(
            "Studio smoke: 20 dashboard masks passed, p95 {} us, max {} us",
            probe.latencies[18], probe.latencies[19]
        );
        app.exit(0);
    }
    Ok(())
}
