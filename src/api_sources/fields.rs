//! A bounded JSON tree lives only for one response. Never materialize a numeric
//! token as a float. Duplicate keys, including escaped equivalents, are ambiguous.
use super::*;
use serde_json::value::RawValue;
use std::{collections::BTreeMap, time::SystemTime};
use underglow::meter::{FieldSample, Milli, ParsedMilli, UnavailableReason};

use underglow::control::api::Node;
pub use underglow::control::api::Segment;
pub type Path = Vec<Segment>;

pub fn sensitive(name: &str) -> bool {
    let key: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .flat_map(char::to_lowercase)
        .collect();
    [
        "token",
        "secret",
        "password",
        "passwd",
        "apikey",
        "authorization",
        "credential",
        "signature",
        "cookie",
        "privatekey",
        "sessionid",
        "accesskey",
        "authkey",
    ]
    .iter()
    .any(|s| key.contains(s))
        || matches!(
            key.as_str(),
            "key" | "auth" | "sig" | "pwd" | "bearer" | "jwt" | "session"
        )
}
fn valid_path(path: &Path) -> bool {
    path.len() <= 16
        && path.iter().all(|part| match part {
            Segment::Key { key } => {
                key.len() <= 256 && !sensitive(key) && !key.chars().any(char::is_control)
            }
            Segment::Index { index } => *index < 4096,
        })
}
fn key(k: &str) -> Segment {
    Segment::Key { key: k.into() }
}
fn current(k: &str) -> Path {
    vec![key("current"), key(k)]
}

impl Selection {
    pub fn validate(&self, weather: bool) -> Result<()> {
        if !valid_path(&self.path)
            || self.unit.as_ref().is_some_and(|u| {
                !valid_path(&u.path)
                    || u.expected.is_empty()
                    || u.expected.len() > 32
                    || u.expected.chars().any(char::is_control)
            })
        {
            return Err(Error::Definition);
        }
        if weather {
            let Some(unit) = &self.unit else {
                return Err(Error::Definition);
            };
            let [Segment::Key { key: group }, Segment::Key { key: name }] = self.path.as_slice()
            else {
                return Err(Error::Definition);
            };
            if group != "current"
                || !matches!(
                    name.as_str(),
                    "temperature_2m" | "relative_humidity_2m" | "precipitation"
                )
                || unit.path != [key("current_units"), key(name)]
            {
                return Err(Error::Definition);
            }
        }
        Ok(())
    }
}

pub enum Document {
    Object(BTreeMap<String, Self>),
    Array(Vec<Self>),
    Number(Option<ParsedMilli>),
    Text(String),
    Boolean,
    Null,
}

// Consume container delimiters here to apply budgets before descending. serde_json
// handles scalar syntax, escaping and Unicode, including object keys.
struct Parser<'a> {
    rest: &'a str,
    remaining: usize,
}
impl Parser<'_> {
    fn eat(&mut self, delimiter: char) -> bool {
        self.rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
        if let Some(rest) = self.rest.strip_prefix(delimiter) {
            self.rest = rest;
            true
        } else {
            false
        }
    }
    fn scalar(&mut self) -> Result<&str> {
        if self.rest.starts_with(['{', '[']) {
            return Err(Error::Json);
        }
        let mut stream = serde_json::Deserializer::from_str(self.rest).into_iter::<&RawValue>();
        let raw = stream.next().ok_or(Error::Json)?.map_err(|_| Error::Json)?;
        self.rest = &self.rest[stream.byte_offset()..];
        Ok(raw.get())
    }
    fn node(&mut self, depth: usize) -> Result<Document> {
        if depth > 16 || self.remaining == 0 {
            return Err(Error::Json);
        }
        self.remaining -= 1;
        if self.eat('{') {
            let mut map = BTreeMap::new();
            if !self.eat('}') {
                loop {
                    self.rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
                    if !self.rest.starts_with('"') {
                        return Err(Error::Json);
                    }
                    let name: String =
                        serde_json::from_str(self.scalar()?).map_err(|_| Error::Json)?;
                    if !self.eat(':') || map.contains_key(&name) {
                        return Err(Error::Json);
                    }
                    map.insert(name, self.node(depth + 1)?);
                    if self.eat('}') {
                        break;
                    }
                    if !self.eat(',') {
                        return Err(Error::Json);
                    }
                }
            }
            Ok(Document::Object(map))
        } else if self.eat('[') {
            let mut items = vec![];
            if !self.eat(']') {
                loop {
                    items.push(self.node(depth + 1)?);
                    if self.eat(']') {
                        break;
                    }
                    if !self.eat(',') {
                        return Err(Error::Json);
                    }
                }
            }
            Ok(Document::Array(items))
        } else {
            Ok(match self.scalar()? {
                "null" => Document::Null,
                "false" | "true" => Document::Boolean,
                s if s.starts_with('"') => {
                    Document::Text(serde_json::from_str(s).map_err(|_| Error::Json)?)
                }
                n => Document::Number(Milli::parse_json(n).ok()),
            })
        }
    }
}

impl Document {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > BODY_LIMIT {
            return Err(Error::Json);
        }
        let mut p = Parser {
            rest: std::str::from_utf8(bytes).map_err(|_| Error::Json)?,
            remaining: 4096,
        };
        let value = p.node(0)?;
        if !p.rest.trim_matches([' ', '\r', '\n', '\t']).is_empty() {
            return Err(Error::Json);
        }
        Ok(value)
    }
    fn at(&self, path: &[Segment]) -> Option<&Self> {
        path.iter().try_fold(self, |node, part| match (node, part) {
            (Self::Object(map), Segment::Key { key }) => map.get(key),
            (Self::Array(list), Segment::Index { index }) => list.get(*index),
            _ => None,
        })
    }

    fn integer(&self, path: &[Segment]) -> Option<i64> {
        match self.at(path)? {
            Self::Number(Some(n)) if !n.rounded && n.value.get() % 1000 == 0 => {
                Some(n.value.get() / 1000)
            }
            _ => None,
        }
    }

    // The weather starter requests ISO local time and an explicit offset.
    // Return how long the observation can still be displayed, even after a 200.
    fn weather_ttl(&self, now: SystemTime) -> Option<Duration> {
        let Self::Text(stamp) = self.at(&current("time"))? else {
            return None;
        };
        if !stamp.is_ascii()
            || stamp.len() != 16
            || &stamp[4..5] != "-"
            || &stamp[7..8] != "-"
            || &stamp[10..11] != "T"
            || &stamp[13..14] != ":"
        {
            return None;
        }
        let date = time::Date::from_calendar_date(
            stamp[..4].parse().ok()?,
            stamp[5..7].parse::<u8>().ok()?.try_into().ok()?,
            stamp[8..10].parse().ok()?,
        )
        .ok()?;
        let local = date
            .with_hms(stamp[11..13].parse().ok()?, stamp[14..].parse().ok()?, 0)
            .ok()?;
        let offset = self.integer(&[key("utc_offset_seconds")])?;
        if !(-50400..=50400).contains(&offset) {
            return None;
        }
        let age = now.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs() as i64
            - local.assume_utc().unix_timestamp()
            + offset;
        let interval = self.integer(&current("interval"))?;
        if !(60..=86400).contains(&interval) || age < -300 || age >= interval * 2 {
            return None;
        }
        Some(Duration::from_secs((interval * 2 - age) as u64))
    }

    pub fn sample(&self, selection: &Selection, weather: bool) -> FieldSample {
        if selection.unit.as_ref().is_some_and(
            |u| !matches!(self.at(&u.path),Some(Self::Text(value)) if value==&u.expected),
        ) || (weather
            && selection.path == current("precipitation")
            && self.integer(&current("interval")) != Some(900))
        {
            return FieldSample::Unavailable(UnavailableReason::IncompatibleUnits);
        }
        match self.at(&selection.path) {
            Some(Self::Number(Some(n))) => FieldSample::Ready(n.value),
            _ => FieldSample::Unavailable(UnavailableReason::MissingField),
        }
    }
    pub fn extract(&self, source: &store::Source, now: SystemTime) -> Result<Publication> {
        let mut ttl = Duration::from_secs(source.request.interval_seconds * 2);
        if source.request.weather {
            ttl = ttl.min(self.weather_ttl(now).ok_or(Error::WeatherTime)?);
        }
        let values = source
            .fields
            .iter()
            .map(|f| {
                (
                    f.field_id.clone(),
                    self.sample(&f.selection, source.request.weather),
                )
            })
            .collect();
        Ok(Publication { ttl, values })
    }

    pub fn preview(&self) -> serde_json::Value {
        let tree = self.browser(false, 100);
        serde_json::json!({"nodes":tree.nodes,"truncated":tree.truncated})
    }

    // Construct the bounded display tree on the worker. Drop the response
    // before publishing. Only known weather unit labels may leave a string node.
    pub(super) fn browser(&self, weather: bool, limit: usize) -> Tree {
        let mut tree = Tree {
            nodes: vec![],
            truncated: false,
        };
        let mut budget = 128 * 1024 - 2048;
        self.visit(&mut vec![], &mut |node, path| {
            let mut row = node.row(path);
            if weather && row.selectable {
                row.unit = self.weather_unit(path);
                row.selectable = row.unit.is_some();
            }
            let bytes = serde_json::to_vec(&row).expect("serializable row").len() + 1;
            if budget < bytes || tree.nodes.len() >= limit {
                tree.truncated = true;
                return false;
            }
            budget -= bytes;
            tree.nodes.push(row);
            true
        });
        tree
    }

    fn weather_unit(&self, path: &Path) -> Option<String> {
        let [Segment::Key { key: group }, Segment::Key { key: name }] = path.as_slice() else {
            return None;
        };
        if group != "current" {
            return None;
        }
        let Self::Text(unit) = self.at(&[key("current_units"), key(name)])? else {
            return None;
        };
        match (name.as_str(), unit.as_str()) {
            ("temperature_2m", "°C" | "°F") | ("relative_humidity_2m", "%") => Some(unit.clone()),
            ("precipitation", "mm" | "inch") if self.integer(&current("interval")) == Some(900) => {
                Some(unit.clone())
            }
            _ => None,
        }
    }

    fn row(&self, path: &Path) -> Node {
        let kind = match self {
            Self::Object(_) => "object",
            Self::Array(_) => "array",
            Self::Text(_) => "string",
            Self::Boolean => "boolean",
            Self::Null => "null",
            Self::Number(None) => "out-of-range",
            Self::Number(Some(_)) => "number",
        };
        let (milli, rounded) = if let Self::Number(Some(n)) = self {
            (Some(n.value.get()), n.rounded)
        } else {
            (None, false)
        };
        Node {
            path: path.clone(),
            kind: kind.into(),
            milli,
            rounded,
            selectable: milli.is_some(),
            unit: None,
        }
    }

    fn visit(&self, path: &mut Path, visit: &mut impl FnMut(&Self, &Path) -> bool) -> bool {
        if !valid_path(path) {
            return true;
        }
        if !visit(self, path) {
            return false;
        }
        let mut child = |part, node: &Document| {
            path.push(part);
            let complete = node.visit(path, visit);
            path.pop();
            complete
        };
        match self {
            Self::Object(map) => map.iter().all(|(name, n)| child(key(name), n)),
            Self::Array(array) => array
                .iter()
                .enumerate()
                .all(|(index, n)| child(Segment::Index { index }, n)),
            _ => true,
        }
    }
}

pub struct Publication {
    pub ttl: Duration,
    pub values: BTreeMap<String, FieldSample>,
}

pub(super) struct Tree {
    pub nodes: Vec<Node>,
    pub truncated: bool,
}
impl Tree {
    pub fn select(&self, index: usize) -> Result<Selection> {
        let row = self
            .nodes
            .get(index)
            .filter(|n| n.selectable)
            .ok_or(Error::Definition)?;
        let unit = row.unit.as_ref().map(|expected| Unit {
            path: vec![key("current_units"), row.path[1].clone()],
            expected: expected.clone(),
        });
        Ok(Selection {
            path: row.path.clone(),
            unit,
        })
    }
}
