//! Separate from managed executable connections. Only reviewed, typed edits
//! reach the writer. Nothing here loads an SDK or sends a request.
use super::*;
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path as FsPath,
};

const LIMIT: usize = 256 * 1024;
const FILE: &str = "api-sources.json";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub connection_id: String,
    pub name: String,
    pub revision: u64,
    pub operation_id: String,
    pub request: Request,
    pub fields: Vec<Field>,
    pub enabled: bool,
    approved_revision: Option<u64>,
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Store {
    schema_version: u8,
    pub revision: u64,
    pub sources: Vec<Source>,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            schema_version: 1,
            revision: 0,
            sources: vec![],
        }
    }
}

pub(super) fn id(prefix: &str) -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| Error::Store)?;
    Ok(format!("{prefix}-{:032x}", u128::from_be_bytes(bytes)))
}
fn valid_id(id: &str, prefix: &str) -> bool {
    id.strip_prefix(prefix)
        .and_then(|v| v.strip_prefix('-'))
        .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}
fn label(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && s.len() <= 128 && !s.chars().any(char::is_control)
}

impl Source {
    pub fn approved(&self) -> bool {
        self.enabled && self.approved_revision == Some(self.revision)
    }
    fn validate(&self) -> Result<()> {
        if !valid_id(&self.connection_id, "api")
            || !label(&self.name)
            || !label(&self.operation_id)
            || self.revision == 0
            || self.approved_revision != self.enabled.then_some(self.revision)
            || !(1..=32).contains(&self.fields.len())
        {
            return Err(Error::Definition);
        }
        let url = self.request.url()?;
        if url[..url::Position::AfterPath] != self.request.endpoint {
            return Err(Error::Definition);
        }
        let mut paths = BTreeSet::new();
        for field in &self.fields {
            if !valid_id(&field.field_id, "field") || !paths.insert(&field.selection.path) {
                return Err(Error::Definition);
            }
            field.selection.validate(self.request.weather)?;
        }
        Ok(())
    }
}

fn directory(dir: &FsPath) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(dir)
        .map_err(|_| Error::Store)?;
    let meta = file.metadata().map_err(|_| Error::Store)?;
    // SAFETY: geteuid reads the process identity and takes no arguments.
    if meta.mode() & 0o777 != 0o700 || meta.uid() != unsafe { libc::geteuid() } {
        return Err(Error::Store);
    }
    Ok(file)
}

impl Store {
    fn validate(&self) -> Result<()> {
        if self.schema_version != 1 || self.sources.len() > 32 {
            return Err(Error::Definition);
        }
        let mut ids = BTreeSet::new();
        let mut operations = BTreeSet::new();
        for source in &self.sources {
            source.validate()?;
            if source.revision > self.revision
                || !ids.insert(&source.connection_id)
                || !operations.insert(&source.operation_id)
                || source.fields.iter().any(|f| !ids.insert(&f.field_id))
            {
                return Err(Error::Definition);
            }
        }
        Ok(())
    }
    pub fn get(&self, id: &str) -> Result<&Source> {
        self.sources
            .iter()
            .find(|s| s.connection_id == id)
            .ok_or(Error::Conflict)
    }

    pub fn load(dir: &FsPath) -> Result<Self> {
        let Some(bytes) = private_read(dir, FILE)? else {
            return Ok(Self::default());
        };
        let store: Self = serde_json::from_slice(&bytes).map_err(|_| Error::Store)?;
        store.validate().map_err(|_| Error::Store)?;
        Ok(store)
    }

    // A single process serializes mutations. Lock the directory across the final
    // compare and rename as a guard against a second development process.
    fn commit(&mut self, dir: &FsPath, mut next: Self) -> Result<()> {
        let directory = directory(dir)?;
        directory.try_lock().map_err(|_| Error::Conflict)?;
        if Self::load(dir)? != *self {
            return Err(Error::Conflict);
        }
        next.revision = self.revision.checked_add(1).ok_or(Error::Conflict)?;
        next.validate()?;
        private_write(dir, FILE, &next)?;
        *self = next;
        directory.sync_all().map_err(|_| Error::Store)
    }

    /// A lost create acknowledgement must not trigger another GET or allocate new IDs.
    pub fn prior_create(&self, draft: &Draft) -> Result<Option<String>> {
        if let Some(existing) = self
            .sources
            .iter()
            .find(|s| s.operation_id == draft.operation_id)
        {
            if existing.request == draft.request
                && existing.name == draft.name
                && existing
                    .fields
                    .iter()
                    .map(|f| &f.selection)
                    .eq(&draft.fields)
            {
                return Ok(Some(existing.connection_id.clone()));
            }
            return Err(Error::Conflict);
        }
        Ok(None)
    }

    pub fn create(
        &mut self,
        dir: &FsPath,
        expected: u64,
        draft: Draft,
        example: &Document,
    ) -> Result<String> {
        if draft.fields.iter().any(|f| {
            !matches!(
                example.sample(f, draft.request.weather),
                underglow::meter::FieldSample::Ready(_)
            )
        }) {
            return Err(Error::Definition);
        }
        self.create_selected(dir, expected, draft)
    }

    /// The builder supplies only selections from its retained, validated test tree.
    pub(super) fn create_selected(
        &mut self,
        dir: &FsPath,
        expected: u64,
        draft: Draft,
    ) -> Result<String> {
        if let Some(id) = self.prior_create(&draft)? {
            return Ok(id);
        }
        if expected != self.revision {
            return Err(Error::Conflict);
        }
        let connection_id = id("api")?;
        let fields = draft
            .fields
            .into_iter()
            .map(|selection| {
                Ok(Field {
                    kind: FieldKind::Number,
                    selection,
                    field_id: id("field")?,
                })
            })
            .collect::<Result<_>>()?;
        let source = Source {
            request: draft.request,
            name: draft.name,
            fields,
            operation_id: draft.operation_id,
            connection_id: connection_id.clone(),
            revision: 1,
            enabled: false,
            approved_revision: None,
        };
        source.validate()?;
        let mut next = self.clone();
        next.sources.push(source);
        self.commit(dir, next)?;
        Ok(connection_id)
    }

    pub(super) fn delete(&mut self, dir: &FsPath, id: &str, expected: u64) -> Result<()> {
        if self.get(id)?.revision != expected {
            return Err(Error::Conflict);
        }
        let mut next = self.clone();
        next.sources.retain(|s| s.connection_id != id);
        self.commit(dir, next)
    }

    pub fn edit(&mut self, dir: &FsPath, id: &str, expected: u64, edit: Edit) -> Result<()> {
        let mut next = self.clone();
        let source = next
            .sources
            .iter_mut()
            .find(|s| s.connection_id == id && s.revision == expected)
            .ok_or(Error::Conflict)?;
        match edit {
            Edit::Enable { host } => {
                if source.request.host()? != host {
                    return Err(Error::Destination);
                }
                source.enabled = true;
            }
            Edit::Disable => source.enabled = false,
            Edit::Interval(seconds) => {
                source.request.interval_seconds = seconds;
                source.enabled = false;
            }
            Edit::Rename(name) => source.name = name,
            Edit::Configure {
                name,
                interval_seconds,
            } => {
                source.name = name;
                if source.request.interval_seconds != interval_seconds {
                    source.request.interval_seconds = interval_seconds;
                    source.enabled = false;
                }
            }
        }
        source.revision = expected.checked_add(1).ok_or(Error::Conflict)?;
        source.approved_revision = source.enabled.then_some(source.revision);
        self.commit(dir, next)
    }
}

// Changes to endpoint or path create a new identity. There is no wholesale
// registry replacement operation through which a file could enable polling.
pub enum Edit {
    Enable { host: String },
    Disable,
    Interval(u64),
    Rename(String),
    Configure { name: String, interval_seconds: u64 },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub name: String,
    pub operation_id: String,
    pub request: Request,
    pub fields: Vec<Selection>,
}

fn private_read(dir: &FsPath, name: &str) -> Result<Option<Vec<u8>>> {
    let owner = directory(dir)?.metadata().map_err(|_| Error::Store)?.uid();
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(dir.join(name))
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Error::Store),
    };
    let meta = file.metadata().map_err(|_| Error::Store)?;
    if !meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o777 != 0o600 || meta.uid() != owner {
        return Err(Error::Store);
    }
    let mut bytes = vec![];
    file.take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Store)?;
    if bytes.len() > LIMIT {
        return Err(Error::Store);
    }
    Ok(Some(bytes))
}

fn private_write(dir: &FsPath, name: &str, value: &impl Serialize) -> Result<()> {
    let mut bytes = serde_json::to_vec(value).map_err(|_| Error::Definition)?;
    bytes.push(b'\n');
    if bytes.len() > LIMIT {
        return Err(Error::Definition);
    }
    let tmp = dir.join(id(".api-sources")?);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|_| Error::Store)?;
    if file
        .write_all(&bytes)
        .and_then(|_| file.sync_all())
        .and_then(|_| fs::rename(&tmp, dir.join(name)))
        .is_err()
    {
        let _ = fs::remove_file(tmp);
        return Err(Error::Store);
    }
    Ok(())
}

// Development commands are separate processes. Preserve admission times and
// server cooldowns across restarts without saving queries or numeric data.
pub fn pace(
    dir: &FsPath,
    host: &str,
    live: Option<&Source>,
    now: u64,
    retry: Option<Duration>,
) -> Result<()> {
    use std::collections::BTreeMap;
    const FILE: &str = "api-cooldowns.json";
    let directory = directory(dir)?;
    directory.try_lock().map_err(|_| Error::Conflict)?;
    let mut due: BTreeMap<String, u64> = match private_read(dir, FILE)? {
        Some(bytes) => serde_json::from_slice(&bytes).map_err(|_| Error::Store)?,
        None => BTreeMap::new(),
    };
    due.retain(|_, at| *at > now);
    let server = format!("host:{host}");
    if let Some(delay) = retry {
        let until = due.entry(server).or_default();
        *until = (*until).max(now.saturating_add(delay.as_secs()));
    } else {
        let (key, interval) = if let Some(source) = live {
            if !source.approved() || Store::load(dir)?.get(&source.connection_id)? != source {
                return Err(Error::Disabled);
            }
            (
                source.connection_id.clone(),
                source.request.interval_seconds,
            )
        } else {
            (format!("test:{host}"), 10)
        };
        if let Some(at) = due.get(&server).or_else(|| due.get(&key)) {
            return Err(Error::Cooldown(at - now));
        }
        if due.len() >= 128 {
            return Err(Error::Busy);
        }
        due.insert(key, now.saturating_add(interval));
    }
    private_write(dir, FILE, &due)?;
    directory.sync_all().map_err(|_| Error::Store)
}

impl Draft {
    pub fn validate(&self) -> Result<()> {
        if !label(&self.name) || !label(&self.operation_id) || self.fields.len() > 32 {
            return Err(Error::Definition);
        }
        let mut paths = BTreeSet::new();
        for f in &self.fields {
            if !paths.insert(&f.path) {
                return Err(Error::Definition);
            }
            f.validate(self.request.weather)?;
        }
        Ok(())
    }
}
