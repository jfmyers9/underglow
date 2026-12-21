//! Local definitions only. There is deliberately no grant, sample or process
//! state in this schema. Reading a definition never probes the saved path.
use super::runner;
use crate::source_store::{self, Error, Result, id, label, valid_id};
use clap::{Args, Subcommand};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};
use underglow::control::command::{Form, Format};

const FILE: &str = "command-sources.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Store {
    schema_version: u32,
    pub revision: u64,
    pub(super) sources: Vec<Source>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Source {
    pub(super) connection_id: String,
    pub(super) operation_id: String,
    pub(super) revision: u64,
    pub(super) execution_revision: u64,
    pub(super) name: String,
    pub(super) program: PathBuf,
    pub(super) executable: runner::FileIdentity,
    pub(super) sha256: String,
    pub(super) volume: (u64, u64),
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) mount: Option<String>,
    pub(super) args: Vec<String>,
    pub(super) working_dir: String,
    pub(super) environment: String,
    pub(super) reader: String,
    #[serde(default, skip_serializing_if = "is_disk")]
    pub(super) format: Format,
    pub(super) interval_seconds: u64,
    pub(super) timeout_seconds: u64,
    pub(super) fields: Vec<Field>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Field {
    pub(super) field_id: String,
    pub(super) selector: String,
    pub(super) unit: String,
}

pub(super) fn fingerprint(file: &File) -> Result<String> {
    const MAX_IMAGE: u64 = 16 * 1024 * 1024;
    let mut bytes = Vec::new();
    file.take(MAX_IMAGE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Definition)?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_IMAGE {
        return Err(Error::Definition);
    }
    let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
    Ok(digest.as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

impl Source {
    // Only a metadata rename can preserve an execution grant.
    pub(super) fn same_execution(&self, other: &Self) -> bool {
        if self == other {
            return true;
        }
        let mut renamed = self.clone();
        renamed.revision = other.revision;
        renamed.name.clone_from(&other.name);
        renamed == *other
    }

    fn disk(operation_id: String, name: String) -> Result<Self> {
        let program = runner::df_path().map_err(|_| Error::Definition)?;
        let file = File::open(&program).map_err(|_| Error::Definition)?;
        let executable = runner::executable_id(file.metadata().map_err(|_| Error::Definition)?)
            .map_err(|_| Error::Definition)?;
        let sha256 = fingerprint(&file)?;
        executable
            .check_path(&program)
            .map_err(|_| Error::Definition)?;
        let volume = runner::volume_id().map_err(|_| Error::Definition)?;
        Ok(Self {
            connection_id: id("cmd")?,
            operation_id,
            revision: 1,
            execution_revision: 1,
            name,
            program,
            executable,
            sha256,
            volume,
            mount: None,
            args: vec!["-Pk".into(), runner::MOUNT.into()],
            working_dir: "/".into(),
            environment: "minimal-c-v1".into(),
            reader: "df-posix-k-v1".into(),
            format: Format::Disk,
            interval_seconds: 60,
            timeout_seconds: 3,
            fields: vec![
                Field {
                    field_id: id("field")?,
                    selector: super::USED.into(),
                    unit: "%".into(),
                },
                Field {
                    field_id: id("field")?,
                    selector: super::AVAILABLE.into(),
                    unit: "GiB".into(),
                },
            ],
        })
    }

    pub fn form(&self) -> Form {
        Form {
            name: self.name.clone(),
            folder: self.mount.as_ref().and_then(|_| self.args.get(1).cloned()),
            program: self.program.to_string_lossy().into_owned(),
            args: self.args.clone(),
            working_dir: self.working_dir.clone(),
            interval_seconds: self.interval_seconds,
            timeout_seconds: self.timeout_seconds,
            format: self.format.clone(),
        }
    }

    pub fn capture(form: Form) -> Result<Self> {
        if !valid_form(&form) {
            return Err(Error::Definition);
        }
        let operation = id("build")?;
        let mut source = if form.format == Format::Disk && !runner::simulated() {
            Self::disk(operation, form.name)?
        } else {
            let disk = form.format == Format::Disk;
            let (program, working_dir, executable, sha256) = if runner::simulated() {
                (
                    if disk {
                        "/bin/df".into()
                    } else {
                        PathBuf::from(form.program)
                    },
                    form.working_dir,
                    runner::FileIdentity::example(),
                    "0".repeat(64),
                )
            } else {
                let path = Path::new(&form.program)
                    .canonicalize()
                    .map_err(|_| Error::Definition)?;
                let cwd = Path::new(&form.working_dir)
                    .canonicalize()
                    .map_err(|_| Error::Definition)?;
                if !cwd.is_dir() {
                    return Err(Error::Definition);
                }
                let (file, executable) =
                    runner::open_custom(&path).map_err(|_| Error::Definition)?;
                let digest = fingerprint(&file)?;
                executable
                    .check_path(&path)
                    .map_err(|_| Error::Definition)?;
                (
                    path,
                    cwd.into_os_string()
                        .into_string()
                        .map_err(|_| Error::Definition)?,
                    executable,
                    digest,
                )
            };
            Self {
                connection_id: id("cmd")?,
                operation_id: operation,
                revision: 1,
                execution_revision: 1,
                name: form.name,
                program,
                executable,
                sha256,
                volume: (0, 0),
                mount: None,
                args: if disk {
                    vec!["-Pk".into(), runner::MOUNT.into()]
                } else {
                    form.args
                },
                working_dir,
                environment: "minimal-c-v1".into(),
                reader: if disk { "df-posix-k-v1" } else { "custom-v1" }.into(),
                format: form.format,
                interval_seconds: form.interval_seconds,
                timeout_seconds: form.timeout_seconds,
                fields: vec![],
            }
        };
        if let Some(folder) = form.folder {
            let folder = if runner::simulated() {
                folder
            } else {
                Path::new(&folder)
                    .canonicalize()
                    .map_err(|_| Error::Definition)?
                    .into_os_string()
                    .into_string()
                    .map_err(|_| Error::Definition)?
            };
            let mount = if runner::simulated() {
                runner::MOUNT.to_owned()
            } else {
                runner::mount_for(&folder).map_err(|_| Error::Definition)?
            };
            if !runner::simulated() {
                source.volume = runner::directory_id(&mount).map_err(|_| Error::Definition)?;
            }
            source.args = vec!["-Pk".into(), folder];
            source.mount = Some(mount);
        }
        source.fields.clear();
        source.interval_seconds = form.interval_seconds;
        source.timeout_seconds = form.timeout_seconds;
        if !valid_form(&source.form()) {
            return Err(Error::Definition);
        }
        Ok(source)
    }

    fn valid(&self) -> bool {
        let disk = self.format == Format::Disk;
        let mut selectors = BTreeSet::new();
        let valid_reader = if disk {
            (self.program == Path::new("/bin/df")
                || (cfg!(target_os = "linux") && self.program == Path::new("/usr/bin/df")))
                && match &self.mount {
                    Some(mount) => {
                        self.args.len() == 2
                            && self.args[0] == "-Pk"
                            && Path::new(mount).is_absolute()
                            && !mount.chars().any(char::is_control)
                    }
                    None => self.args == ["-Pk", runner::MOUNT],
                }
                && self.working_dir == "/"
                && self.reader == "df-posix-k-v1"
        } else {
            self.reader == "custom-v1" && self.volume == (0, 0) && self.mount.is_none()
        };
        valid_reader
            && valid_form(&self.form())
            && valid_id(&self.connection_id, "cmd")
            && label(&self.operation_id)
            && (1..=self.revision).contains(&self.execution_revision)
            && self.sha256.len() == 64
            && self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            && self.environment == "minimal-c-v1"
            && (1..=32).contains(&self.fields.len())
            && self.fields.iter().all(|field| {
                valid_id(&field.field_id, "field")
                    && selectors.insert(&field.selector)
                    && if disk {
                        matches!(
                            (field.selector.as_str(), field.unit.as_str()),
                            (super::USED, "%") | (super::AVAILABLE, "GiB")
                        )
                    } else {
                        field.unit.len() <= 32
                            && !field.unit.chars().any(char::is_control)
                            && serde_json::from_str(&field.selector)
                                .is_ok_and(crate::api_sources::command_path)
                    }
            })
    }
}

fn is_disk(f: &Format) -> bool {
    *f == Format::Disk
}

pub(super) fn valid_form(f: &Form) -> bool {
    let clean = |s: &str| !s.chars().any(char::is_control);
    label(&f.name)
        && (10..=86400).contains(&f.interval_seconds)
        && (1..=10).contains(&f.timeout_seconds)
        && f.timeout_seconds < f.interval_seconds
        && f.args.len() <= 64
        && f.args.iter().all(|a| clean(a))
        && f.program.len() + f.working_dir.len() + f.args.iter().map(String::len).sum::<usize>()
            <= 16384
        && clean(&f.program)
        && clean(&f.working_dir)
        && Path::new(&f.working_dir).is_absolute()
        && f.folder.as_ref().is_none_or(|folder| {
            f.format == Format::Disk
                && folder.len() <= 4096
                && clean(folder)
                && Path::new(folder).is_absolute()
        })
        && (f.format == Format::Disk || Path::new(&f.program).is_absolute())
        && !matches!(&f.format,Format::Number{suffix} if suffix.len()>32 || !clean(suffix))
}

impl Store {
    pub fn load(dir: &Path) -> Result<Self> {
        let Some(bytes) = source_store::private_read(dir, FILE)? else {
            return Ok(Self {
                schema_version: 1,
                revision: 0,
                sources: vec![],
            });
        };
        let store: Self = serde_json::from_slice(&bytes).map_err(|_| Error::Store)?;
        store.validate().map_err(|_| Error::Store)?;
        Ok(store)
    }

    fn validate(&self) -> Result<()> {
        let mut ids = BTreeSet::new();
        let mut operations = BTreeSet::new();
        if self.schema_version != 1
            || self.sources.len() > 32
            || self.sources.iter().any(|s| {
                !s.valid()
                    || s.revision > self.revision
                    || !ids.insert(&s.connection_id)
                    || !operations.insert(&s.operation_id)
                    || s.fields.iter().any(|f| !ids.insert(&f.field_id))
            })
        {
            return Err(Error::Definition);
        }
        Ok(())
    }

    pub(super) fn commit(&mut self, dir: &Path, mut next: Self) -> Result<()> {
        next.revision = self.revision.checked_add(1).ok_or(Error::Conflict)?;
        next.validate()?;
        let directory = source_store::lock(dir)?;
        if *self != Self::load(dir)? {
            return Err(Error::Conflict);
        }
        source_store::private_write(dir, FILE, &next)?;
        *self = next;
        directory.sync_all().map_err(|_| Error::Store)
    }

    fn create_disk(
        &mut self,
        dir: &Path,
        expected: u64,
        operation_id: String,
        name: String,
        capture: impl FnOnce(String, String) -> Result<Source>,
    ) -> Result<String> {
        if let Some(prior) = self.sources.iter().find(|s| s.operation_id == operation_id) {
            if prior.name != name {
                return Err(Error::Conflict);
            }
            return Ok(prior.connection_id.clone());
        }
        if self.revision != expected {
            return Err(Error::Conflict);
        }
        if !label(&name) || !label(&operation_id) || self.sources.len() >= 32 {
            return Err(Error::Definition);
        }
        let source = capture(operation_id, name)?;
        let saved = source.connection_id.clone();
        let mut next = self.clone();
        next.sources.push(source);
        self.commit(dir, next)?;
        Ok(saved)
    }

    fn configure(&mut self, dir: &Path, edit: Settings) -> Result<()> {
        if self.revision != edit.expected_revision {
            return Err(Error::Conflict);
        }
        let mut next = self.clone();
        let s = next
            .sources
            .iter_mut()
            .find(|s| s.connection_id == edit.connection_id && s.revision == edit.source_revision)
            .ok_or(Error::Conflict)?;
        s.revision = s.revision.checked_add(1).ok_or(Error::Conflict)?;
        s.name = edit.name;
        if (s.interval_seconds, s.timeout_seconds) != (edit.interval_seconds, edit.timeout_seconds)
        {
            s.interval_seconds = edit.interval_seconds;
            s.timeout_seconds = edit.timeout_seconds;
            s.execution_revision = s.execution_revision.checked_add(1).ok_or(Error::Conflict)?;
        }
        self.commit(dir, next)
    }
}

// Hardware-free storage harness, analogous to api-dev. No runtime discovery,
// command string, path argument for an executable, or live operation.
#[derive(Args, Debug)]
pub struct Options {
    #[arg(long)]
    state_dir: PathBuf,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand, Debug)]
enum Action {
    List,
    SaveDisk {
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        operation_id: String,
        #[arg(long, default_value = "Disk utilization")]
        name: String,
    },
    Configure(Settings),
    /// Print a v5 setup for an existing local definition, without selecting it.
    Setup {
        connection_id: String,
    },
}

#[derive(Args, Debug)]
struct Settings {
    #[arg(long)]
    expected_revision: u64,
    #[arg(long)]
    source_revision: u64,
    #[arg(long)]
    connection_id: String,
    #[arg(long)]
    name: String,
    #[arg(long)]
    interval_seconds: u64,
    #[arg(long)]
    timeout_seconds: u64,
}

pub fn run(opts: Options) -> std::result::Result<(), crate::ownership::Error> {
    let dir = &opts.state_dir;
    let mut store = Store::load(dir)?;
    let mut saved = None;
    match opts.action {
        Action::List => {}
        Action::SaveDisk {
            expected_revision,
            operation_id,
            name,
        } => {
            saved = Some(store.create_disk(
                dir,
                expected_revision,
                operation_id,
                name,
                Source::disk,
            )?);
        }
        Action::Configure(settings) => store.configure(dir, settings)?,
        Action::Setup { connection_id } => {
            let source = store
                .sources
                .iter()
                .find(|s| s.connection_id == connection_id)
                .ok_or(Error::Conflict)?;
            let (mut doc, mut used) = super::meter()?;
            doc.id = id("setup")?;
            doc.name = source.name.clone();
            used.connection_id = connection_id;
            used.field_id = source
                .fields
                .iter()
                .find(|f| f.selector == super::USED)
                .ok_or(Error::Definition)?
                .field_id
                .clone();
            doc.field_signals.push(used);
            doc.schema_version = doc.minimum_schema_version();
            doc.validate()?;
            println!("{}", serde_json::to_string_pretty(&doc)?);
            return Ok(());
        }
    }
    let sources = store
        .sources
        .iter()
        .map(|s| {
            serde_json::json!({
                "connection_id":s.connection_id,"name":s.name,"revision":s.revision,
                "execution_revision":s.execution_revision,"fields":s.fields,"enabled":false,
                "interval_seconds":s.interval_seconds,"timeout_seconds":s.timeout_seconds,
            })
        })
        .collect::<Vec<_>>();
    println!(
        "{}",
        serde_json::json!({"revision":store.revision,"sources":sources,"saved":saved})
    );
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/fixtures/command_sources.rs"]
mod fixtures;

#[cfg(test)]
pub(super) fn fixture_disk(operation_id: String, name: String) -> Result<Source> {
    let mut store: Store = serde_json::from_value(fixtures::command_store()).unwrap();
    let mut source = store.sources.remove(0);
    source.connection_id = id("cmd")?;
    source.operation_id = operation_id;
    source.name = name;
    for field in &mut source.fields {
        field.field_id = id("field")?;
    }
    Ok(source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt, symlink};

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(id("ug-commands").unwrap());
            fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn independent_metadata_and_execution_revisions_with_compare_and_swap() {
        let temp = Temp::new();
        let dir = &temp.0;
        for name in ["connections.json", "api-sources.json", "api-cooldowns.json"] {
            fs::write(dir.join(name), b"untouched").unwrap();
        }
        let mut store = Store::load(dir).unwrap();
        let id = store
            .create_disk(dir, 0, "operation".into(), "Data".into(), fixture_disk)
            .unwrap();
        let file = dir.join(FILE);
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let saved = fs::read(&file).unwrap();
        let no_capture =
            |_, _| panic!("retry or stale creation must resolve before capturing identity");
        assert_eq!(
            store
                .create_disk(dir, 0, "operation".into(), "Data".into(), no_capture)
                .unwrap(),
            id
        );
        assert!(matches!(
            store.create_disk(dir, 0, "second".into(), "Data".into(), no_capture),
            Err(Error::Conflict)
        ));
        assert_eq!(fs::read(&file).unwrap(), saved);
        let mut stale = store.clone();
        let edit = |revision, interval_seconds| Settings {
            expected_revision: revision,
            source_revision: revision,
            connection_id: id.clone(),
            name: "Local disk".into(),
            interval_seconds,
            timeout_seconds: 3,
        };
        store.configure(dir, edit(1, 60)).unwrap();
        assert!(matches!(
            stale.configure(dir, edit(1, 30)),
            Err(Error::Conflict)
        ));
        assert_eq!(store.sources[0].execution_revision, 1);
        assert_eq!(store.sources[0].revision, 2);
        assert!(store.configure(dir, edit(2, 9)).is_err());
        assert!(
            store
                .configure(
                    dir,
                    Settings {
                        timeout_seconds: 10,
                        ..edit(2, 10)
                    }
                )
                .is_err()
        );
        assert!(
            store
                .configure(
                    dir,
                    Settings {
                        source_revision: 1,
                        ..edit(2, 30)
                    }
                )
                .is_err()
        );
        assert_eq!(Store::load(dir).unwrap(), store);
        store.configure(dir, edit(2, 30)).unwrap();
        assert_eq!(store.sources[0].execution_revision, 2);
        assert_eq!(store.sources[0].revision, 3);
        assert_eq!(store.sources[0].fields, stale.sources[0].fields);
        assert_eq!(Store::load(dir).unwrap(), store);
        for name in ["connections.json", "api-sources.json", "api-cooldowns.json"] {
            assert_eq!(fs::read(dir.join(name)).unwrap(), b"untouched");
        }
    }

    #[test]
    fn reject_unsafe_or_malformed_private_state_without_overwriting_it() {
        use serde_json::json;
        let temp = Temp::new();
        let dir = &temp.0;
        let mut store = Store::load(dir).unwrap();
        store
            .create_disk(dir, 0, "first".into(), "Disk".into(), fixture_disk)
            .unwrap();
        let file = dir.join(FILE);
        let original = fs::read(&file).unwrap();
        let wire: serde_json::Value = serde_json::from_slice(&original).unwrap();
        for (key, value) in [
            ("program", json!("/bin/sh")),
            ("args", json!(["-Pk", "/private"])),
            ("environment", json!({"TOKEN":"secret"})),
            ("stdout", json!("text")),
            ("enabled", json!(true)),
            ("approved", json!(true)),
            ("grant", json!(false)),
            ("execution_revision", json!(2)),
            ("sha256", json!("bad")),
            ("timeout_seconds", json!(11)),
            ("reader", json!("custom")),
        ] {
            let mut malformed = wire.clone();
            malformed["sources"][0][key] = value;
            fs::write(&file, malformed.to_string()).unwrap();
            assert!(Store::load(dir).is_err(), "{key}");
        }
        let mut duplicate = wire.clone();
        duplicate["sources"][0]["fields"][1]["field_id"] =
            wire["sources"][0]["fields"][0]["field_id"].clone();
        fs::write(&file, duplicate.to_string()).unwrap();
        assert!(Store::load(dir).is_err());
        fs::write(&file, vec![b' '; 256 * 1024 + 1]).unwrap();
        assert!(Store::load(dir).is_err());
        fs::write(&file, &original).unwrap();
        let other = dir.join("copy");
        fs::hard_link(&file, &other).unwrap();
        assert!(Store::load(dir).is_err());
        fs::remove_file(&file).unwrap();
        symlink(&other, &file).unwrap();
        assert!(Store::load(dir).is_err());
        assert!(matches!(
            store.create_disk(dir, 1, "next".into(), "Disk".into(), fixture_disk),
            Err(Error::Store)
        ));
        assert_eq!(fs::read(&other).unwrap(), original);
        fs::rename(&other, &file).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(Store::load(dir).is_err());
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(Store::load(dir).is_err());
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
        symlink(dir, &other).unwrap();
        assert!(Store::load(&other).is_err());
        assert_eq!(Store::load(dir).unwrap(), store);
    }
}
