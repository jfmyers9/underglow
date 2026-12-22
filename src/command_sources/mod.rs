//! Private disk definitions, reviewed execution and cached preview readings.
//! Saving metadata never starts the runner.
mod live;
mod output;
mod readers;
mod runner;
mod scheduler;
pub(crate) mod store;
mod studio;

pub(crate) use studio::Studio;

pub(crate) const UNAVAILABLE: &str =
    "Review and approve the commands used by enabled meters, then resume in Studio.";

pub(crate) fn required(doc: &SetupDocument) -> bool {
    doc.required_fields(underglow::meter::FieldProvider::Command)
        .next()
        .is_some()
}

use crate::ownership::Error;
use crate::preview::{self, PreviewFormat};
use clap::{Args, ValueEnum};
use readers::Disk;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use underglow::layer_runtime::CompiledSetup;
use underglow::layout::KeyboardLayout;
use underglow::meter::{FieldBatch, FieldSample, FieldSignal, MetricSnapshot, Milli, NumericRange};
use underglow::render::RenderContext;
use underglow::setup::{Layer, Renderer, SetupDocument, Target};

#[derive(Debug, Args)]
pub struct Options {
    /// Run the fixed system df preset once.
    #[arg(long, required_unless_present = "fixture", conflicts_with = "fixture")]
    live: bool,
    /// Render recorded output without starting a process.
    #[arg(long, value_enum)]
    fixture: Option<Fixture>,
    #[arg(long, value_enum, default_value_t)]
    format: PreviewFormat,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum Fixture {
    MacosData,
    MacosRoot,
    LinuxRoot,
}

impl Fixture {
    fn mount(self) -> &'static str {
        match self {
            Self::MacosData => "/System/Volumes/Data",
            Self::MacosRoot | Self::LinuxRoot => "/",
        }
    }

    fn sample(self) -> Result<Disk, readers::ReadError> {
        let bytes: &[u8] = match self {
            Self::MacosData => include_bytes!("../../tests/fixtures/commands/macos-data.txt"),
            Self::MacosRoot => include_bytes!("../../tests/fixtures/commands/macos-root.txt"),
            Self::LinuxRoot => include_bytes!("../../tests/fixtures/commands/linux-root.txt"),
        };
        readers::disk(bytes, self.mount())
    }
}

const CONNECTION: &str = "disk";
const USED: &str = "used_percent";
const AVAILABLE: &str = "available_gib";

impl Disk {
    fn batch(&self) -> FieldBatch {
        FieldBatch {
            sequence: 1,
            age: Duration::ZERO,
            max_age: Duration::from_secs(60),
            fields: Arc::new(
                [
                    (USED.into(), self.used_percent),
                    (AVAILABLE.into(), self.available_gib),
                ]
                .into(),
            ),
        }
    }
}

fn meter() -> Result<(SetupDocument, FieldSignal), Error> {
    let signal = FieldSignal {
        provider: underglow::meter::FieldProvider::Command,
        id: "disk-used".into(),
        name: "Space used".into(),
        connection_id: CONNECTION.into(),
        field_id: USED.into(),
        unit: "%".into(),
        range: NumericRange::new(Milli::new(0)?, Milli::new(100_000)?)?,
    };
    let layer = Layer {
        id: "meter".into(),
        name: "Disk on F1–F12".into(),
        enabled: true,
        brightness: 255,
        opacity: 255,
        blend: Default::default(),
        activation: Default::default(),
        transition: Default::default(),
        show_when: None,
        variants: vec![],
        target: Target::Selection {
            keys: (1..=12).map(|n| format!("F{n}")).collect(),
            zones: vec![],
            groups: vec![],
        },
        renderer: Renderer::GradientMeter {
            signal_id: signal.id.clone(),
            colors: [[56, 151, 255], [250, 189, 62], [246, 79, 97]],
        },
    };
    let mut doc = SetupDocument {
        layer_groups: vec![],
        id: "disk-preview".into(),
        name: "Disk utilization".into(),
        schema_version: 1,
        revision: 0,
        signals: vec![],
        field_signals: vec![],
        layers: vec![layer],
        groups: Default::default(),
    };
    doc.schema_version = doc.minimum_schema_version();
    Ok((doc, signal))
}

pub fn run(options: Options, interrupted: Arc<AtomicBool>) -> Result<(), Error> {
    let disk = match (options.live, options.fixture) {
        (true, None) => runner::live(interrupted.clone()).map_err(|e| e.to_string())?,
        (false, Some(fixture)) => fixture.sample()?,
        _ => return Err("select --live or --fixture".into()),
    };
    let mount = options.fixture.map_or(runner::MOUNT, Fixture::mount);
    let (doc, signal) = meter()?;
    let mut runtime = CompiledSetup::compile_with_fields(&doc, &[signal])?;
    let info = preview::preview_device();
    let layout = KeyboardLayout::for_device(&info);
    runtime.validate_device(&info)?;
    let batch = disk.batch();
    runtime.set_readings(MetricSnapshot::default(), |provider, id| {
        (provider == underglow::meter::FieldProvider::Command && id == CONNECTION)
            .then(|| batch.clone())
    });
    let frame = runtime.render(
        &RenderContext {
            info: &info,
            layout: &layout,
            brightness: 255,
            palette: Default::default(),
            tick: 0,
            animation_seconds: 0.0,
        },
        Duration::ZERO,
    );
    let meter = runtime.meter_reading("meter").ok_or("missing disk meter")?;
    if interrupted.load(Ordering::Acquire) {
        return Err("disk read cancelled".into());
    }
    let over_range = meter
        .value_milli
        .is_some_and(|n| !(0..=100_000).contains(&n));
    if options.format == PreviewFormat::Json {
        let available = match disk.available_gib {
            FieldSample::Ready(n) => Some(n.get()),
            _ => None,
        };
        println!(
            "{}",
            serde_json::json!({
                "mount": mount, "live": options.live,
                "meter": meter, "outside_range": over_range, "available_gib_milli": available,
                "rows": underglow::render::MAX_ROWS, "columns": underglow::render::MAX_COLUMNS, "rgb": frame.as_bytes()
            })
        );
    } else {
        let usage = meter
            .value_milli
            .map_or_else(|| "unavailable".into(), |v| format!("{}% used", v / 1000));
        let note = if over_range {
            " (outside 0–100%)"
        } else {
            ""
        };
        let source = if options.live { "Live" } else { "Fixture" };
        let volume = if mount == "/" {
            "Root filesystem"
        } else {
            "Data volume"
        };
        eprintln!(
            "{source} · {volume} ({mount}) · {usage}{note} · {} of 12 function keys",
            meter.lit_count
        );
        preview::print_frames(&info, &layout, &[frame], options.format);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use underglow::meter::{Health, MetricSample};
    use underglow::render::{Color, Frame};
    use underglow::setup::{Metric, SignalDefinition, SignalSource};

    #[test]
    fn two_fields_share_a_batch_and_reveal_the_current_cpu_layer() {
        let (mut doc, used) = meter().unwrap();
        let available = FieldSignal {
            provider: underglow::meter::FieldProvider::Command,
            id: "free".into(),
            name: "Available".into(),
            connection_id: CONNECTION.into(),
            field_id: AVAILABLE.into(),
            unit: "GiB".into(),
            range: NumericRange::new(Milli::new(0).unwrap(), Milli::new(1_000_000).unwrap())
                .unwrap(),
        };
        let mut numbers = doc.layers[0].clone();
        numbers.id = "numbers".into();
        numbers.renderer = Renderer::GradientMeter {
            signal_id: available.id.clone(),
            colors: [[10, 20, 30]; 3],
        };
        numbers.target = Target::Selection {
            keys: "1234567890".chars().map(|c| c.to_string()).collect(),
            zones: vec![],
            groups: vec![],
        };
        doc.layers.push(numbers);
        doc.signals.push(SignalDefinition {
            id: "load".into(),
            name: "CPU".into(),
            source: SignalSource::System,
            metric: Metric::CpuUsage,
            min_bp: 0,
            max_bp: 10000,
        });
        let mut cpu = doc.layers[0].clone();
        cpu.id = "cpu".into();
        cpu.renderer = Renderer::GradientMeter {
            signal_id: "load".into(),
            colors: [[30, 40, 50]; 3],
        };
        doc.layers.insert(0, cpu);
        doc.schema_version = doc.minimum_schema_version();
        let mut runtime = CompiledSetup::compile_with_fields(&doc, &[used, available]).unwrap();
        let info = preview::preview_device();
        runtime.validate_device(&info).unwrap();
        let layout = KeyboardLayout::for_device(&info);
        let ctx = RenderContext {
            info: &info,
            layout: &layout,
            brightness: 255,
            palette: Default::default(),
            tick: 0,
            animation_seconds: 0.0,
        };
        let ramp = [
            [56, 151, 255],
            [90, 157, 220],
            [125, 164, 185],
            [162, 171, 149],
            [197, 178, 114],
            [232, 185, 79],
            [249, 179, 65],
            [248, 159, 71],
            [248, 139, 77],
            [247, 118, 84],
            [246, 98, 90],
            [246, 79, 97],
        ];
        let row = |fields: &str| {
            readers::disk(
                format!(
                    "Filesystem 1024-blocks Used Available Capacity Mounted on\ndev 1 1 {fields} /"
                )
                .as_bytes(),
                "/",
            )
            .unwrap()
        };
        for (disk, cpu_bp, usage, count, numbers) in [
            (
                Fixture::MacosData.sample().unwrap(),
                5000,
                Some(44_000),
                5,
                5,
            ),
            (Fixture::MacosRoot.sample().unwrap(), 2500, Some(3000), 0, 5),
            (row("- 105%"), 0, Some(105_000), 12, 0),
            (row("532000000 -"), 7500, None, 0, 5),
        ] {
            let mut calls = 0;
            runtime.set_readings(
                MetricSnapshot::single(Metric::CpuUsage, MetricSample::ready(cpu_bp).unwrap()),
                |provider, id| {
                    assert_eq!(provider, underglow::meter::FieldProvider::Command);
                    assert_eq!(id, CONNECTION);
                    calls += 1;
                    Some(disk.batch())
                },
            );
            assert_eq!(calls, 1);
            let frame = runtime.render(&ctx, Duration::ZERO);
            let meter = runtime.meter_reading("meter").unwrap();
            assert_eq!(meter.value_milli, usage);
            assert_eq!(meter.lit_count, count);
            assert_eq!(
                meter.health,
                if usage.is_some() {
                    Health::Ready
                } else {
                    Health::Unavailable
                }
            );
            assert_eq!(runtime.meter_reading("numbers").unwrap().lit_count, numbers);
            let mut expected = Frame::black();
            for i in 1..=usize::from(cpu_bp) * 12 / 10000 {
                expected.set(0, i, Color::new(30, 40, 50));
            }
            for (i, &[r, g, b]) in ramp.iter().take(count).enumerate() {
                expected.set(0, i + 1, Color::new(r, g, b));
            }
            for i in 1..=numbers {
                expected.set(1, i, Color::new(10, 20, 30));
            }
            assert_eq!(frame.as_bytes(), expected.as_bytes());
        }
    }
}
