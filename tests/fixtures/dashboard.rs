//! Shared 80HE reference frames for the renderer, engine preview and Studio.
//! Hard-code SDK cells and RGB stops so mapping and interpolation bugs are visible.
use underglow::device::DeviceInfo;
use underglow::layout::KeyboardLayout;
use underglow::meter::{MetricObservation, MetricSample, MetricSet, MetricSnapshot};
use underglow::render::{Color, Frame};
use underglow::setup::{Metric, Renderer, SetupDocument, Target};

pub const ROWS: [(&str, Metric); 3] = [
    ("cpu-row", Metric::CpuUsage),
    ("ram-row", Metric::MemoryUsage),
    ("battery-arrows", Metric::BatteryLevel),
];

pub fn document() -> SetupDocument {
    let mut doc: SetupDocument =
        serde_json::from_str(include_str!("../../examples/system-dashboard.json")).unwrap();
    let mut base = doc.layers[0].clone();
    base.id = "base".into();
    base.target = Target::Whole {};
    base.renderer = Renderer::Solid {
        color: [37, 49, 71],
    };
    doc.layers.insert(0, base);
    doc
}

pub struct Case {
    pub snapshot: MetricSnapshot,
    pub counts: [usize; 3],
    pub expected: Frame,
}

pub fn cases(brightness: u8) -> impl Iterator<Item = Case> {
    let ready = |bp| MetricSample::ready(bp).unwrap();
    [
        ([ready(5000), ready(6000), ready(7500)], [6, 6, 3]),
        ([ready(10000), ready(0), ready(2500)], [12, 0, 1]),
        ([ready(9999); 3], [11, 9, 3]),
        (
            [
                MetricSample::WARMING,
                ready(10000),
                MetricSample::UNAVAILABLE,
            ],
            [0, 10, 0],
        ),
        ([ready(5000), MetricSample::STALE, ready(10000)], [6, 0, 4]),
        (
            [ready(5000), ready(6000), MetricSample::UNAVAILABLE],
            [6, 6, 0],
        ),
    ]
    .into_iter()
    .map(move |(samples, counts)| {
        let mut required = MetricSet::default();
        for (_, metric) in ROWS {
            required.insert(metric);
        }
        let snapshot = MetricSnapshot::capture(required, |metric| MetricObservation {
            sample: samples[ROWS.iter().position(|&(_, m)| m == metric).unwrap()],
            ..Default::default()
        });
        Case {
            snapshot,
            counts,
            expected: expected_frame(brightness, counts),
        }
    })
}

#[path = "weather.rs"]
pub mod weather;

pub fn expected_frame(brightness: u8, counts: [usize; 3]) -> Frame {
    let mut expected = Frame::black();
    for key in KeyboardLayout::for_device(&DeviceInfo::synthetic_80he()).keys() {
        expected.set_coord(key.coord, Color::new(37, 49, 71).scale(brightness));
    }
    let ram = [
        [56, 189, 248],
        [65, 169, 246],
        [75, 150, 244],
        [84, 131, 243],
        [94, 111, 241],
        [106, 100, 241],
        [122, 96, 243],
        [137, 92, 244],
        [152, 88, 245],
        [168, 85, 247],
    ];
    let arrows = [
        (4, 15, [239, 68, 68]),
        (5, 14, [243, 128, 30]),
        (5, 15, [174, 171, 38]),
        (5, 16, [34, 197, 94]),
    ];
    for (i, &[r, g, b]) in RAMP.iter().take(counts[0]).enumerate() {
        expected.set(0, i + 1, Color::new(r, g, b).scale(brightness));
    }
    for (i, &[r, g, b]) in ram.iter().take(counts[1]).enumerate() {
        expected.set(1, i + 1, Color::new(r, g, b).scale(brightness));
    }
    for &(row, col, [r, g, b]) in arrows.iter().take(counts[2]) {
        expected.set(row, col, Color::new(r, g, b).scale(brightness));
    }
    expected
}

pub const RAMP: [[u8; 3]; 12] = [
    [45, 212, 191],
    [81, 207, 167],
    [118, 203, 144],
    [157, 199, 120],
    [194, 195, 96],
    [231, 191, 73],
    [249, 179, 65],
    [248, 159, 71],
    [248, 139, 77],
    [247, 118, 84],
    [246, 98, 90],
    [246, 79, 97],
];
