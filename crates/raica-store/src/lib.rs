mod files;
mod foreign;
mod keyring;
mod scripts;
mod undo;
mod vault;
mod workspace;

use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use chrono::Utc;

use files::{append_line, failure, find_versioned, newest_lines, write_versioned};
pub use foreign::{dbeaver_data_sources, pgpass_file};
pub use keyring::{Keyring, KeyringError, system_keyring};
use raica_domain::{
    ConnectionId, ConnectionProfile, HistoryEntry, HistoryStore, PasswordHome, PasswordUpdate,
    ProfileStore, Result, ScriptFile, ScriptId, ScriptInfo, ScriptStore, UndoId, UndoRecord,
    UndoStore, Workspace, WorkspaceStore,
};
use scripts::ScriptFolder;
use serde::{Deserialize, Serialize};
use undo::UndoFolder;
use vault::Vault;
use workspace::{CurrentWorkspace, StoredWorkspace, WORKSPACE_VERSION};

const CONNECTIONS: &str = "connections.json";
const HISTORY: &str = "history.jsonl";
const WORKSPACE: &str = "workspace.json";
const SCRIPTS: &str = "scripts";
const UNDO: &str = "undo";

const CONNECTIONS_VERSION: u64 = 6;

#[derive(Serialize)]
struct CurrentConnections<'a> {
    version: u64,
    connections: &'a [ConnectionProfile],
}

#[derive(Deserialize)]
struct StoredConnections {
    connections: Vec<ConnectionProfile>,
}

pub struct FileStore {
    root: PathBuf,
    writing: Mutex<()>,
    vault: Vault,
}

impl FileStore {
    pub fn open(root: PathBuf, keyring: Arc<dyn Keyring>) -> Result<Self> {
        fs::create_dir_all(&root).map_err(|error| failure(&root, error))?;
        Ok(Self {
            vault: Vault::new(&root, keyring),
            root,
            writing: Mutex::new(()),
        })
    }

    pub fn settle_passwords(&self) -> Result<()> {
        self.vault.settle()
    }

    pub fn default_root() -> PathBuf {
        let home = std::env::var_os("HOME").unwrap_or_default();
        std::env::var_os("RAICA_CONFIG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(home).join(".config/raica"))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn write_profiles(&self, connections: &[ConnectionProfile]) -> Result<()> {
        let document = CurrentConnections {
            version: CONNECTIONS_VERSION,
            connections,
        };
        write_versioned(&self.path(CONNECTIONS), &document, CONNECTIONS_VERSION)
    }

    fn read_workspace(&self) -> Result<StoredWorkspace> {
        let path = self.path(WORKSPACE);
        match find_versioned(&path, WORKSPACE_VERSION)? {
            Some(document) => {
                serde_json::from_value(document.value).map_err(|error| failure(&path, error))
            }
            None => Ok(StoredWorkspace::default()),
        }
    }

    fn write_workspace(&self, workspace: &Workspace) -> Result<()> {
        let document = CurrentWorkspace::new(workspace);
        write_versioned(&self.path(WORKSPACE), &document, WORKSPACE_VERSION)
    }

    fn script_folder(&self) -> ScriptFolder {
        ScriptFolder::new(self.path(SCRIPTS))
    }

    fn undo_folder(&self) -> UndoFolder {
        UndoFolder::new(self.path(UNDO))
    }

    fn pruned_undo(&self) -> Result<UndoFolder> {
        let folder = self.undo_folder();
        folder.prune(Utc::now())?;
        Ok(folder)
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.writing.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ProfileStore for FileStore {
    fn profiles(&self) -> Result<Vec<ConnectionProfile>> {
        let path = self.path(CONNECTIONS);
        let Some(document) = find_versioned(&path, CONNECTIONS_VERSION)? else {
            return Ok(Vec::new());
        };
        let parsed = if document.value.is_array() {
            serde_json::from_value(document.value)
        } else {
            serde_json::from_value::<StoredConnections>(document.value)
                .map(|stored| stored.connections)
        };
        parsed.map_err(|error| failure(&path, error))
    }

    fn save(&self, profile: &ConnectionProfile, password: &PasswordUpdate) -> Result<()> {
        let _writing = self.lock();
        let mut profiles = self.profiles()?;
        match profiles.iter_mut().find(|saved| saved.id == profile.id) {
            Some(saved) => *saved = profile.clone(),
            None => profiles.push(profile.clone()),
        }
        self.vault.update(profile.id, password)?;
        self.write_profiles(&profiles)
    }

    fn delete(&self, id: ConnectionId) -> Result<()> {
        let _writing = self.lock();
        let mut profiles = self.profiles()?;
        profiles.retain(|profile| profile.id != id);
        self.write_profiles(&profiles)?;
        self.undo_folder().forget_connection(id)?;
        self.vault.update(id, &PasswordUpdate::Clear)
    }

    fn password(&self, id: ConnectionId) -> Result<Option<String>> {
        self.vault.read(id)
    }

    fn password_home(&self) -> Result<PasswordHome> {
        self.vault.home()
    }
}

impl HistoryStore for FileStore {
    fn append(&self, entry: &HistoryEntry) -> Result<()> {
        let _writing = self.lock();
        append_line(&self.path(HISTORY), entry)
    }

    fn recent(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        newest_lines(&self.path(HISTORY), limit)
    }
}

impl UndoStore for FileStore {
    fn keep_undo(&self, record: &UndoRecord) -> Result<()> {
        let _writing = self.lock();
        self.pruned_undo()?.keep(record)
    }

    fn undo_record(&self, id: UndoId) -> Result<Option<UndoRecord>> {
        let _writing = self.lock();
        self.pruned_undo()?.find(id)
    }

    fn undo_ids(&self) -> Result<Vec<UndoId>> {
        let _writing = self.lock();
        self.pruned_undo()?.ids()
    }

    fn forget_undo(&self, id: UndoId) -> Result<()> {
        let _writing = self.lock();
        self.undo_folder().forget(id)
    }

    fn prune_undo(&self) -> Result<()> {
        let _writing = self.lock();
        self.pruned_undo().map(|_| ())
    }
}

impl WorkspaceStore for FileStore {
    fn load(&self) -> Result<Workspace> {
        let scripts = self.script_folder();
        let stored = self.read_workspace()?;
        if !stored.is_legacy() {
            return stored.migrate(&scripts);
        }
        let _writing = self.lock();
        let workspace = self.read_workspace()?.migrate(&scripts)?;
        self.write_workspace(&workspace)?;
        Ok(workspace)
    }

    fn store(&self, workspace: &Workspace) -> Result<()> {
        let _writing = self.lock();
        self.write_workspace(workspace)
    }
}

impl ScriptStore for FileStore {
    fn scripts(&self, connection: ConnectionId) -> Result<Vec<ScriptInfo>> {
        self.script_folder().list(connection)
    }

    fn script(&self, id: ScriptId) -> Result<(ScriptInfo, String)> {
        self.script_folder().open(id)
    }

    fn create_script(&self, connection: ConnectionId, content: &str) -> Result<ScriptInfo> {
        let _writing = self.lock();
        self.script_folder().create(connection, content)
    }

    fn save_script(&self, id: ScriptId, content: &str) -> Result<ScriptInfo> {
        let _writing = self.lock();
        self.script_folder().save(id, content)
    }

    fn rename_script(&self, id: ScriptId, name: &str) -> Result<ScriptInfo> {
        let _writing = self.lock();
        self.script_folder().rename(id, name)
    }

    fn move_script(&self, id: ScriptId, connection: ConnectionId) -> Result<ScriptInfo> {
        let _writing = self.lock();
        self.script_folder().reassign(id, connection)
    }

    fn delete_script(&self, id: ScriptId) -> Result<()> {
        let _writing = self.lock();
        self.script_folder().delete(id)
    }

    fn open_script_file(
        &self,
        connection: ConnectionId,
        name: &str,
        file: ScriptFile,
    ) -> Result<ScriptInfo> {
        let _writing = self.lock();
        self.script_folder().open_file(connection, name, file)
    }

    fn link_script(&self, id: ScriptId, file: ScriptFile) -> Result<ScriptInfo> {
        let _writing = self.lock();
        self.script_folder().link(id, file)
    }
}
