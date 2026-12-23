use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use raica_domain::{ConnectionId, Error, PasswordHome, PasswordUpdate, Refusal, Result};
use serde::{Deserialize, Serialize};

use crate::{
    files::{read_json, remove, write_json},
    keyring::{Keyring, KeyringError},
};

const PLAIN: &str = "secrets.json";
const BACKUP: &str = "secrets.json.bak";
const INDEX: &str = "keyring.json";

type Passwords = BTreeMap<String, String>;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Index {
    stored: BTreeSet<String>,
    forget: BTreeSet<String>,
}

pub(crate) struct Vault {
    plain: PathBuf,
    backup: PathBuf,
    index: PathBuf,
    keyring: Arc<dyn Keyring>,
    working: Mutex<()>,
}

fn unreachable(error: KeyringError) -> Error {
    let reason = match error {
        KeyringError::Absent => "no keyring service is running".into(),
        KeyringError::Unreachable(reason) => reason,
    };
    Error::Refused(Refusal::KeyringUnreachable(reason))
}

fn drop_from(path: &Path, id: &str) -> Result<()> {
    let mut passwords: Passwords = read_json(path)?;
    if passwords.remove(id).is_none() {
        return Ok(());
    }
    if passwords.is_empty() {
        remove(path)
    } else {
        write_json(path, &passwords)
    }
}

impl Vault {
    pub(crate) fn new(root: &Path, keyring: Arc<dyn Keyring>) -> Self {
        Self {
            plain: root.join(PLAIN),
            backup: root.join(BACKUP),
            index: root.join(INDEX),
            keyring,
            working: Mutex::new(()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.working.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn index(&self) -> Result<Index> {
        read_json(&self.index)
    }

    fn write_and_confirm(&self, id: &str, password: &str) -> std::result::Result<(), KeyringError> {
        self.keyring.write(id, password)?;
        match self.keyring.read(id)? {
            Some(kept) if kept == password => Ok(()),
            _ => Err(KeyringError::Unreachable(
                "the password could not be read back".into(),
            )),
        }
    }

    pub(crate) fn home(&self) -> Result<PasswordHome> {
        Ok(match self.keyring.check() {
            Ok(()) => PasswordHome::Keyring,
            Err(KeyringError::Absent) if self.index()?.stored.is_empty() => PasswordHome::File,
            Err(_) => PasswordHome::Unreachable,
        })
    }

    pub(crate) fn read(&self, id: ConnectionId) -> Result<Option<String>> {
        let _working = self.lock();
        let id = id.0.to_string();
        let mut plain: Passwords = read_json(&self.plain)?;
        if let Some(password) = plain.remove(&id) {
            return Ok(Some(password));
        }
        if !self.index()?.stored.contains(&id) {
            return Ok(None);
        }
        match self.keyring.read(&id).map_err(unreachable)? {
            Some(password) => Ok(Some(password)),
            None => Ok(read_json::<Passwords>(&self.backup)?.remove(&id)),
        }
    }

    pub(crate) fn update(&self, id: ConnectionId, update: &PasswordUpdate) -> Result<()> {
        let _working = self.lock();
        let id = id.0.to_string();
        match update {
            PasswordUpdate::Keep => Ok(()),
            PasswordUpdate::Set(password) => self.set(&id, password),
            PasswordUpdate::Clear => self.clear(&id),
        }
    }

    fn set(&self, id: &str, password: &str) -> Result<()> {
        let mut index = self.index()?;
        match self.write_and_confirm(id, password) {
            Ok(()) => {
                index.stored.insert(id.into());
                index.forget.remove(id);
                write_json(&self.index, &index)?;
                drop_from(&self.plain, id)?;
                drop_from(&self.backup, id)
            }
            Err(KeyringError::Absent) if index.stored.is_empty() => {
                let mut plain: Passwords = read_json(&self.plain)?;
                plain.insert(id.into(), password.into());
                write_json(&self.plain, &plain)?;
                drop_from(&self.backup, id)
            }
            Err(error) => Err(unreachable(error)),
        }
    }

    fn clear(&self, id: &str) -> Result<()> {
        drop_from(&self.plain, id)?;
        drop_from(&self.backup, id)?;
        let mut index = self.index()?;
        if index.stored.remove(id) {
            if self.keyring.remove(id).is_err() {
                index.forget.insert(id.into());
            }
            write_json(&self.index, &index)?;
        }
        Ok(())
    }

    pub(crate) fn settle(&self) -> Result<()> {
        let _working = self.lock();
        self.forget_removed()?;
        self.drop_confirmed_backup()?;
        self.migrate()
    }

    fn forget_removed(&self) -> Result<()> {
        let mut index = self.index()?;
        let waiting = index.forget.len();
        index.forget.retain(|id| self.keyring.remove(id).is_err());
        if index.forget.len() != waiting {
            write_json(&self.index, &index)?;
        }
        Ok(())
    }

    fn drop_confirmed_backup(&self) -> Result<()> {
        let backup: Passwords = read_json(&self.backup)?;
        let confirmed = !backup.is_empty()
            && backup.iter().all(|(id, password)| {
                self.keyring
                    .read(id)
                    .is_ok_and(|kept| kept.as_ref() == Some(password))
            });
        if confirmed {
            remove(&self.backup)?;
        }
        Ok(())
    }

    fn migrate(&self) -> Result<()> {
        let plain: Passwords = read_json(&self.plain)?;
        if plain.is_empty() {
            return Ok(());
        }
        for (id, password) in &plain {
            match self.write_and_confirm(id, password) {
                Ok(()) => {}
                Err(KeyringError::Absent) => return Ok(()),
                Err(error) => return Err(unreachable(error)),
            }
        }
        let mut backup: Passwords = read_json(&self.backup)?;
        let mut index = self.index()?;
        for (id, password) in plain {
            index.stored.insert(id.clone());
            index.forget.remove(&id);
            backup.insert(id, password);
        }
        write_json(&self.backup, &backup)?;
        write_json(&self.index, &index)?;
        remove(&self.plain)
    }
}
