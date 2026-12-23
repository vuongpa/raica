use std::{
    fs, io,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use raica_domain::{ConnectionId, Error, Refusal, Result, ScriptFile, ScriptId, ScriptInfo};
use serde::{Deserialize, Serialize};

use crate::files::{failure, find_json, remove, write_json};

const DEFAULT_NAME: &str = "Script";

#[derive(Clone, Serialize, Deserialize)]
struct StoredScript {
    connection: ConnectionId,
    name: String,
    saved_at: DateTime<Utc>,
    content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<ScriptFile>,
}

impl StoredScript {
    fn info(&self, id: ScriptId) -> ScriptInfo {
        ScriptInfo {
            id,
            connection: self.connection,
            name: self.name.clone(),
            saved_at: self.saved_at,
            file: self.file.clone(),
        }
    }
}

pub(crate) struct ScriptFolder {
    path: PathBuf,
}

impl ScriptFolder {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn list(&self, connection: ConnectionId) -> Result<Vec<ScriptInfo>> {
        let mut scripts: Vec<ScriptInfo> = self
            .all()?
            .into_iter()
            .filter(|(_, script)| script.connection == connection)
            .map(|(id, script)| script.info(id))
            .collect();
        scripts.sort_by(|a, b| b.saved_at.cmp(&a.saved_at).then(a.name.cmp(&b.name)));
        Ok(scripts)
    }

    pub fn open(&self, id: ScriptId) -> Result<(ScriptInfo, String)> {
        let script = self.read(id)?;
        Ok((script.info(id), script.content))
    }

    pub fn create(&self, connection: ConnectionId, content: &str) -> Result<ScriptInfo> {
        self.add(connection, DEFAULT_NAME, content.to_string(), None)
    }

    pub fn open_file(
        &self,
        connection: ConnectionId,
        name: &str,
        file: ScriptFile,
    ) -> Result<ScriptInfo> {
        let known = self.all()?.into_iter().find(|(_, script)| {
            script.connection == connection
                && script
                    .file
                    .as_ref()
                    .is_some_and(|known| known.path == file.path)
        });
        let Some((id, mut script)) = known else {
            let content = file.text().to_string();
            return self.add(connection, name, content, Some(file));
        };
        let untouched = script
            .file
            .as_ref()
            .is_some_and(|known| known.text() == script.content);
        if !untouched && script.content != file.text() {
            return Ok(script.info(id));
        }
        script.content = file.text().to_string();
        script.file = Some(file);
        script.saved_at = Utc::now();
        self.write(id, &script)
    }

    pub fn link(&self, id: ScriptId, file: ScriptFile) -> Result<ScriptInfo> {
        let mut script = self.read(id)?;
        script.file = Some(file);
        self.write(id, &script)
    }

    pub fn adopt(
        &self,
        connection: ConnectionId,
        title: &str,
        content: &str,
    ) -> Result<ScriptInfo> {
        let title = match title.trim() {
            "" => DEFAULT_NAME,
            title => title,
        };
        let numbered = format!("{title}-");
        let adopted = self.all()?.into_iter().find(|(_, script)| {
            script.connection == connection
                && script.content == content
                && (script.name == title || script.name.starts_with(&numbered))
        });
        match adopted {
            Some((id, script)) => Ok(script.info(id)),
            None => self.add(connection, title, content.to_string(), None),
        }
    }

    pub fn save(&self, id: ScriptId, content: &str) -> Result<ScriptInfo> {
        let mut script = self.read(id)?;
        script.content = content.to_string();
        script.saved_at = Utc::now();
        self.write(id, &script)
    }

    pub fn rename(&self, id: ScriptId, name: &str) -> Result<ScriptInfo> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Refused(Refusal::EmptyScriptName));
        }
        let mut script = self.read(id)?;
        if self.taken(script.connection, id)?.iter().any(|n| n == name) {
            return Err(Error::Refused(Refusal::DuplicateScriptName(
                name.to_string(),
            )));
        }
        script.name = name.to_string();
        self.write(id, &script)
    }

    pub fn reassign(&self, id: ScriptId, connection: ConnectionId) -> Result<ScriptInfo> {
        let mut script = self.read(id)?;
        script.name = free_name(&self.taken(connection, id)?, &script.name);
        script.connection = connection;
        self.write(id, &script)
    }

    pub fn delete(&self, id: ScriptId) -> Result<()> {
        remove(&self.file(id))
    }

    fn add(
        &self,
        connection: ConnectionId,
        base: &str,
        content: String,
        file: Option<ScriptFile>,
    ) -> Result<ScriptInfo> {
        let id = ScriptId::new();
        let script = StoredScript {
            connection,
            name: free_name(&self.taken(connection, id)?, base),
            saved_at: Utc::now(),
            content,
            file,
        };
        self.write(id, &script)
    }

    fn taken(&self, connection: ConnectionId, except: ScriptId) -> Result<Vec<String>> {
        Ok(self
            .all()?
            .into_iter()
            .filter(|(id, script)| *id != except && script.connection == connection)
            .map(|(_, script)| script.name)
            .collect())
    }

    fn file(&self, id: ScriptId) -> PathBuf {
        self.path.join(format!("{}.json", id.0))
    }

    fn read(&self, id: ScriptId) -> Result<StoredScript> {
        find_json(&self.file(id))?.ok_or(Error::Refused(Refusal::UnknownScript))
    }

    fn write(&self, id: ScriptId, script: &StoredScript) -> Result<ScriptInfo> {
        fs::create_dir_all(&self.path).map_err(|error| failure(&self.path, error))?;
        write_json(&self.file(id), script)?;
        Ok(script.info(id))
    }

    fn all(&self) -> Result<Vec<(ScriptId, StoredScript)>> {
        let entries = match fs::read_dir(&self.path) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(failure(&self.path, error)),
        };
        Ok(entries
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                let id = script_id(&path)?;
                Some((id, find_json(&path).ok()??))
            })
            .collect())
    }
}

fn script_id(path: &Path) -> Option<ScriptId> {
    let name = path.file_name()?.to_str()?.strip_suffix(".json")?;
    ScriptId::parse(name)
}

fn free_name(taken: &[String], base: &str) -> String {
    std::iter::once(base.to_string())
        .chain((1..).map(|number| format!("{base}-{number}")))
        .find(|name| !taken.contains(name))
        .unwrap_or_else(|| base.to_string())
}
