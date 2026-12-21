use super::*;
use fields::Segment::{Index, Key};
use scheduler::Scheduler;
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt, symlink},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Instant, SystemTime},
};
use store::{Draft, Edit, Store};
use transport::ApiTransport;
use underglow::meter::{FieldSample, Milli};

const SERIES: &[u8] = include_bytes!("../../tests/fixtures/api-series.json");
pub(super) fn draft() -> Draft {
    serde_json::from_str(include_str!("../../examples/api-series.json")).unwrap()
}
fn series() -> Document {
    Document::parse(SERIES).unwrap()
}
fn ready(m: i64) -> FieldSample {
    FieldSample::Ready(Milli::new(m).unwrap())
}
fn select(path: serde_json::Value) -> Selection {
    Selection {
        path: serde_json::from_value(path).unwrap(),
        unit: None,
    }
}

#[test]
fn literal_paths_preserve_array_indices_numbers_and_unicode() {
    use serde_json::json;
    let doc=Document::parse(r#"{"a.b/~":[{},{"": {"0":{"雪":-0.0005}}}],"code":"private-canary","api_key":{"secret":987654},"token":123456,"other":1e999}"#.as_bytes()).unwrap();
    let s = select(json!([{"key":"a.b/~"},{"index":1},{"key":""},{"key":"0"},{"key":"雪"}]));
    assert_eq!(doc.sample(&s, false), ready(-1));
    let mut wrong = s.clone();
    wrong.path[3] = Index { index: 0 };
    assert!(matches!(
        doc.sample(&wrong, false),
        FieldSample::Unavailable(_)
    ));
    wrong.path[1] = Key { key: "1".into() };
    assert!(matches!(
        doc.sample(&wrong, false),
        FieldSample::Unavailable(_)
    ));
    let view = doc.preview().to_string();
    for secret in ["private-canary", "api_key", "secret", "987654", "123456"] {
        assert!(!view.contains(secret))
    }
    for path in [
        json!([{"key":"k","index":1}]),
        json!([{"index":-1}]),
        json!([{"wildcard":true}]),
    ] {
        assert!(serde_json::from_value::<Path>(path).is_err());
    }
    for body in ["null", "true", "false", "\"3.4\"", "1e999", "[]", "{}"] {
        assert!(matches!(
            Document::parse(body.as_bytes())
                .unwrap()
                .sample(&select(json!([])), false),
            FieldSample::Unavailable(_)
        ));
    }
}

#[test]
fn structural_budgets_and_ambiguous_input_fail_closed() {
    for body in [
        r#"{"x":1,"\u0078":2}"#,
        r#"[1,]"#,
        r#"{"x":-}"#,
        r#"["a" "b"]"#,
        "001",
        "true null",
        "[1 2]",
        "{",
        "1x",
        "",
    ] {
        assert!(Document::parse(body.as_bytes()).is_err(), "{body}");
    }
    assert!(Document::parse(&vec![b' '; BODY_LIMIT + 1]).is_err());
    assert!(Document::parse(format!("{}0{}", "[".repeat(17), "]".repeat(17)).as_bytes()).is_err());
    assert!(Document::parse(&serde_json::to_vec(&vec![0; 4096]).unwrap()).is_err());
    let view = Document::parse(&serde_json::to_vec(&vec![0; 4095]).unwrap())
        .unwrap()
        .preview();
    assert_eq!(view["truncated"], true);
    assert_eq!(view["nodes"].as_array().unwrap().len(), 100);
}

#[test]
fn weather_checks_source_clock_units_and_precipitation_period_independently() {
    let mut sample: serde_json::Value =
        serde_json::from_str(include_str!("../../tests/fixtures/open_meteo_current.json")).unwrap();
    let d: Draft = serde_json::from_str(include_str!("../../examples/api-weather.json")).unwrap();
    sample["utc_offset_seconds"] = 3600.into();
    sample["current"]["time"] = "1970-01-01T02:00".into();
    let parse = |v: &serde_json::Value| Document::parse(&serde_json::to_vec(v).unwrap()).unwrap();
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(3700);
    let doc = parse(&sample);
    let source = source_for(d);
    assert_eq!(
        doc.extract(&source, now).unwrap().ttl,
        Duration::from_secs(1700)
    );
    assert!(matches!(
        doc.extract(&source, now + Duration::from_secs(1700)),
        Err(Error::WeatherTime)
    ));
    sample["current_units"]["relative_humidity_2m"] = "other".into();
    sample["current"]["interval"] = 3600.into();
    let values = parse(&sample).extract(&source, now).unwrap().values;
    assert_eq!(values["0"], ready(4800));
    for id in ["1", "2"] {
        assert!(matches!(values[id], FieldSample::Unavailable(_)))
    }
    sample["current"]["time"] = "not-a-date".into();
    assert!(parse(&sample).extract(&source, now).is_err());
}

fn source_for(d: Draft) -> store::Source {
    serde_json::from_value(serde_json::json!({"connection_id":"demo","revision":1,"name":d.name,
        "operation_id":"demo","enabled":true,"approved_revision":1,"request":d.request,
        "fields":d.fields.iter().enumerate().map(|(i,f)|serde_json::json!({"selection":f,"field_id":i.to_string()})).collect::<Vec<_>>()})).unwrap()
}
#[test]
fn store_preserves_prior_bytes_on_conflicts_and_rejects_unsafe_files() {
    let dir = std::env::temp_dir().join(format!("ug-api-store-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let mut state = Store::load(&dir).unwrap();
    let mut stale = state.clone();
    let id = state.create(&dir, 0, draft(), &series()).unwrap();
    assert_eq!(state.create(&dir, 0, draft(), &series()).unwrap(), id);
    store::pace(&dir, "example.org", None, 100, None).unwrap();
    assert_eq!(
        store::pace(&dir, "example.org", None, 101, None),
        Err(Error::Cooldown(9))
    );
    store::pace(
        &dir,
        "example.org",
        None,
        102,
        Some(Duration::from_secs(300)),
    )
    .unwrap();
    assert_eq!(
        store::pace(&dir, "example.org", None, 200, None),
        Err(Error::Cooldown(202))
    );
    let file = dir.join("api-sources.json");
    let prior = fs::read(&file).unwrap();
    assert_eq!(
        stale.create(&dir, 0, draft(), &series()),
        Err(Error::Conflict)
    );
    assert_eq!(
        state.edit(&dir, &id, 1, Edit::Interval(59)),
        Err(Error::Destination)
    );
    assert_eq!(fs::read(&file).unwrap(), prior);
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(Store::load(&dir).is_err());
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    for bytes in [b"{}".to_vec(), vec![0; 256 * 1024 + 1], b"invalid".to_vec()] {
        fs::write(&file, &bytes).unwrap();
        assert!(state.edit(&dir, &id, 1, Edit::Disable).is_err());
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }
    fs::remove_file(&file).unwrap();
    symlink("missing", &file).unwrap();
    assert!(Store::load(&dir).is_err());
    fs::remove_dir_all(dir).unwrap();
}

// These clock-driven tests share the process-wide HTTP permits. Prevent
// unrelated scenarios from accidentally exercising worker saturation.
static SCHEDULER_TEST: Mutex<()> = Mutex::new(());

struct Fake {
    calls: AtomicUsize,
    failure: Mutex<Option<Error>>,
}
impl ApiTransport for Fake {
    fn fetch(&self, _: &Request, _: &AtomicBool) -> Result<Document> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        if let Some(e) = *self.failure.lock().unwrap() {
            Err(e)
        } else {
            Document::parse(br#"{"sensors":[{"speed.m/s":0},{"speed.m/s":-3.5005}],"units":{"speed":"m/s"},"x":1,"y":2,"z":3}"#)
        }
    }
}
fn fake() -> Arc<Fake> {
    Arc::new(Fake {
        calls: AtomicUsize::new(0),
        failure: Mutex::new(None),
    })
}
fn until(mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(2);
    while !done() {
        assert!(Instant::now() < end);
        std::thread::yield_now();
    }
}

#[test]
fn two_consumers_share_four_polls_per_hour_and_lose_demand_after_five_seconds() {
    let _serial = SCHEDULER_TEST.lock().unwrap();
    let start = Instant::now();
    let f = fake();
    let mut definition = draft();
    for name in ["x", "y", "z"] {
        definition
            .fields
            .push(select(serde_json::json!([{"key":name}])));
    }
    let mut source = source_for(definition);
    source.request.interval_seconds = 900;
    let mut scheduler = Scheduler::new(f.clone(), start);
    scheduler.configure(&source, start);
    scheduler.tick(start);
    assert_eq!(f.calls.load(Ordering::Relaxed), 0);
    for frame in 0..(3600 * 60) {
        let now = start + Duration::from_millis(frame * 1000 / 60);
        scheduler.read("demo", now);
        scheduler.read("demo", now);
        scheduler.tick(now);
        if frame % (900 * 60) == 0 {
            until(|| {
                scheduler.tick(now);
                scheduler.read("demo", now).is_some_and(|b| {
                    b.sequence == frame / (900 * 60) + 1
                        && b.fields["0"] == ready(-3501)
                        && b.fields["1"] == ready(1000)
                        && b.fields["2"] == ready(2000)
                        && b.fields["3"] == ready(3000)
                })
            });
        }
    }
    for t in 3605..=4500 {
        scheduler.tick(start + Duration::from_secs(t));
    }
    assert_eq!(f.calls.load(Ordering::Relaxed), 4);
}

#[test]
fn backoff_keeps_valid_data_and_blocked_sources_stop() {
    let _serial = SCHEDULER_TEST.lock().unwrap();
    let f = fake();
    let mut s = Scheduler::new(f.clone(), Instant::now());
    let start = Instant::now();
    s.configure(&source_for(draft()), start);
    for second in 0..=400 {
        let now = start + Duration::from_secs(second);
        if second == 60 {
            *f.failure.lock().unwrap() = Some(Error::Http(429, Some(Duration::from_secs(150))))
        }
        if second == 210 {
            *f.failure.lock().unwrap() = Some(Error::Http(401, None))
        }
        s.read("demo", now);
        s.tick(now);
        if [0, 60, 210].contains(&second) {
            until(|| {
                s.tick(now);
                if second == 0 {
                    s.read("demo", now).is_some()
                } else {
                    s.error("demo") == *f.failure.lock().unwrap()
                }
            });
        }
        assert_eq!(s.read("demo", now).is_some(), second < 120);
        match second {
            0 => assert_eq!(s.next_run_ms("demo", now), Some(60_000)),
            60 => assert_eq!(s.next_run_ms("demo", now), Some(150_000)),
            209 => assert_eq!(s.next_run_ms("demo", now), Some(1000)),
            210 => assert_eq!(s.next_run_ms("demo", now), None),
            _ => {}
        }
        if second == 209 {
            assert_eq!(f.calls.load(Ordering::Relaxed), 2)
        }
    }
    assert_eq!(f.calls.load(Ordering::Relaxed), 3);
}

#[test]
fn disabling_during_a_slow_request_drops_its_receiver_without_waiting() {
    let _serial = SCHEDULER_TEST.lock().unwrap();
    use std::sync::mpsc;
    struct Slow(mpsc::Sender<()>, Mutex<mpsc::Receiver<()>>);
    impl ApiTransport for Slow {
        fn fetch(&self, _: &Request, cancel: &AtomicBool) -> Result<Document> {
            self.0.send(()).unwrap();
            self.1
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(3))
                .unwrap();
            assert!(cancel.load(Ordering::Acquire));
            self.0.send(()).unwrap();
            Document::parse(br#"{"sensors":[{"speed.m/s":0},{"speed.m/s":-3.5005}],"units":{"speed":"m/s"},"x":1,"y":2,"z":3}"#)
        }
    }
    let (send, recv) = mpsc::channel();
    let (finish, wait) = mpsc::channel();
    let now = Instant::now();
    let mut s = Scheduler::new(Arc::new(Slow(send, Mutex::new(wait))), now);
    let mut source = source_for(draft());
    s.configure(&source, now);
    s.read("demo", now);
    s.tick(now);
    recv.recv_timeout(Duration::from_secs(2)).unwrap();
    source.enabled = false;
    s.configure(&source, now);
    finish.send(()).unwrap();
    recv.recv_timeout(Duration::from_secs(2)).unwrap();
    s.tick(now);
    assert!(s.read("demo", now).is_none());
}

#[test]
fn test_once_is_inert_before_consent_and_cannot_start_automatic_retries() {
    let _serial = SCHEDULER_TEST.lock().unwrap();
    let f = fake();
    *f.failure.lock().unwrap() = Some(Error::Offline);
    let stop = AtomicBool::new(true);
    assert!(matches!(
        scheduler::once(f.clone(), draft().request, &stop),
        Err(Error::Cancelled)
    ));
    assert_eq!(f.calls.load(Ordering::Relaxed), 0);
    stop.store(false, Ordering::Release);
    assert!(matches!(
        scheduler::once(f.clone(), draft().request, &stop),
        Err(Error::Offline)
    ));
    assert_eq!(f.calls.load(Ordering::Relaxed), 1);
}

#[test]
fn connections_poll_independently_and_refresh_once_after_wake() {
    let _serial = SCHEDULER_TEST.lock().unwrap();
    let start = Instant::now();
    let f = fake();
    let mut scheduler = Scheduler::new(f.clone(), start);
    let mut source = source_for(draft());
    scheduler.configure(&source, start);
    source.connection_id = "other".into();
    source.request.interval_seconds = 900;
    scheduler.configure(&source, start);
    for second in 0..=60 {
        let now = start + Duration::from_secs(second);
        scheduler.read("demo", now);
        scheduler.read("other", now);
        scheduler.tick(now);
        if second == 0 || second == 60 {
            until(|| {
                scheduler.tick(now);
                scheduler.sequence("demo") == 1 + second / 60 && scheduler.sequence("other") == 1
            });
        }
    }
    assert_eq!(f.calls.load(Ordering::Relaxed), 3);
    // A suspended client resumes before the first post-wake scheduler tick.
    let wake = start + Duration::from_secs(7200);
    assert!(scheduler.read("demo", wake).is_none());
    scheduler.tick(wake);
    until(|| {
        scheduler.tick(wake);
        scheduler.sequence("demo") == 3
    });
    assert!(scheduler.peek("other", wake).is_none());
    assert_eq!(f.calls.load(Ordering::Relaxed), 4);
}

#[test]
fn transient_errors_recover_but_permanent_failures_clear_and_block() {
    let _serial = SCHEDULER_TEST.lock().unwrap();
    for failure in [
        Error::Offline,
        Error::Timeout,
        Error::Http(503, None),
        Error::Http(403, None),
        Error::Http(404, None),
        Error::Json,
        Error::WeatherTime,
    ] {
        let start = Instant::now();
        let f = fake();
        let mut scheduler = Scheduler::new(f.clone(), start);
        scheduler.configure(&source_for(draft()), start);
        let transient = matches!(
            failure,
            Error::Offline | Error::Timeout | Error::Http(503, _)
        );
        for second in 0..=140 {
            let now = start + Duration::from_secs(second);
            if second == 60 {
                *f.failure.lock().unwrap() = Some(failure);
            }
            scheduler.read("demo", now);
            scheduler.tick(now);
            if second == 0 {
                until(|| {
                    scheduler.tick(now);
                    scheduler.sequence("demo") == 1
                });
            } else if second == 60 {
                until(|| {
                    scheduler.tick(now);
                    scheduler.error("demo") == Some(failure)
                });
                assert_eq!(scheduler.peek("demo", now).is_some(), transient);
                *f.failure.lock().unwrap() = None;
            } else if scheduler.in_flight("demo") {
                until(|| {
                    scheduler.tick(now);
                    !scheduler.in_flight("demo")
                });
            }
        }
        let recovered = transient || failure == Error::WeatherTime;
        assert_eq!(
            f.calls.load(Ordering::Relaxed),
            if recovered { 3 } else { 2 }
        );
        assert_eq!(scheduler.error("demo").is_none(), recovered);
    }
}

#[test]
fn weather_status_counts_down_without_extending_hardware_demand() {
    let _serial = SCHEDULER_TEST.lock().unwrap();
    let f = fake();
    *f.failure.lock().unwrap() = Some(Error::Cooldown(120));
    let start = Instant::now();
    let mut s = Scheduler::new(f.clone(), start);
    let source =
        source_for(serde_json::from_str(include_str!("../../examples/api-weather.json")).unwrap());
    s.configure(&source, start);
    assert!(s.weather_wait("demo", start).is_none());
    s.read("demo", start);
    until(|| {
        s.tick(start);
        s.error("demo").is_some()
    });
    for second in 0..=5 {
        let now = start + Duration::from_secs(second);
        s.tick(now);
        let delay = s.weather_wait("demo", now).and_then(|w| w.next_run_ms);
        assert_eq!(delay, (second < 5).then_some((120 - second) * 1000));
    }
    assert_eq!(f.calls.load(Ordering::Relaxed), 1);
}

#[test]
fn wash_and_meter_clients_share_one_schedule_during_palette_edits() {
    use underglow::{
        layer_runtime::CompiledSetup,
        setup::{Renderer, SetupDocument},
    };
    struct Recorded(AtomicUsize);
    impl ApiTransport for Recorded {
        fn fetch(&self, request: &Request, _: &AtomicBool) -> Result<Document> {
            self.0.fetch_add(1, Ordering::Relaxed);
            studio::fixture(request)
        }
        fn publication(
            &self,
            source: &store::Source,
            cancel: &AtomicBool,
        ) -> Result<fields::Publication> {
            let mut doc = self.fetch(&source.request, cancel)?;
            if let Document::Object(root) = &mut doc {
                root.insert("utc_offset_seconds".into(), Document::parse(b"0")?);
                if let Some(Document::Object(current)) = root.get_mut("current") {
                    current.insert("time".into(), Document::Text("1970-01-01T00:00".into()));
                }
            }
            doc.extract(source, SystemTime::UNIX_EPOCH)
        }
    }

    let _serial = SCHEDULER_TEST.lock().unwrap();
    let mut source =
        source_for(serde_json::from_str(include_str!("../../examples/api-weather.json")).unwrap());
    source.request.interval_seconds = 60;
    let mut doc: SetupDocument =
        serde_json::from_str(include_str!("../../examples/temperature-wash.json")).unwrap();
    doc.field_signals[0].connection_id = source.connection_id.clone();
    doc.field_signals[0].field_id = "0".into();
    let mut cpu: SetupDocument =
        serde_json::from_str(include_str!("../../examples/cpu-meter.json")).unwrap();
    let mut meter = cpu.layers.remove(0);
    let Renderer::GradientMeter { signal_id, .. } = &mut meter.renderer else {
        unreachable!()
    };
    *signal_id = "temperature".into();
    doc.layers.push(meter);

    for fps in [30, 60] {
        let transport = Arc::new(Recorded(AtomicUsize::new(0)));
        let start = Instant::now();
        let mut scheduler = Scheduler::new(transport.clone(), start);
        let mut runtime = CompiledSetup::compile(&doc).unwrap();
        for frame in 0..600 * fps {
            let now = start + Duration::from_millis(frame * 1000 / fps);
            if frame % (5 * fps) == 0 {
                let Renderer::GradientMeter { colors, .. } = &mut doc.layers[1].renderer else {
                    unreachable!()
                };
                colors.reverse();
                runtime = CompiledSetup::compile(&doc).unwrap();
            }
            scheduler.configure(&source, now);
            for _ in 0..2 {
                scheduler.read("demo", now);
            }
            scheduler.tick(now);
            if frame % (60 * fps) == 0 {
                until(|| {
                    scheduler.tick(now);
                    scheduler.sequence("demo") == 1 + frame / (60 * fps)
                });
            }
            let mut reads = 0;
            runtime.set_readings(Default::default(), |_, id| {
                reads += 1;
                let batch = scheduler.peek(id, now)?;
                assert_eq!(batch.fields.len(), 3);
                Some(batch)
            });
            assert_eq!(reads, 1);
            assert_eq!(
                runtime.meter_reading("meter").unwrap().value_milli,
                Some(4800)
            );
            assert!(runtime.selected_appearance("weather-base").is_some());
        }
        assert_eq!(transport.0.load(Ordering::Relaxed), 10);
    }
}
