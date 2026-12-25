use std::{path::PathBuf, sync::Arc, time::Duration};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Cell, Column, CommitMode, ConnectionId, ConnectionProfile, CsvImport, Engine, Error, Execution,
    Failure, Language, PageRequest, Refusal, Result, ResultSet, RowChange, SafeRun, SchemaObject,
    ServerMessages, ServerSession, ServerSessions, SessionAction, SessionState, Settings,
    TableKind, TableRef, TableStructure, TableSummary, Transport, UndoId, UndoRecord, Work,
};

#[async_trait]
pub trait Catalog: Send + Sync {
    async fn databases(&self) -> Result<Vec<String>>;
    async fn schemas(&self) -> Result<Vec<String>>;
    async fn tables(&self, schema: &str) -> Result<Vec<TableSummary>>;
    async fn structure(&self, table: &TableRef) -> Result<TableStructure>;
    async fn objects(&self, schema: &str) -> Result<Vec<SchemaObject>>;
    async fn definition(&self, object: &SchemaObject) -> Result<Option<String>>;
}

#[async_trait]
pub trait TransactionControl: Send + Sync {
    fn state(&self) -> SessionState;
    async fn set_commit_mode(&self, commit_mode: CommitMode) -> Result<()>;
    async fn set_read_only(&self, read_only: bool) -> Result<()>;
    async fn commit(&self) -> Result<()>;
    async fn rollback(&self) -> Result<()>;
    async fn expire_idle(&self, limit: Duration) -> Result<Option<u64>>;
}

pub trait RowSink: Send {
    fn row(&mut self, columns: &[Column], cells: Vec<Cell>) -> Result<()>;
    fn finish(&mut self, columns: &[Column]) -> Result<()>;
}

#[async_trait]
pub trait Session: Catalog + TransactionControl {
    fn engine(&self) -> Engine;
    fn server(&self) -> Engine;
    fn transport(&self) -> Option<Transport>;
    fn close_tunnel(&self);
    fn current_schema(&self) -> Option<String>;
    async fn use_schema(&self, schema: &str) -> Result<()>;
    async fn execute_reporting(
        &self,
        database: Option<&str>,
        statement: &str,
        max_rows: usize,
        confirmed: bool,
    ) -> std::result::Result<Execution, Failure>;
    async fn execute(
        &self,
        database: Option<&str>,
        statement: &str,
        max_rows: usize,
    ) -> Result<Execution> {
        self.execute_reporting(database, statement, max_rows, false)
            .await
            .map_err(|failure| failure.error)
    }
    async fn execute_irreversible(
        &self,
        database: Option<&str>,
        statement: &str,
        max_rows: usize,
    ) -> Result<Execution> {
        self.execute_reporting(database, statement, max_rows, true)
            .await
            .map_err(|failure| failure.error)
    }
    async fn safe_run_reporting(
        &self,
        database: Option<&str>,
        work: Work,
        max_rows: usize,
        hold: Duration,
    ) -> std::result::Result<Arc<dyn SafeRun>, Failure>;
    async fn safe_run(
        &self,
        database: Option<&str>,
        work: Work,
        max_rows: usize,
        hold: Duration,
    ) -> Result<Arc<dyn SafeRun>> {
        self.safe_run_reporting(database, work, max_rows, hold)
            .await
            .map_err(|failure| failure.error)
    }
    async fn stream(
        &self,
        database: Option<&str>,
        statement: &str,
        sink: Box<dyn RowSink>,
    ) -> Result<()>;
    async fn fetch_page(&self, request: &PageRequest) -> Result<ResultSet>;
    async fn count_rows(&self, request: &PageRequest) -> Result<u64>;
    async fn apply_reporting(
        &self,
        table: &TableRef,
        changes: &[RowChange],
        confirmed: bool,
    ) -> std::result::Result<(u64, ServerMessages), Failure>;
    async fn apply(&self, table: &TableRef, changes: &[RowChange]) -> Result<u64> {
        self.apply_reporting(table, changes, false)
            .await
            .map(|(rows, _)| rows)
            .map_err(|failure| failure.error)
    }
    async fn apply_irreversible(&self, table: &TableRef, changes: &[RowChange]) -> Result<u64> {
        self.apply_reporting(table, changes, true)
            .await
            .map(|(rows, _)| rows)
            .map_err(|failure| failure.error)
    }
    async fn import(&self, import: &CsvImport) -> Result<u64>;
    async fn cancel(&self) -> Result<()>;
    async fn server_sessions(&self) -> Result<ServerSessions>;
    async fn end_session(&self, seen: &ServerSession, action: SessionAction) -> Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadLimits {
    pub rows: usize,
    pub bytes: usize,
    pub cell_bytes: usize,
    pub time: Duration,
}

#[async_trait]
pub trait Driver: Send + Sync {
    fn engine(&self) -> Engine;
    async fn connect(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<Arc<dyn Session>>;
    async fn connect_to_look(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<Arc<dyn Session>> {
        self.connect(profile, password).await
    }
    async fn read_only_query(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
        statement: &str,
        limits: ReadLimits,
    ) -> Result<ResultSet>;
    async fn test_tunnel(&self, _profile: &ConnectionProfile) -> Result<()> {
        Err(Error::Refused(Refusal::UnsupportedEngine(self.engine())))
    }
}

#[derive(Clone, Default)]
pub struct DriverRegistry {
    drivers: Vec<Arc<dyn Driver>>,
}

impl DriverRegistry {
    pub fn with(mut self, driver: Arc<dyn Driver>) -> Self {
        self.drivers.push(driver);
        self
    }

    pub fn driver(&self, engine: Engine) -> Option<Arc<dyn Driver>> {
        self.drivers
            .iter()
            .find(|driver| driver.engine() == engine)
            .cloned()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasswordUpdate {
    Keep,
    Set(String),
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasswordHome {
    Keyring,
    File,
    Unreachable,
}

pub trait ProfileStore: Send + Sync {
    fn profiles(&self) -> Result<Vec<ConnectionProfile>>;
    fn save(&self, profile: &ConnectionProfile, password: &PasswordUpdate) -> Result<()>;
    fn delete(&self, id: ConnectionId) -> Result<()>;
    fn password(&self, id: ConnectionId) -> Result<Option<String>>;
    fn password_home(&self) -> Result<PasswordHome>;
}

pub fn duplicate_connection(
    store: &dyn ProfileStore,
    source: &ConnectionProfile,
    name: String,
) -> Result<()> {
    let password = if source.ask_password {
        None
    } else {
        store.password(source.id)?
    };
    let copy = ConnectionProfile {
        id: ConnectionId::new(),
        name,
        ai_access: false,
        ..source.clone()
    };
    store.save(
        &copy,
        &password.map_or(PasswordUpdate::Keep, PasswordUpdate::Set),
    )
}

pub fn unused_name(wanted: String, taken: &[ConnectionProfile]) -> String {
    let used = |name: &str| taken.iter().any(|profile| profile.name == name);
    if !used(&wanted) {
        return wanted;
    }
    let numbered = (2..)
        .map(|number| format!("{wanted} {number}"))
        .find(|name| !used(name));
    numbered.unwrap_or(wanted)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub connection: ConnectionId,
    pub statement: String,
    pub executed_at: DateTime<Utc>,
    pub elapsed_ms: u64,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<UndoId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_ai: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryOutcome {
    Succeeded,
    Cancelled,
    RolledBack,
    Failed,
}

impl HistoryEntry {
    pub fn outcome(&self) -> HistoryOutcome {
        match &self.error {
            None => HistoryOutcome::Succeeded,
            Some(message) if *message == Error::Cancelled.to_string() => HistoryOutcome::Cancelled,
            Some(message) if *message == Error::RolledBack.to_string() => {
                HistoryOutcome::RolledBack
            }
            Some(_) => HistoryOutcome::Failed,
        }
    }
}

pub trait HistoryStore: Send + Sync {
    fn append(&self, entry: &HistoryEntry) -> Result<()>;
    fn recent(&self, limit: usize) -> Result<Vec<HistoryEntry>>;
}

pub trait UndoStore: Send + Sync {
    fn keep_undo(&self, record: &UndoRecord) -> Result<()>;
    fn undo_record(&self, id: UndoId) -> Result<Option<UndoRecord>>;
    fn undo_ids(&self) -> Result<Vec<UndoId>>;
    fn forget_undo(&self, id: UndoId) -> Result<()>;
    fn prune_undo(&self) -> Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ScriptId(pub Uuid);

impl ScriptId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn parse(text: &str) -> Option<Self> {
        Uuid::parse_str(text).ok().map(Self)
    }
}

impl Default for ScriptId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptInfo {
    pub id: ScriptId,
    pub connection: ConnectionId,
    pub name: String,
    pub saved_at: DateTime<Utc>,
    pub file: Option<ScriptFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptFile {
    pub path: PathBuf,
    pub synced: String,
}

const BYTE_ORDER_MARK: char = '\u{feff}';

impl ScriptFile {
    pub fn text(&self) -> &str {
        self.synced
            .strip_prefix(BYTE_ORDER_MARK)
            .unwrap_or(&self.synced)
    }

    pub fn encode(&self, text: &str) -> String {
        if self.synced.starts_with(BYTE_ORDER_MARK) {
            format!("{BYTE_ORDER_MARK}{text}")
        } else {
            text.to_string()
        }
    }
}

pub trait ScriptStore: Send + Sync {
    fn scripts(&self, connection: ConnectionId) -> Result<Vec<ScriptInfo>>;
    fn recent_script(&self, connection: ConnectionId) -> Result<Option<ScriptInfo>> {
        Ok(self.scripts(connection)?.into_iter().next())
    }
    fn script(&self, id: ScriptId) -> Result<(ScriptInfo, String)>;
    fn create_script(&self, connection: ConnectionId, content: &str) -> Result<ScriptInfo>;
    fn save_script(&self, id: ScriptId, content: &str) -> Result<ScriptInfo>;
    fn rename_script(&self, id: ScriptId, name: &str) -> Result<ScriptInfo>;
    fn move_script(&self, id: ScriptId, connection: ConnectionId) -> Result<ScriptInfo>;
    fn delete_script(&self, id: ScriptId) -> Result<()>;
    fn open_script_file(
        &self,
        connection: ConnectionId,
        name: &str,
        file: ScriptFile,
    ) -> Result<ScriptInfo>;
    fn link_script(&self, id: ScriptId, file: ScriptFile) -> Result<ScriptInfo>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tab", rename_all = "lowercase")]
pub enum SavedTab {
    Script {
        connection: ConnectionId,
        #[serde(default)]
        database: String,
        script: ScriptId,
    },
    Table {
        connection: ConnectionId,
        #[serde(default)]
        database: String,
        table: TableRef,
        #[serde(default)]
        kind: TableKind,
        #[serde(default)]
        filter: String,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
    pub theme: ThemeChoice,
    pub language: Language,
    pub local_reviewed: bool,
    pub editor_height: Option<u32>,
    pub settings: Settings,
}

pub trait WorkspaceStore: Send + Sync {
    fn load(&self) -> Result<Workspace>;
    fn store(&self, workspace: &Workspace) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancelled_statement_is_not_reported_as_a_failure() {
        let entry = |error: Option<String>| HistoryEntry {
            connection: ConnectionId::new(),
            statement: "select 1".into(),
            executed_at: Utc::now(),
            elapsed_ms: 0,
            error,
            undo: None,
            from_ai: false,
        };
        assert_eq!(entry(None).outcome(), HistoryOutcome::Succeeded);
        assert_eq!(
            entry(Some(Error::Cancelled.to_string())).outcome(),
            HistoryOutcome::Cancelled
        );
        assert_eq!(
            entry(Some(Error::RolledBack.to_string())).outcome(),
            HistoryOutcome::RolledBack
        );
        assert_eq!(
            entry(Some("syntax error".into())).outcome(),
            HistoryOutcome::Failed
        );
    }
}
