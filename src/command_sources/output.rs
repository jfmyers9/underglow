//! Convert bounded stdout into inert numeric candidates on the worker.
//! Never retain raw lines, arbitrary string values or error output.
use super::{
    AVAILABLE, USED,
    readers::{self, Disk, ReadError, ReadError::Invalid},
    store::Source,
};
use std::collections::BTreeSet;
use underglow::{
    control::{
        api::{Node, Segment},
        command::Format,
    },
    meter::{FieldSample, Milli, UnavailableReason},
};

pub(super) struct Output {
    pub nodes: Vec<Node>,
    pub truncated: bool,
}
fn key(s: &str) -> Segment {
    Segment::Key { key: s.into() }
}
fn value(path: Vec<Segment>, sample: FieldSample, unit: &str) -> Node {
    let milli = match sample {
        FieldSample::Ready(n) => Some(n.get()),
        _ => None,
    };
    Node {
        path,
        kind: if milli.is_some() {
            "number"
        } else {
            "unavailable"
        }
        .into(),
        rounded: false,
        milli,
        unit: (!unit.is_empty()).then(|| unit.into()),
        selectable: milli.is_some(),
    }
}
impl From<Disk> for Output {
    fn from(d: Disk) -> Self {
        Self {
            nodes: vec![
                value(vec![key("Space used")], d.used_percent, "%"),
                value(vec![key("Available")], d.available_gib, "GiB"),
            ],
            truncated: false,
        }
    }
}

impl Output {
    pub fn selector(&self, format: &Format, i: usize) -> Option<String> {
        let n = self.nodes.get(i).filter(|n| n.selectable)?;
        if *format == Format::Disk {
            return [USED, AVAILABLE].get(i).map(|s| s.to_string());
        }
        serde_json::to_string(&n.path).ok()
    }
    pub fn sample(&self, format: &Format, selector: &str) -> FieldSample {
        let found = self
            .nodes
            .iter()
            .enumerate()
            .find(|(i, _)| self.selector(format, *i).as_deref() == Some(selector));
        found
            .and_then(|(_, n)| n.milli)
            .and_then(|v| Milli::new(v).ok())
            .map(FieldSample::Ready)
            .unwrap_or(FieldSample::Unavailable(UnavailableReason::MissingField))
    }
    pub fn example(format: &Format) -> Result<Self, ReadError> {
        match format {
            Format::Disk => Ok(super::Fixture::MacosData.sample()?.into()),
            Format::Number { suffix } => {
                Self::parse(format, format!("-12.5{suffix}").as_bytes(), &[])
            }
            Format::Lines { .. } => Self::parse(format, b"one\ntwo\n\nthree", &[]),
            Format::Table { header, .. } => Self::parse(
                format,
                if *header {
                    b"queue\tactive\tidle\nlocal\t12\t4\nother\t2\t7"
                } else {
                    b"local\t12\t4\nother\t2\t7"
                },
                &[],
            ),
            Format::Json => Self::parse(
                format,
                br#"{"sensors":[{"temperature":-4.5,"humidity":63}],"load":0.32,"label":"hidden"}"#,
                &[],
            ),
        }
    }
    pub fn read(source: &Source, bytes: &[u8]) -> Result<Self, ReadError> {
        if source.format == Format::Disk {
            return Ok(readers::disk(
                bytes,
                source.mount.as_deref().unwrap_or(super::runner::MOUNT),
            )?
            .into());
        }
        let paths = source
            .fields
            .iter()
            .map(|f| serde_json::from_str(&f.selector).map_err(|_| Invalid))
            .collect::<Result<Vec<_>, _>>()?;
        Self::parse(&source.format, bytes, &paths)
    }
    fn parse(format: &Format, bytes: &[u8], paths: &[Vec<Segment>]) -> Result<Self, ReadError> {
        let text = readers::text(bytes)?;
        let mut truncated = false;
        let nodes = match format {
            Format::Disk => return Err(Invalid),
            Format::Number { suffix } => vec![value(
                vec![key("Value")],
                FieldSample::Ready(readers::number(bytes, suffix)?),
                suffix,
            )],
            Format::Lines { header } => {
                let count = text
                    .lines()
                    .filter(|s| !s.trim().is_empty())
                    .skip(usize::from(*header))
                    .count();
                vec![value(
                    vec![key("Line count")],
                    FieldSample::Ready(Milli::new(count as i64 * 1000).map_err(|_| Invalid)?),
                    "lines",
                )]
            }
            Format::Json => {
                let (nodes, trunc) =
                    crate::api_sources::command_json(bytes, paths).ok_or(Invalid)?;
                truncated = trunc;
                nodes
            }
            Format::Table {
                tabs,
                header,
                keyed,
            } => {
                let mut rows = text
                    .lines()
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| {
                        if *tabs {
                            s.split('\t').map(str::trim).collect::<Vec<_>>()
                        } else {
                            s.split_whitespace().collect::<Vec<_>>()
                        }
                    })
                    .peekable();
                let width = rows.peek().ok_or(Invalid)?.len();
                if width > 128 {
                    return Err(ReadError::Limit);
                }
                let valid = |s: &str| {
                    !s.is_empty()
                        && s.len() <= 128
                        && crate::api_sources::command_path(vec![key(s)])
                };
                let columns = if *header {
                    let names = rows.next().ok_or(Invalid)?;
                    let mut unique = BTreeSet::new();
                    if names
                        .iter()
                        .any(|name| !valid(name) || !unique.insert(*name))
                    {
                        return Err(Invalid);
                    }
                    names.into_iter().map(key).collect::<Vec<_>>()
                } else {
                    (0..width).map(|index| Segment::Index { index }).collect()
                };
                let mut seen = BTreeSet::new();
                let mut nodes = vec![];
                for (index, row) in rows.enumerate() {
                    if row.len() != width {
                        return Err(Invalid);
                    }
                    let id = if *keyed {
                        if !valid(row[0]) || !seen.insert(row[0]) {
                            return Err(Invalid);
                        }
                        key(row[0])
                    } else {
                        Segment::Index { index }
                    };
                    for (column, token) in row.iter().enumerate().skip(usize::from(*keyed)) {
                        let Ok(n) = Milli::parse_json(token) else {
                            continue;
                        };
                        if paths.is_empty() && nodes.len() >= 100 {
                            truncated = true;
                            continue;
                        }
                        let path = vec![id.clone(), columns[column].clone()];
                        if !paths.is_empty() && !paths.contains(&path) {
                            continue;
                        }
                        let mut node = value(path, FieldSample::Ready(n.value), "");
                        node.rounded = n.rounded;
                        nodes.push(node);
                    }
                }
                nodes
            }
        };
        Ok(Self { nodes, truncated })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_and_count_are_strict_and_keep_no_line_contents() {
        let fmt = Format::Number { suffix: "%".into() };
        let out = Output::parse(&fmt, b" -2.125%\n", &[]).unwrap();
        assert_eq!(out.nodes[0].milli, Some(-2125));
        for bad in ["NaN%", "2", "2 %", "2%\nwarning", "1%\n3%"] {
            assert!(Output::parse(&fmt, bad.as_bytes(), &[]).is_err());
        }
        let count = Format::Lines { header: true };
        for (bytes, n) in [("", 0), ("head\n", 0), ("\nhead\nprivate\n\n\t\nlast", 2)] {
            let output = Output::parse(&count, bytes.as_bytes(), &[]).unwrap();
            assert_eq!(output.nodes[0].milli, Some(n * 1000));
            assert!(
                !serde_json::to_string(&output.nodes)
                    .unwrap()
                    .contains("private")
            );
        }
    }

    #[test]
    fn keyed_table_tracks_reordered_cells_and_rejects_ambiguity() {
        let format = Format::Table {
            tabs: true,
            header: true,
            keyed: true,
        };
        let out = Output::parse(
            &format,
            b"queue\tactive\tidle\nlocal disk\t2\t5\nother\t8\t1",
            &[],
        )
        .unwrap();
        let selector = out.selector(&format, 1).unwrap();
        let paths = vec![serde_json::from_str(&selector).unwrap()];
        let next = Output::parse(
            &format,
            b"queue\tidle\tactive\nother\t9\t1\nlocal disk\t-3\t6",
            &paths,
        )
        .unwrap();
        assert_eq!(
            next.sample(&format, &selector),
            FieldSample::Ready(Milli::new(-3000).unwrap())
        );
        for bad in ["a\ta\nx\t4", "a\tb\nx", "a\tb\nx\t4\nx\t5"] {
            assert!(Output::parse(&format, bad.as_bytes(), &[]).is_err())
        }
        let anonymous = Format::Table {
            tabs: false,
            header: false,
            keyed: false,
        };
        let out = Output::parse(&anonymous, b"private 3", &[]).unwrap();
        assert!(
            !serde_json::to_string(&out.nodes)
                .unwrap()
                .contains("private")
        );
    }

    #[test]
    fn json_selection_preserves_key_types_and_redacts_secrets() {
        let out = Output::parse(
            &Format::Json,
            br#"{"0":-1,"a":[7],"password":{"nested":24},"name":"private"}"#,
            &[],
        )
        .unwrap();
        let wire = serde_json::to_string(&out.nodes).unwrap();
        for hidden in ["nested", "password", "private"] {
            assert!(!wire.contains(hidden))
        }
        let paths = out
            .nodes
            .iter()
            .filter(|n| n.selectable)
            .map(|n| n.path.clone())
            .collect::<Vec<_>>();
        assert!(paths.contains(&vec![key("0")]));
        assert!(paths.contains(&vec![key("a"), Segment::Index { index: 0 }]));
        let changed = Output::parse(&Format::Json, br#"{"0":null,"a":[8]}"#, &paths).unwrap();
        assert_eq!(changed.nodes[0].milli, None);
        assert_eq!(changed.nodes[1].milli, Some(8000));
        assert!(Output::parse(&Format::Json, br#"{"a":1,"a":3}"#, &[]).is_err());
    }
}
