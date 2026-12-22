//! Private, bounded source metadata. All writers lock the same runtime
//! directory. Reads never take the lock, so a mixed review acquires it once.
use serde::Serialize;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path as FsPath,
};

const LIMIT: usize = 256 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid or oversized source definition")]
    Definition,
    #[error("cannot read or update private source settings")]
    Store,
    #[error("source settings changed or are busy")]
    Conflict,
}
pub type Result<T> = std::result::Result<T, Error>;
pub fn id(prefix: &str) -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| Error::Store)?;
    Ok(format!("{prefix}-{:032x}", u128::from_be_bytes(bytes)))
}
pub fn valid_id(id: &str, prefix: &str) -> bool {
    id.strip_prefix(prefix)
        .and_then(|v| v.strip_prefix('-'))
        .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}
pub fn label(s: &str) -> bool {
    !s.is_empty() && s.trim() == s && s.len() <= 128 && !s.chars().any(char::is_control)
}

fn directory(dir: &FsPath) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(dir)
        .map_err(|_| Error::Store)?;
    let meta = file.metadata().map_err(|_| Error::Store)?;
    // SAFETY: geteuid reads the process identity and takes no arguments.
    if meta.mode() & 0o7777 != 0o700 || meta.uid() != unsafe { libc::geteuid() } {
        return Err(Error::Store);
    }
    Ok(file)
}

pub fn lock(dir: &FsPath) -> Result<File> {
    let directory = directory(dir)?;
    directory.try_lock().map_err(|_| Error::Conflict)?;
    Ok(directory)
}

pub fn private_read(dir: &FsPath, name: &str) -> Result<Option<Vec<u8>>> {
    read_bounded(dir, name, LIMIT)
}

pub fn read_bounded(dir: &FsPath, name: &str, limit: usize) -> Result<Option<Vec<u8>>> {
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
    if !meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o7777 != 0o600 || meta.uid() != owner
    {
        return Err(Error::Store);
    }
    let mut bytes = vec![];
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Store)?;
    if bytes.len() > limit {
        return Err(Error::Store);
    }
    Ok(Some(bytes))
}

pub fn private_write(dir: &FsPath, name: &str, value: &impl Serialize) -> Result<()> {
    write_bounded(dir, name, value, LIMIT)
}

pub fn write_bounded(dir: &FsPath, name: &str, value: &impl Serialize, limit: usize) -> Result<()> {
    let mut bytes = serde_json::to_vec(value).map_err(|_| Error::Definition)?;
    bytes.push(b'\n');
    if bytes.len() > limit {
        return Err(Error::Definition);
    }
    let tmp = dir.join(id(".source-tmp")?);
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
