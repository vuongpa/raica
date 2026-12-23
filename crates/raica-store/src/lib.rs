mod files;
mod scripts;
mod workspace;

use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{Mutex, MutexGuard, PoisonError},
};

use files::{
    append_line, failure, find_versioned, newest_lines, read_json, write_json, write_versioned,
};
use raica_domain::{
    ConnectionId, ConnectionProfile, HistoryEntry, HistoryStore, ProfileStore, Result, ScriptId,
    ScriptInfo, ScriptStore, Workspace, WorkspaceStore,
};
use scripts::ScriptFolder;
use serde::{Deserialize, Serialize};
use workspace::{CurrentWorkspace, StoredWorkspace, WORKSPACE_VERSION};

const CONNECTIONS: &str = "connections.json";
const SECRETS: &str = "secrets.json";
const HISTORY: &str = "history.jsonl";
const WORKSPACE: &str = "workspace.json";
const SCRIPTS: &str = "scripts";

const CONNECTIONS_VERSION: u64 = 2;

type Secrets = BTreeMap<String, String>;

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
}

impl FileStore {
    pub fn open(root: PathBuf) -> Result<Self> {
        fs::create_dir_all(&root).map_err(|error| failure(&root, error))?;
        Ok(Self {
            root,
            writing: Mutex::new(()),
        })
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

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.writing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_password(&self, id: ConnectionId, password: Option<&str>) -> Result<()> {
        let path = self.path(SECRETS);
        let mut secrets: Secrets = read_json(&path)?;
        let changed = match password {
            Some(password) if !password.is_empty() => {
                secrets.insert(id.0.to_string(), password.to_string());
                true
            }
            _ => secrets.remove(&id.0.to_string()).is_some(),
        };
        if changed {
            write_json(&path, &secrets)?;
        }
        Ok(())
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

    fn save(&self, profile: &ConnectionProfile, password: Option<&str>) -> Result<()> {
        let _writing = self.lock();
        let mut profiles = self.profiles()?;
        match profiles.iter_mut().find(|saved| saved.id == profile.id) {
            Some(saved) => *saved = profile.clone(),
            None => profiles.push(profile.clone()),
        }
        self.set_password(profile.id, password)?;
        self.write_profiles(&profiles)
    }

    fn delete(&self, id: ConnectionId) -> Result<()> {
        let _writing = self.lock();
        let mut profiles = self.profiles()?;
        profiles.retain(|profile| profile.id != id);
        self.write_profiles(&profiles)?;
        self.set_password(id, None)
    }

    fn password(&self, id: ConnectionId) -> Result<Option<String>> {
        let mut secrets: Secrets = read_json(&self.path(SECRETS))?;
        Ok(secrets.remove(&id.0.to_string()))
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
}
