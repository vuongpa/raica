use std::{
    fs, io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use raica_domain::{ConnectionId, Result, UndoId, UndoRecord, undo_expired};

use crate::files::{failure, find_json, remove, write_json};

const PRIVATE_FOLDER: u32 = 0o700;

pub(crate) struct UndoFolder(PathBuf);

struct Kept {
    path: PathBuf,
    saved_at: DateTime<Utc>,
    id: UndoId,
}

impl Kept {
    fn of(path: PathBuf) -> Option<Self> {
        let (saved, rest) = path.file_name()?.to_str()?.split_once('_')?;
        let (id, _) = rest.split_once('.')?;
        Some(Self {
            saved_at: DateTime::from_timestamp(saved.parse().ok()?, 0)?,
            id: UndoId::parse(id)?,
            path,
        })
    }

    fn whole(&self) -> bool {
        self.path
            .extension()
            .is_some_and(|extension| extension == "json")
    }
}

impl UndoFolder {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }

    fn files(&self) -> Result<Vec<Kept>> {
        let entries = match fs::read_dir(&self.0) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(failure(&self.0, error)),
        };
        Ok(entries
            .filter_map(|entry| Kept::of(entry.ok()?.path()))
            .collect())
    }

    fn remove_where(&self, goes: impl Fn(&Kept) -> bool) -> Result<()> {
        self.files()?
            .iter()
            .filter(|kept| goes(kept))
            .try_for_each(|kept| remove(&kept.path))
    }

    pub fn prune(&self, now: DateTime<Utc>) -> Result<()> {
        self.remove_where(|kept| undo_expired(kept.saved_at, now))
    }

    pub fn keep(&self, record: &UndoRecord) -> Result<()> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(PRIVATE_FOLDER)
            .create(&self.0)
            .map_err(|error| failure(&self.0, error))?;
        let name = format!("{}_{}.json", record.saved_at.timestamp(), record.id);
        write_json(&self.0.join(name), record)
    }

    pub fn find(&self, id: UndoId) -> Result<Option<UndoRecord>> {
        match self
            .files()?
            .iter()
            .find(|kept| kept.id == id && kept.whole())
        {
            Some(kept) => find_json(&kept.path),
            None => Ok(None),
        }
    }

    pub fn ids(&self) -> Result<Vec<UndoId>> {
        Ok(self
            .files()?
            .iter()
            .filter(|kept| kept.whole())
            .map(|kept| kept.id)
            .collect())
    }

    pub fn forget(&self, id: UndoId) -> Result<()> {
        self.remove_where(|kept| kept.id == id)
    }

    pub fn forget_connection(&self, connection: ConnectionId) -> Result<()> {
        let belongs = |path: &Path| {
            matches!(
                find_json::<UndoRecord>(path),
                Ok(Some(record)) if record.connection == connection
            )
        };
        self.remove_where(|kept| belongs(&kept.path))
    }
}
