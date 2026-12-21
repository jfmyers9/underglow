//! Offline Berlin sample from Open-Meteo (see docs/studio-testing.md).
use serde_json::value::RawValue;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use underglow::meter::{FieldBatch, FieldSample, FieldSignal, Milli, NumericRange};
use underglow::render::{Color, Frame};
use underglow::setup::{Renderer, SetupDocument, Target};

pub const IDS: [&str; 3] = ["temperature", "humidity", "rain"];
const FIELDS: [&str; 3] = ["temperature_2m", "relative_humidity_2m", "precipitation"];
const UNITS: [&str; 3] = ["°C", "%", "mm"];

pub fn mixed() -> (SetupDocument, Vec<FieldSignal>) {
    let mut doc = super::document();
    doc.signals.truncate(1);
    doc.schema_version = doc.minimum_schema_version();
    let mut cpu = doc.layers[1].clone();
    cpu.id = "cpu".into();
    cpu.target = Target::Selection {
        keys: ["A", "S", "D", "F"].map(String::from).into(),
        zones: vec![],
        groups: vec![],
    };
    cpu.renderer = Renderer::GradientMeter {
        signal_id: "load".into(),
        colors: [[240, 180, 90]; 3],
    };
    let mut signals = Vec::new();
    for (i, (min, max)) in [(-10000, 30000), (0, 100000), (0, 2000)]
        .into_iter()
        .enumerate()
    {
        let layer = &mut doc.layers[i + 1];
        layer.id = IDS[i].into();
        let Renderer::GradientMeter { signal_id, .. } = &mut layer.renderer else {
            unreachable!()
        };
        *signal_id = layer.id.clone();
        signals.push(FieldSignal {
            provider: underglow::meter::FieldProvider::Api,
            id: layer.id.clone(),
            name: layer.id.clone(),
            connection_id: "berlin".into(),
            field_id: FIELDS[i].into(),
            unit: UNITS[i].into(),
            range: NumericRange::new(Milli::new(min).unwrap(), Milli::new(max).unwrap()).unwrap(),
        });
    }
    doc.layers.push(cpu);
    (doc, signals)
}

fn recorded() -> [i64; 3] {
    #[derive(serde::Deserialize)]
    struct Response<'a> {
        #[serde(borrow)]
        current: BTreeMap<&'a str, &'a RawValue>,
        current_units: BTreeMap<&'a str, &'a str>,
    }
    let data: Response = serde_json::from_str(include_str!("open_meteo_current.json")).unwrap();
    let values = std::array::from_fn(|i| {
        assert_eq!(data.current_units[FIELDS[i]], UNITS[i]);
        Milli::parse_json(data.current[FIELDS[i]].get())
            .unwrap()
            .value
            .get()
    });
    assert_eq!(values, [4800, 95000, 0]);
    values
}

pub struct Provider {
    pub batch: FieldBatch,
    reads: AtomicUsize,
}

impl Provider {
    pub fn new(values: [i64; 3]) -> Self {
        let fields = FIELDS
            .into_iter()
            .zip(values)
            .map(|(id, value)| (id.into(), FieldSample::Ready(Milli::new(value).unwrap())))
            .collect::<BTreeMap<_, _>>();
        Self {
            batch: FieldBatch {
                sequence: 1,
                age: Duration::ZERO,
                max_age: Duration::from_secs(900),
                fields: fields.into(),
            },
            reads: AtomicUsize::new(0),
        }
    }

    pub fn read(&self, id: &str) -> Option<FieldBatch> {
        assert_eq!(id, "berlin");
        self.reads.fetch_add(1, Ordering::Relaxed);
        Some(self.batch.clone())
    }

    pub fn reads(&self) -> usize {
        self.reads.load(Ordering::Relaxed)
    }
}

pub struct Case {
    pub provider: Provider,
    pub counts: [usize; 3],
    pub expected: Frame,
}

pub fn cases(brightness: u8) -> impl Iterator<Item = Case> {
    [
        (recorded(), [4, 9, 0]),
        ([-12000, 0, 499], [0, 0, 0]),
        ([-3500, 0, 0], [1, 0, 0]),
        ([0, 50000, 500], [3, 5, 1]),
        ([10000, 99999, 1999], [6, 9, 3]),
        ([30000, 100000, 2000], [12, 10, 4]),
    ]
    .into_iter()
    .map(move |(values, counts)| {
        let mut expected = super::expected_frame(brightness, counts);
        // Half-scale CPU on A,S,D,F.
        for col in [1, 2] {
            expected.set(3, col, Color::new(240, 180, 90).scale(brightness));
        }
        Case {
            provider: Provider::new(values),
            counts,
            expected,
        }
    })
}
