//! Development-only, hardware-free entry point. No API control operations or
//! WebView networking are advertised until Studio has source revision guards.
use super::{
    scheduler::Scheduler,
    store::{Draft, Edit, Store},
    transport::{ApiTransport, Https},
    *,
};
use crate::ownership::Error as AppError;
use crate::preview::{self, PreviewFormat};
use clap::{Args, Subcommand};
use std::{
    fs::File,
    io::Read,
    path::{Path as FsPath, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

/// Replay only the bundled observation. Use the weather field and unit checks
/// directly, without making a historical recording eligible for live polling.
pub fn preview_color_scale(
    format: PreviewFormat,
    brightness: u8,
) -> std::result::Result<(), AppError> {
    use fields::Segment::Key;
    use underglow::{
        layer_runtime::CompiledSetup,
        layout::KeyboardLayout,
        meter::{FieldProvider, FieldSample, ReadingSample},
        render::RenderContext,
        setup::SetupDocument,
    };

    let draft: Draft = serde_json::from_str(include_str!("../../examples/api-weather.json"))?;
    draft.validate()?;
    let selection = draft
        .fields
        .iter()
        .find(|field| {
            matches!(field.path.as_slice(), [Key { key: group }, Key { key: name }]
            if group == "current" && name == "temperature_2m")
        })
        .ok_or(Error::Definition)?;
    let label = &selection.unit.as_ref().ok_or(Error::Definition)?.expected;
    let doc: SetupDocument =
        serde_json::from_str(include_str!("../../examples/temperature-wash.json"))?;
    let signal = doc
        .required_fields(FieldProvider::Api)
        .find(|s| s.id == "temperature" && s.unit == *label)
        .ok_or(Error::Definition)?;
    let observation = studio::fixture(&draft.request)?;
    let sample = observation.sample(selection, true);
    let FieldSample::Ready(value) = sample else {
        return Err("recorded temperature missing or incompatible".into());
    };
    let info = preview::preview_device();
    let layout = KeyboardLayout::for_device(&info);
    let mut runtime = CompiledSetup::compile(&doc)?;
    runtime.validate_device(&info)?;
    runtime.set_preview_readings(|id| (id == signal.id).then_some(ReadingSample::Field(sample)));
    let frame = runtime.render(
        &RenderContext {
            info: &info,
            layout: &layout,
            brightness,
            palette: Default::default(),
            tick: 0,
            animation_seconds: 0.0,
        },
        Duration::ZERO,
    );
    let sign = if value.get() < 0 { "-" } else { "" };
    let magnitude = value.get().unsigned_abs();
    let decimal = format!("{sign}{}.{:03}", magnitude / 1000, magnitude % 1000);
    let temperature = decimal.trim_end_matches('0').trim_end_matches('.');
    eprintln!("Recorded Berlin temperature · {temperature} {label} · Open-Meteo");
    preview::print_frames(&info, &layout, &[frame], format);
    Ok(())
}

#[derive(Args, Debug)]
pub struct Options {
    /// Existing private (0700) development directory.
    #[arg(long)]
    state_dir: PathBuf,
    /// Replace transport with a local JSON response. No network access.
    #[arg(long)]
    fixture: Option<PathBuf>,
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand, Debug)]
enum Action {
    /// Only show source identities, revisions, hosts and update settings.
    List,
    /// Validate a local draft without sending it.
    Review {
        draft: PathBuf,
    },
    /// Send one GET. Optionally save the checked selections, disabled.
    Test {
        draft: PathBuf,
        #[arg(long)]
        send_to: String,
        #[arg(long)]
        save_at: Option<u64>,
    },
    /// Approve this exact revision and origin.
    Enable {
        id: String,
        revision: u64,
        #[arg(long)]
        host: String,
    },
    Disable {
        id: String,
        revision: u64,
    },
    Rename {
        id: String,
        revision: u64,
        name: String,
    },
    Interval {
        id: String,
        revision: u64,
        seconds: u64,
    },
    /// Renew one lease for a bounded period. An optional v4 setup reports meter counts.
    Watch {
        id: String,
        #[arg(long)]
        host: String,
        #[arg(long,default_value_t=15,value_parser=clap::value_parser!(u64).range(1..=86400))]
        seconds: u64,
        #[arg(long)]
        setup: Option<PathBuf>,
    },
}

struct Fixture(Vec<u8>);
impl ApiTransport for Fixture {
    fn fetch(&self, _: &Request, _: &AtomicBool) -> Result<Document> {
        Document::parse(&self.0)
    }
}
fn read(path: &FsPath, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    File::open(path)
        .and_then(|f| f.take(limit as u64 + 1).read_to_end(&mut bytes))
        .map_err(|_| Error::Definition)?;
    if bytes.len() > limit {
        return Err(Error::Definition);
    }
    Ok(bytes)
}
fn draft(path: &FsPath) -> Result<Draft> {
    let mut d: Draft =
        serde_json::from_slice(&read(path, 256 * 1024)?).map_err(|_| Error::Definition)?;
    let url = d.request.url()?;
    d.request.endpoint = url[..url::Position::AfterPath].into();
    d.validate()?;
    Ok(d)
}
fn summary(store: &Store) {
    let sources: Vec<_> = store
        .sources
        .iter()
        .map(|s| {
            serde_json::json!({
                "name": s.name,
                "host": s.request.host().ok(),
                "connection_id": s.connection_id,
                "revision": s.revision,
                "interval_seconds": s.request.interval_seconds,
                "enabled": s.approved(),
                "field_ids": s.fields.iter().map(|f| &f.field_id).collect::<Vec<_>>(),
            })
        })
        .collect();
    println!(
        "{}",
        serde_json::json!({"store_revision":store.revision,"sources":sources})
    );
}
pub fn run(opts: Options, stop: &AtomicBool) -> std::result::Result<(), AppError> {
    use Action::*;
    let dir = &opts.state_dir;
    let mut store = Store::load(dir)?;
    let transport: Arc<dyn ApiTransport> = match opts.fixture {
        Some(path) => Arc::new(Fixture(read(&path, BODY_LIMIT)?)),
        None => Arc::new(Https {
            dir: dir.clone(),
            live: None,
        }),
    };
    match opts.action {
        List => {}
        Review { draft: path } => {
            let d = draft(&path)?;
            println!(
                "{} ({} fields, every {} seconds)",
                d.request.host()?,
                d.fields.len(),
                d.request.interval_seconds
            );
            return Ok(());
        }
        Test {
            draft: path,
            send_to,
            save_at,
        } => {
            let d = draft(&path)?;
            if send_to != d.request.host()? {
                return Err(Error::Destination.into());
            }
            if save_at.is_some() && store.prior_create(&d)?.is_some() {
                summary(&store);
                return Ok(());
            }
            if save_at.is_some_and(|v| v != store.revision || d.fields.is_empty()) {
                return Err(Error::Conflict.into());
            }
            let response = scheduler::once(transport, d.request.clone(), stop)?;
            println!("{}", response.preview());
            if let Some(rev) = save_at {
                store.create(dir, rev, d, &response)?;
            } else {
                return Ok(());
            }
        }
        Enable { id, revision, host } => store.edit(dir, &id, revision, Edit::Enable { host })?,
        Disable { id, revision } => store.edit(dir, &id, revision, Edit::Disable)?,
        Rename { id, revision, name } => store.edit(dir, &id, revision, Edit::Rename(name))?,
        Interval {
            id,
            revision,
            seconds,
        } => store.edit(dir, &id, revision, Edit::Interval(seconds))?,
        Watch {
            id,
            host,
            seconds,
            setup,
        } => {
            let source = store.get(&id)?;
            if !source.approved() || source.request.host()? != host {
                return Err(Error::Disabled.into());
            }
            let compiled = setup
                .map(|path| -> Result<_> {
                    let doc: underglow::setup::SetupDocument =
                        serde_json::from_slice(&read(&path, 256 * 1024)?)
                            .map_err(|_| Error::Definition)?;
                    let runtime = underglow::layer_runtime::CompiledSetup::compile(&doc)
                        .map_err(|_| Error::Definition)?;
                    Ok((doc, runtime))
                })
                .transpose()?;
            let now = Instant::now();
            let mut scheduler = Scheduler::new(transport, now);
            scheduler.configure(source, now);
            let scheduler = Arc::new(Mutex::new(scheduler));
            let mut shared = crate::ingress::SharedSources::default();
            let reader = scheduler.clone();
            shared.api_reader = Some(Arc::new(move |key| {
                reader.try_lock().ok()?.read(key, Instant::now())
            }));
            let mut compiled = compiled;
            let mut last = None;
            let mut check = now;
            while now.elapsed() < Duration::from_secs(seconds) && !stop.load(Ordering::Acquire) {
                let tick = Instant::now();
                // The harness is an independent process. Re-read approvals
                // outside the renderer and stop on any revision change.
                if tick >= check {
                    let current = Store::load(dir)?;
                    if current.get(&id)? != source {
                        return Err(Error::Conflict.into());
                    }
                    check = tick + Duration::from_millis(250);
                }
                let stamp = if let Some((_, runtime)) = &mut compiled {
                    shared.apply_readings(runtime, shared.metrics(runtime.requirements().metrics));
                    runtime
                        .field_publication(underglow::meter::FieldProvider::Api, &id)
                        .map(|(seq, _)| seq)
                } else {
                    shared.api_reader.as_ref().unwrap()(&id).map(|b| b.sequence)
                };
                let error = {
                    let mut guard = scheduler.lock().map_err(|_| Error::Offline)?;
                    guard.tick(tick);
                    guard.error(&id)
                };
                if last != Some((stamp, error)) {
                    if let Some(e) = error {
                        eprintln!("{e}");
                    }
                    let counts: Vec<_> = compiled
                        .iter()
                        .flat_map(|(doc, rt)| {
                            doc.layers
                                .iter()
                                .filter(|l| l.enabled)
                                .filter_map(|l| rt.meter_reading(&l.id).map(|m| m.lit_count))
                        })
                        .collect();
                    println!(
                        "{}",
                        serde_json::json!({"sequence":stamp,"lit_counts":counts})
                    );
                    last = Some((stamp, error));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            if let Some((None, error)) = last
                && !stop.load(Ordering::Acquire)
            {
                return Err(error.unwrap_or(Error::Timeout).into());
            }
            return Ok(());
        }
    }
    summary(&store);
    Ok(())
}
