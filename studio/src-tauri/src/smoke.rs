//! Installed WebView probes for isolated simulation and fixture packages.
use std::sync::Mutex;
use std::time::Instant;
use underglow::control::SampleBatch;
use underglow::meter::{Health, UnavailableReason};
use underglow::setup::Metric;

pub enum SmokeTest {
    Off,
    Api,
    Scale,
    Wash,
    DashboardFlow,
    Command(Mutex<Probe>),
    Live,
    Dashboard(Mutex<Probe>),
    Weather(Mutex<Probe>),
}

#[derive(Default)]
pub struct Probe {
    received: Option<Instant>,
    latencies: Vec<u128>,
}

// Values in thousandths, followed by independent expected row lengths.
const WEATHER: [([Option<i64>; 3], [usize; 3]); 6] = [
    ([Some(4800), Some(95000), Some(0)], [4, 9, 0]),
    ([Some(-12000), Some(0), Some(499)], [0, 0, 0]),
    ([Some(0), Some(50000), Some(500)], [3, 5, 1]),
    ([Some(10000), Some(99999), Some(1999)], [6, 9, 3]),
    ([Some(30000), Some(100000), Some(2000)], [12, 10, 4]),
    ([Some(10000), None, Some(1000)], [6, 0, 2]),
];

// The last case restores the recorded disk value for interactive steps.
const DISK: [(i64, usize); 10] = [
    (8333, 0),
    (8334, 1),
    (50000, 6),
    (0, 0),
    (90000, 10),
    (99999, 11),
    (100000, 12),
    (101000, 12),
    (3000, 0),
    (44000, 5),
];

impl SmokeTest {
    pub fn disk_frame(&self, value: Option<i64>) -> bool {
        let Self::Command(probe) = self else {
            return false;
        };
        let Ok(probe) = probe.lock() else {
            return false;
        };
        probe.received.is_some() && value == Some(DISK[probe.latencies.len() % DISK.len()].0)
    }

    pub fn sample(&self, batch: &mut SampleBatch) -> Result<(), ()> {
        if let Self::Command(probe) = self
            && let [field] = batch.fields.as_mut_slice()
            && field.provider == Some(underglow::meter::FieldProvider::Command)
            && field.health == Health::Ready
            && field.value_milli == Some(44000)
        {
            let mut probe = probe.lock().map_err(|_| ())?;
            let n = probe.latencies.len();
            if n < 20 {
                probe.received.get_or_insert_with(Instant::now);
                field.value_milli = Some(DISK[n % DISK.len()].0);
                field.sequence = (n + 1).to_string();
            }
            return Ok(());
        }
        if let Self::Weather(probe) = self {
            if batch.fields.len() != 3 || batch.fields.iter().any(|f| f.health != Health::Ready) {
                return Ok(());
            }
            // Start from a real shared fixture publication after engine restart.
            let first = &batch.fields[0];
            if batch.fields.iter().any(|f| {
                f.sequence != first.sequence
                    || f.age_ms != first.age_ms
                    || f.key.connection_id != first.key.connection_id
            }) {
                return Err(());
            }
            let mut probe = probe.lock().map_err(|_| ())?;
            probe.received.get_or_insert_with(Instant::now);
            let n = probe.latencies.len();
            for field in &mut batch.fields {
                let i = WEATHER[0]
                    .0
                    .iter()
                    .position(|v| *v == field.value_milli)
                    .ok_or(())?;
                field.value_milli = WEATHER[n % WEATHER.len()].0[i];
                field.sequence = (n + 1).to_string();
                if field.value_milli.is_none() {
                    field.health = Health::Unavailable;
                    field.reason = Some("field".into());
                }
            }
            return Ok(());
        }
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
    window: tauri::WebviewWindow,
    smoke: tauri::State<'_, SmokeTest>,
    mut keys: Vec<String>,
    charging: Option<u16>,
    level: Option<u16>,
) -> Result<(), ()> {
    if matches!(smoke.inner(), SmokeTest::DashboardFlow) && keys == ["before-resume"] {
        let log = std::env::var_os("UNDERGLOW_TEST_RGB_LOG").ok_or(())?;
        return match std::path::Path::new(&log).try_exists() {
            Ok(false) => Ok(()),
            _ => {
                eprintln!("Dashboard flow accessed the RGB SDK before Resume");
                Err(())
            }
        };
    }
    if let SmokeTest::Command(probe) = smoke.inner() {
        let mut probe = probe.lock().map_err(|_| ())?;
        if let Some(start) = probe.received.take() {
            let n = DISK[probe.latencies.len() % DISK.len()].1;
            let mut expected: Vec<_> = (1..=n).map(|i| format!("f{i}")).collect();
            expected.sort();
            keys.sort();
            if keys != expected {
                eprintln!("Wrong disk mask, expected {expected:?}, got {keys:?}");
                app.exit(1);
                return Err(());
            }
            probe.latencies.push(start.elapsed().as_micros());
            if probe.latencies.len() == 20 {
                probe.latencies.sort_unstable();
                println!(
                    "Studio smoke: 20 disk masks passed, p95 {} us, max {} us",
                    probe.latencies[18], probe.latencies[19]
                );
                window
                    .eval("window.diskMasksPassed = true")
                    .map_err(|_| ())?;
            }
            return Ok(());
        }
    }
    let flow = match smoke.inner() {
        SmokeTest::Wash => Some("Studio temperature wash"),
        SmokeTest::Scale => Some("Studio color scale editor"),
        SmokeTest::Api => Some("Studio API builder"),
        SmokeTest::Command(_) => Some("Studio command builder"),
        SmokeTest::DashboardFlow => Some("Studio dashboard flow"),
        _ => None,
    };
    if let Some(flow) = flow {
        if keys == ["passed"] {
            println!("{flow} passed");
            app.exit(0);
        } else {
            eprintln!("{flow} failed at {keys:?}");
            app.exit(1);
        }
        return Ok(());
    }
    if let SmokeTest::Weather(probe) = smoke.inner() {
        let mut probe = probe.lock().map_err(|_| ())?;
        let elapsed = probe.received.take().ok_or(())?.elapsed().as_micros();
        let case = probe.latencies.len() % WEATHER.len();
        let [functions, numbers, arrows] = WEATHER[case].1;
        let mut expected: Vec<_> = (1..=functions).map(|i| format!("f{i}")).collect();
        expected.extend("1234567890".chars().take(numbers).map(|c| c.to_string()));
        expected.extend(
            ["arrowup", "arrowleft", "arrowdown", "arrowright"]
                .into_iter()
                .take(arrows)
                .map(str::to_owned),
        );
        keys.sort();
        expected.sort();
        if keys != expected {
            eprintln!("Wrong weather case {case}: {keys:?}");
            app.exit(1);
            return Err(());
        }
        probe.latencies.push(elapsed);
        if probe.latencies.len() == 24 {
            probe.latencies.sort_unstable();
            println!(
                "Studio smoke: 24 weather masks passed, p95 {} us, max {} us",
                probe.latencies[22], probe.latencies[23]
            );
            app.exit(0);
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
