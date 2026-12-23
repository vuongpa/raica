use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use raica_domain::{Error, Refusal, Result};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

const PRIVATE: u32 = 0o600;

pub(crate) fn failure(path: &Path, reason: impl std::fmt::Display) -> Error {
    Error::Storage(format!("{}: {reason}", path.display()))
}

fn read_optional(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(failure(path, error)),
    }
}

pub(crate) fn find_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match read_optional(path)? {
        Some(bytes) if !bytes.trim_ascii().is_empty() => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| failure(path, error)),
        _ => Ok(None),
    }
}

pub(crate) fn read_json<T: DeserializeOwned + Default>(path: &Path) -> Result<T> {
    Ok(find_json(path)?.unwrap_or_default())
}

pub(crate) struct Document {
    version: u64,
    bytes: Vec<u8>,
    pub value: Value,
}

pub(crate) fn find_versioned(path: &Path, supported: u64) -> Result<Option<Document>> {
    let Some(bytes) = read_optional(path)?.filter(|bytes| !bytes.trim_ascii().is_empty()) else {
        return Ok(None);
    };
    let value: Value = serde_json::from_slice(&bytes).map_err(|error| failure(path, error))?;
    let version = value.get("version").and_then(Value::as_u64).unwrap_or(1);
    if version > supported {
        return Err(Error::Refused(Refusal::NewerFile(
            path.display().to_string(),
        )));
    }
    Ok(Some(Document {
        version,
        bytes,
        value,
    }))
}

pub(crate) fn write_versioned<T: Serialize>(path: &Path, value: &T, version: u64) -> Result<()> {
    if let Some(old) = find_versioned(path, version)?
        && old.version < version
    {
        back_up(path, &old).map_err(|error| failure(path, error))?;
    }
    write_json(path, value)
}

fn back_up(path: &Path, old: &Document) -> io::Result<()> {
    for copy in 1.. {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        let suffix = match copy {
            1 => format!(".v{}.bak", old.version),
            _ => format!(".v{}-{copy}.bak", old.version),
        };
        name.push(suffix);
        let target = path.with_file_name(name);
        match fs::read(&target) {
            Ok(kept) if kept == old.bytes => break,
            Ok(_) => continue,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                replace(&target, &old.bytes)?;
                break;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

pub(crate) fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(failure(path, error)),
        _ => Ok(()),
    }
}

pub(crate) fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| failure(path, error))?;
    replace(path, &bytes).map_err(|error| failure(path, error))
}

fn temporary(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    path.with_file_name(name)
}

fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let staged = temporary(path);
    let written = stage(&staged, bytes).and_then(|()| fs::rename(&staged, path));
    if written.is_err() {
        let _ = fs::remove_file(&staged);
    }
    written
}

fn stage(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(PRIVATE)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

pub(crate) fn append_line<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let mut line = serde_json::to_vec(value).map_err(|error| failure(path, error))?;
    line.push(b'\n');
    append(path, &line).map_err(|error| failure(path, error))
}

fn append(path: &Path, line: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .mode(PRIVATE)
        .open(path)?;
    if !ends_with_newline(&mut file)? {
        file.write_all(b"\n")?;
    }
    file.write_all(line)
}

fn ends_with_newline(file: &mut File) -> io::Result<bool> {
    if file.metadata()?.len() == 0 {
        return Ok(true);
    }
    file.seek(SeekFrom::End(-1))?;
    let mut last = [0];
    file.read_exact(&mut last)?;
    Ok(last[0] == b'\n')
}

pub(crate) fn newest_lines<T: DeserializeOwned>(path: &Path, limit: usize) -> Result<Vec<T>> {
    let bytes = read_optional(path)?.unwrap_or_default();
    Ok(bytes
        .split(|byte| *byte == b'\n')
        .rev()
        .filter_map(|line| serde_json::from_slice(line).ok())
        .take(limit)
        .collect())
}
