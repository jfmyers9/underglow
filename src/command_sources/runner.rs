//! Launch only a fixed preset or a verified, reviewed execution. File checks,
//! spawn, reads, termination and reaping run on the one-shot worker.
use super::output::Output;
use super::readers::{self, Disk, ReadError, TextLimits};
use super::store::{self, Source, Store};
use crate::child_process::Process;
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use underglow::control::command::Format;

#[cfg(target_os = "macos")]
pub(super) const MOUNT: &str = "/System/Volumes/Data";
#[cfg(not(target_os = "macos"))]
pub(super) const MOUNT: &str = "/";
const TIMEOUT: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(5);

#[derive(Debug, Eq, PartialEq, thiserror::Error)]
pub(super) enum Error {
    #[error("live disk reads are disabled in simulation and CI")]
    Disabled,
    #[error("could not verify the program, directory or target volume")]
    Identity,
    #[error("could not run the program or read its output")]
    Io,
    #[error("program exited unsuccessfully ({})", .0.map_or_else(||"signal".into(), |code|format!("exit {code}")))]
    Exit(Option<i32>),
    #[error("command cancelled")]
    Cancelled,
    #[error("command timed out")]
    Timeout,
    #[error(transparent)]
    Output(#[from] ReadError),
}

struct Deadline<'a> {
    limit: Duration,
    cancelled: &'a AtomicBool,
    elapsed: &'a dyn Fn() -> Duration,
}

impl Deadline<'_> {
    fn check(&self) -> Result<(), Error> {
        if self.cancelled.load(Ordering::Acquire) {
            Err(Error::Cancelled)
        } else if (self.elapsed)() >= self.limit {
            Err(Error::Timeout)
        } else {
            Ok(())
        }
    }
}

trait Runner {
    fn read_output(&self, deadline: &Deadline<'_>) -> Result<Vec<u8>, Error>;
}

fn sample(runner: &impl Runner, deadline: &Deadline<'_>) -> Result<Disk, Error> {
    deadline.check()?;
    let bytes = runner.read_output(deadline)?;
    deadline.check()?;
    let disk = readers::disk(&bytes, MOUNT)?;
    deadline.check()?;
    Ok(disk)
}

pub(super) fn live(cancelled: Arc<AtomicBool>) -> Result<Disk, Error> {
    if crate::sdk::hardware_disabled() || std::env::var_os("CI").is_some() {
        return Err(Error::Disabled);
    }
    let start = Instant::now();
    let (tx, rx) = mpsc::sync_channel(1);
    let stop = cancelled.clone();
    thread::Builder::new()
        .name("disk-sample".into())
        .spawn(move || {
            let deadline = Deadline {
                limit: TIMEOUT,
                cancelled: &stop,
                elapsed: &|| start.elapsed(),
            };
            let _ = tx.send(sample(&ReviewedProgram(None), &deadline));
        })
        .map_err(|_| Error::Io)?;
    let deadline = Deadline {
        limit: TIMEOUT,
        cancelled: &cancelled,
        elapsed: &|| start.elapsed(),
    };
    loop {
        let result = rx.recv_timeout(POLL);
        if let Err(reason) = deadline.check() {
            // Allow normal group cleanup, but never hang the CLI on a stuck
            // kernel operation. No worker can publish after this receiver goes.
            if result.is_err() {
                let _ = rx.recv_timeout(Duration::from_millis(250));
            }
            return Err(reason);
        }
        match result {
            Ok(value) => return value,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Error::Io),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

struct ReviewedProgram<'a>(Option<(&'a Path, &'a Source)>);

pub(super) fn simulated() -> bool {
    cfg!(test) || crate::sdk::hardware_disabled() || std::env::var_os("CI").is_some()
}

pub(super) fn reviewed(
    dir: &Path,
    source: &Source,
    start: Instant,
    cancelled: &AtomicBool,
) -> Result<Output, Error> {
    let deadline = Deadline {
        limit: Duration::from_secs(source.timeout_seconds),
        cancelled,
        elapsed: &|| start.elapsed(),
    };
    deadline.check()?;
    if simulated() {
        return Ok(Output::example(&source.format)?);
    }
    let bytes = ReviewedProgram(Some((dir, source))).read_output(&deadline)?;
    deadline.check()?;
    let output = Output::read(source, &bytes)?;
    deadline.check()?;
    Ok(output)
}

pub(super) fn unchanged(source: &Source) -> Result<(), Error> {
    // Recorded samples have no host executable or mount to verify.
    if simulated() {
        return Ok(());
    }
    if source.format == Format::Disk
        && (source.program != df_path()? || disk_identity(Some(source))? != source.volume)
    {
        return Err(Error::Identity);
    }
    if source.format != Format::Disk {
        let cwd = Path::new(&source.working_dir);
        if !cwd.is_dir() || cwd.canonicalize().map_err(|_| Error::Identity)? != cwd {
            return Err(Error::Identity);
        }
    }
    source.executable.check_path(&source.program)
}

pub(super) fn df_path() -> Result<PathBuf, Error> {
    #[cfg(target_os = "macos")]
    let path = Path::new("/bin/df");
    #[cfg(not(target_os = "macos"))]
    let path = if Path::new("/usr/bin/df")
        .try_exists()
        .map_err(|_| Error::Identity)?
    {
        Path::new("/usr/bin/df")
    } else {
        Path::new("/bin/df")
    };
    let canonical = path.canonicalize().map_err(|_| Error::Identity)?;
    if canonical != path && !(cfg!(target_os = "linux") && canonical == Path::new("/usr/bin/df")) {
        return Err(Error::Identity);
    }
    for ancestor in canonical.ancestors().skip(1) {
        let dir = ancestor.symlink_metadata().map_err(|_| Error::Identity)?;
        if !dir.is_dir() || dir.uid() != 0 || dir.mode() & 0o022 != 0 {
            return Err(Error::Identity);
        }
    }
    Ok(canonical)
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FileIdentity {
    device: u64,
    inode: u64,
    changed: (i64, i64),
}

pub(super) fn open_custom(path: &Path) -> Result<(File, FileIdentity), Error> {
    use std::os::unix::fs::OpenOptionsExt;
    // No FIFO/device reads. Refuse set-id images and writable path components.
    let trusted = |m: &Metadata| m.mode() & 0o022 == 0 && (m.uid() == 0 || m.uid() == uid());
    if !path.is_absolute() || path.canonicalize().map_err(|_| Error::Identity)? != path {
        return Err(Error::Identity);
    }
    for p in path.ancestors().skip(1) {
        let m = p.symlink_metadata().map_err(|_| Error::Identity)?;
        if !m.is_dir() || !trusted(&m) {
            return Err(Error::Identity);
        }
    }
    if !path
        .symlink_metadata()
        .map_err(|_| Error::Identity)?
        .is_file()
    {
        return Err(Error::Identity);
    }
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| Error::Identity)?;
    let m = file.metadata().map_err(|_| Error::Identity)?;
    if !m.is_file() || !trusted(&m) || m.mode() & 0o6000 != 0 || m.mode() & 0o111 == 0 {
        return Err(Error::Identity);
    }
    Ok((file, FileIdentity::from_metadata(&m)))
}
fn uid() -> u32 {
    // SAFETY: geteuid returns the current effective user ID without arguments.
    unsafe { libc::geteuid() }
}

impl FileIdentity {
    pub(super) fn example() -> Self {
        Self {
            device: 0,
            inode: 0,
            changed: (0, 0),
        }
    }
    fn from_metadata(file: &Metadata) -> Self {
        Self {
            device: file.dev(),
            inode: file.ino(),
            changed: (file.ctime(), file.ctime_nsec()),
        }
    }

    pub(super) fn check_path(&self, path: &Path) -> Result<(), Error> {
        let meta = path.symlink_metadata().map_err(|_| Error::Identity)?;
        if !meta.is_file() || Self::from_metadata(&meta) != *self {
            return Err(Error::Identity);
        }
        Ok(())
    }
}

pub(super) fn executable_id(file: Metadata) -> Result<FileIdentity, Error> {
    if !file.is_file() || file.uid() != 0 || file.mode() & 0o6022 != 0 || file.mode() & 0o111 == 0 {
        return Err(Error::Identity);
    }
    Ok(FileIdentity::from_metadata(&file))
}

pub(super) fn volume_id() -> Result<(u64, u64), Error> {
    directory_id(MOUNT)
}
pub(super) fn directory_id(path: &str) -> Result<(u64, u64), Error> {
    let meta = fs::symlink_metadata(path).map_err(|_| Error::Identity)?;
    if !meta.is_dir() {
        return Err(Error::Identity);
    }
    Ok((meta.dev(), meta.ino()))
}

// Inspect the selected directory, never its contents. On macOS the mount
// name returned by statfs also accounts for APFS firmlinks under /Users.
#[cfg(target_os = "macos")]
pub(super) fn mount_for(folder: &str) -> Result<String, Error> {
    use std::ffi::{CStr, CString};
    directory_id(folder)?;
    let name = CString::new(folder).map_err(|_| Error::Identity)?;
    let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: name is NUL-terminated and statfs initializes info on success.
    let data = unsafe {
        if libc::statfs(name.as_ptr(), info.as_mut_ptr()) != 0 {
            return Err(Error::Identity);
        }
        info.assume_init()
    };
    if data.f_flags & libc::MNT_LOCAL as u32 == 0 {
        return Err(Error::Identity);
    }
    let bytes = data.f_mntonname.map(|c| c as u8);
    CStr::from_bytes_until_nul(&bytes)
        .ok()
        .and_then(|s| s.to_str().ok())
        .map(str::to_owned)
        .ok_or(Error::Identity)
}

#[cfg(not(target_os = "macos"))]
pub(super) fn mount_for(folder: &str) -> Result<String, Error> {
    let device = directory_id(folder)?.0;
    let mut mount = Path::new(folder);
    while let Some(parent) = mount.parent() {
        if parent.metadata().map_err(|_| Error::Identity)?.dev() != device {
            break;
        }
        mount = parent;
    }
    mount.to_str().map(str::to_owned).ok_or(Error::Identity)
}

fn disk_identity(source: Option<&Source>) -> Result<(u64, u64), Error> {
    if let Some(s) = source
        && let Some(mount) = &s.mount
    {
        let folder = s.args.get(1).ok_or(Error::Identity)?;
        if Path::new(folder)
            .canonicalize()
            .map_err(|_| Error::Identity)?
            != Path::new(folder)
            || mount_for(folder)? != *mount
        {
            return Err(Error::Identity);
        }
        return directory_id(mount);
    }
    volume_id()
}

fn configure(command: &mut Command) {
    command.args(["-Pk", MOUNT]).current_dir("/");
    environment(command);
}
fn environment(command: &mut Command) {
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LANG", "C")
        .env("LC_ALL", "C");
}

fn pinned_command(path: &Path, _file: &File) -> Command {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        use std::os::unix::process::CommandExt;
        // The open descriptor survives fork and closes on successful exec.
        // Fail closed if procfs is unavailable.
        let mut cmd = Command::new(format!("/proc/self/fd/{}", _file.as_raw_fd()));
        cmd.arg0(path);
        cmd
    }
    #[cfg(not(target_os = "linux"))]
    Command::new(path)
}

impl Runner for ReviewedProgram<'_> {
    fn read_output(&self, deadline: &Deadline<'_>) -> Result<Vec<u8>, Error> {
        let reviewed = self.0.map(|(_, s)| s);
        let custom = reviewed.filter(|s| s.format != Format::Disk);
        let (path, file, identity, volume) = if let Some(s) = custom {
            if Path::new(&s.working_dir)
                .canonicalize()
                .map_err(|_| Error::Identity)?
                != Path::new(&s.working_dir)
            {
                return Err(Error::Identity);
            }
            let (file, identity) = open_custom(&s.program)?;
            (s.program.clone(), file, identity, (0, 0))
        } else {
            let path = df_path()?;
            let file = File::open(&path).map_err(|_| Error::Identity)?;
            let identity = executable_id(file.metadata().map_err(|_| Error::Identity)?)?;
            (path, file, identity, disk_identity(reviewed)?)
        };
        // Pin the checked file and serialize the final definition check and
        // launch with writers. Draft tests use only the engine-frozen form.
        let guard = if let Some((dir, source)) = self.0 {
            if volume != source.volume
                || path != source.program
                || identity != source.executable
                || store::fingerprint(&file).map_err(|_| Error::Identity)? != source.sha256
            {
                return Err(Error::Identity);
            }
            let guard = crate::source_store::lock(dir).map_err(|_| Error::Identity)?;
            if (!source.fields.is_empty()
                && !Store::load(dir)
                    .map_err(|_| Error::Identity)?
                    .sources
                    .iter()
                    .any(|s| source.same_execution(s)))
                || (custom.is_none() && volume != disk_identity(reviewed)?)
            {
                return Err(Error::Identity);
            }
            Some(guard)
        } else {
            None
        };
        let mut cmd = pinned_command(&path, &file);
        if let Some(s) = reviewed {
            cmd.args(&s.args).current_dir(&s.working_dir);
            environment(&mut cmd);
        } else {
            configure(&mut cmd);
        }
        identity.check_path(&path)?;
        deadline.check()?;
        let child = Process::spawn(cmd).map_err(|_| Error::Io)?;
        drop(guard);
        let bytes = collect(child, deadline)?;
        identity.check_path(&path)?;
        if custom.is_none() && volume != disk_identity(reviewed)? {
            return Err(Error::Identity);
        }
        Ok(bytes)
    }
}

// The Process guard closes stdout, signals the owned group and waits on every
// error path. EOF alone does not establish success, nor does a zero exit alone.
fn collect(mut child: Process, deadline: &Deadline<'_>) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    let mut limits = TextLimits::default();
    let mut buffer = [0; 8192];
    let mut eof = false;
    loop {
        deadline.check()?;
        if let Some(status) = child.try_reap().map_err(|_| Error::Io)? {
            if !status.success() {
                return Err(Error::Exit(status.code()));
            }
            if eof {
                return Ok(bytes);
            }
        }
        if !eof {
            match child.stdout().ok_or(Error::Io)?.read(&mut buffer) {
                Ok(0) => eof = true,
                Ok(n) => {
                    limits.accept(&buffer[..n])?;
                    bytes.extend_from_slice(&buffer[..n]);
                    continue;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => return Err(Error::Io),
            }
        }
        if !child.reaped() || !eof {
            thread::sleep(POLL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::DirBuilderExt;
    use std::os::unix::process::CommandExt;

    struct Recording<'a> {
        calls: Cell<usize>,
        clock: &'a Cell<Duration>,
        duration: Duration,
    }

    impl Runner for Recording<'_> {
        fn read_output(&self, _: &Deadline<'_>) -> Result<Vec<u8>, Error> {
            self.calls.set(self.calls.get() + 1);
            self.clock.set(self.clock.get() + self.duration);
            Ok(format!(
                "Filesystem 1024-blocks Used Available Capacity Mounted on\ndev 1 1 0 100% {MOUNT}"
            )
            .into_bytes())
        }
    }

    #[test]
    fn no_demand_after_cancellation_and_no_late_results() {
        let clock = Cell::new(Duration::ZERO);
        let stop = AtomicBool::new(true);
        let deadline = Deadline {
            limit: TIMEOUT,
            cancelled: &stop,
            elapsed: &|| clock.get(),
        };
        let mut fake = Recording {
            calls: Cell::default(),
            clock: &clock,
            duration: TIMEOUT,
        };
        assert_eq!(sample(&fake, &deadline), Err(Error::Cancelled));
        assert_eq!(fake.calls.get(), 0);
        stop.store(false, Ordering::Release);
        assert_eq!(sample(&fake, &deadline), Err(Error::Timeout));
        assert_eq!(sample(&fake, &deadline), Err(Error::Timeout));
        assert_eq!(fake.calls.get(), 1);
        clock.set(Duration::ZERO);
        fake.duration = Duration::from_millis(5);
        sample(&fake, &deadline).unwrap();
        assert_eq!(fake.calls.get(), 2);
    }

    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fixture() -> Fixture {
        let dir = std::env::temp_dir().join(format!(
            "underglow-child-{}-{}",
            std::process::id(),
            getrandom::u64().unwrap()
        ));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let fixture = Fixture(dir);
        assert!(
            Command::new("cc")
                .arg(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/tests/fixtures/commands/child.c"
                ))
                .arg("-o")
                .arg(fixture.0.join("child"))
                .status()
                .unwrap()
                .success()
        );
        fixture
    }

    #[test]
    fn bounded_process_group_lifecycle_and_executable_identity() {
        let fixture = fixture();
        let path = fixture.0.join("child");
        let file = File::open(&path).unwrap();
        assert!(executable_id(fixture.0.metadata().unwrap()).is_err());
        let identity = FileIdentity::from_metadata(&file.metadata().unwrap());
        identity.check_path(&path).unwrap();
        let other = fixture.0.join("other");
        fs::write(&other, b"replacement").unwrap();
        assert_eq!(identity.check_path(&other), Err(Error::Identity));
        #[cfg(target_os = "linux")]
        {
            // Even if the name is replaced, the original ELF file runs.
            fs::rename(&path, fixture.0.join("original")).unwrap();
            fs::rename(&other, &path).unwrap();
            assert_eq!(identity.check_path(&path), Err(Error::Identity));
        }
        for mode in ["ok", "fail", "overflow", "no-eof", "hang", "closed"] {
            let mut cmd = pinned_command(&path, &file);
            cmd.arg0(mode).env("UG_TEST_SECRET", "must disappear");
            configure(&mut cmd);
            // The fixture checks that the verified executable descriptor
            // closed at exec, including on Linux where it selects the image.
            cmd.env("UG_PROBE_FD", file.as_raw_fd().to_string());
            let mut child = Process::spawn(cmd).unwrap();
            let pid = child.id() as i32;
            let mut peer = child.stdout().unwrap().try_clone().unwrap();
            let stop = AtomicBool::new(false);
            let start = Instant::now();
            let elapsed = || {
                let elapsed = start.elapsed();
                if elapsed >= Duration::from_millis(100) {
                    if mode == "hang" {
                        stop.store(true, Ordering::Release);
                    }
                    if mode == "closed" {
                        return TIMEOUT;
                    }
                }
                elapsed
            };
            let result = collect(
                child,
                &Deadline {
                    limit: TIMEOUT,
                    cancelled: &stop,
                    elapsed: &elapsed,
                },
            );
            match mode {
                "fail" => assert!(matches!(result, Err(Error::Exit(Some(_))))),
                "overflow" => assert_eq!(result, Err(Error::Output(ReadError::Limit))),
                "hang" => assert_eq!(result, Err(Error::Cancelled)),
                "closed" => assert_eq!(result, Err(Error::Timeout)),
                _ => {
                    readers::disk(&result.unwrap(), MOUNT).unwrap();
                }
            }
            // SAFETY: inspect only the direct child, with no status pointer.
            let waited = unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) };
            assert_eq!(waited, -1);
            assert_eq!(
                io::Error::last_os_error().raw_os_error(),
                Some(libc::ECHILD)
            );
            // Even a forked writer retaining the socket must be gone. Avoid a
            // flaky PID-existence assertion for zombies awaiting system init.
            let cleanup = Instant::now();
            loop {
                assert!(cleanup.elapsed() < Duration::from_secs(1), "{mode}");
                match peer.read(&mut [0; 8192]) {
                    Ok(0) => break,
                    Ok(_) => continue,
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(POLL),
                    Err(e) => panic!("{mode}: {e}"),
                }
            }
        }
    }
}
