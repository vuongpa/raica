use std::{
    collections::{BTreeSet, HashSet},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use async_trait::async_trait;
use raica_domain::{
    Catalog, Cell, Column, ColumnDetail, CommitMode, CsvImport, Engine, Error, Execution, Failure,
    Feature, Outcome, PageRequest, Refusal, Result, ResultSet, RowChange, RowSink, SafeRun,
    SchemaObject, ServerMessages, ServerSession, ServerSessions, Session, SessionAction,
    SessionState, TableKind, TableRef, TableStructure, TableSummary, TransactionControl,
    TransactionState, Transport, Work,
};
use redis::{
    ConnectionAddr, IntoConnectionInfo, RedisConnectionInfo, Value, aio::MultiplexedConnection,
};
use tokio::sync::{Mutex, MutexGuard, watch};

use super::{
    RedisTarget,
    command::{
        CommandInfo, FETCH_CAP, allows_read, bytes_of, denied_command, items_from, key_columns,
        key_rows, parse_command_info_reply, parse_command_line, result_for, text_of,
    },
    parse_db_index,
};
use crate::{runtime::on_runtime, tunnel::Forward};

const SCAN_MAX_KEYS: usize = 10_000;
const SCAN_MAX_ROUNDS: usize = 100;
const SCAN_PAGE: usize = 1000;

struct Conn {
    conn: MultiplexedConnection,
    db: u32,
}

struct Inner {
    target: RedisTarget,
    forward: Option<Arc<Forward>>,
    connection: Mutex<Option<Conn>>,
    selected: AtomicU32,
    cancel: watch::Sender<u64>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(forward) = &self.forward {
            forward.close();
        }
    }
}

pub(super) struct RedisSession {
    inner: Arc<Inner>,
}

fn refused_driver(message: String) -> Error {
    Error::Refused(Refusal::Driver(message))
}

fn map_error(error: redis::RedisError) -> Error {
    if error.is_io_error()
        || error.is_connection_dropped()
        || matches!(
            error.kind(),
            redis::ErrorKind::Io | redis::ErrorKind::AuthenticationFailed
        )
    {
        Error::Connection(error.to_string())
    } else {
        Error::Query(error.to_string())
    }
}

fn build_cmd(args: &[String]) -> redis::Cmd {
    let mut cmd = redis::cmd(args.first().map(String::as_str).unwrap_or("PING"));
    for arg in args.iter().skip(1) {
        cmd.arg(arg.as_str());
    }
    cmd
}

async fn ask(conn: &mut MultiplexedConnection, args: &[String]) -> redis::RedisResult<Value> {
    let cmd = build_cmd(args);
    cmd.query_async::<Value>(conn).await
}

async fn open_connection(
    target: &RedisTarget,
    forward: Option<&Forward>,
) -> Result<MultiplexedConnection> {
    let (host, port) = match forward {
        Some(forward) => ("127.0.0.1".to_string(), forward.port().await?),
        None => (target.host.clone(), target.port),
    };
    let base = ConnectionAddr::Tcp(host, port)
        .into_connection_info()
        .map_err(|error| Error::Connection(error.to_string()))?;
    let mut settings = RedisConnectionInfo::default()
        .set_db(0)
        .set_skip_set_lib_name();
    if let Some(password) = &target.password {
        settings = if target.user == "default" {
            settings.set_password(password)
        } else {
            settings.set_username(&target.user).set_password(password)
        };
    }
    let client = redis::Client::open(base.set_redis_settings(settings))
        .map_err(|error| Error::Connection(error.to_string()))?;
    let mut conn = match client.get_multiplexed_async_connection().await {
        Ok(conn) => conn,
        Err(error) => {
            let mapped = Error::Connection(error.to_string());
            return Err(match forward {
                Some(forward) => forward.explain(mapped).await,
                None => mapped,
            });
        }
    };
    match redis::cmd("PING").query_async::<Value>(&mut conn).await {
        Ok(_) => Ok(conn),
        Err(error) => {
            let mapped = Error::Connection(error.to_string());
            Err(match forward {
                Some(forward) => forward.explain(mapped).await,
                None => mapped,
            })
        }
    }
}

fn keyspace_index(line: &str) -> Option<u32> {
    let line = line.trim();
    let rest = line.strip_prefix("db")?;
    let (number, _) = rest.split_once(':')?;
    number.parse().ok()
}

fn scan_next(value: &Value) -> Option<(String, Vec<Value>)> {
    let Value::Array(parts) = value else {
        return None;
    };
    if parts.len() < 2 {
        return None;
    }
    let cursor = text_of(&parts[0])?;
    Some((cursor, items_from(&parts[1])))
}

impl RedisSession {
    pub(super) async fn open(target: RedisTarget, forward: Option<Forward>) -> Result<Arc<Self>> {
        let selected = target.db;
        let inner = Arc::new(Inner {
            target,
            forward: forward.map(Arc::new),
            connection: Mutex::new(None),
            selected: AtomicU32::new(selected),
            cancel: watch::channel(0u64).0,
        });
        {
            let _guard = inner.prepare(selected).await?;
        }
        Ok(Arc::new(Self { inner }))
    }
}

impl Inner {
    async fn prepare(&self, db: u32) -> Result<MutexGuard<'_, Option<Conn>>> {
        let mut guard = self.connection.lock().await;
        if guard.is_none() {
            let opened = open_connection(&self.target, self.forward.as_deref()).await?;
            *guard = Some(Conn {
                conn: opened,
                db: 0,
            });
        }
        let current = guard.as_ref().map(|conn| conn.db).unwrap_or(0);
        if current != db {
            let args = vec!["SELECT".to_string(), db.to_string()];
            let result = {
                let conn = guard.as_mut().expect("connection");
                ask(&mut conn.conn, &args).await
            };
            match result {
                Ok(_) => {
                    if let Some(conn) = guard.as_mut() {
                        conn.db = db;
                    }
                }
                Err(error) => {
                    let mapped = map_error(error);
                    if mapped.lost_connection() {
                        *guard = None;
                    }
                    return Err(mapped);
                }
            }
        }
        self.selected.store(db, Ordering::SeqCst);
        Ok(guard)
    }

    async fn run_args(&self, db: u32, args: Vec<String>) -> Result<Value> {
        let mut guard = self.prepare(db).await?;
        let mut receiver = self.cancel.subscribe();
        let outcome = {
            let conn = guard.as_mut().expect("connection");
            let cmd = build_cmd(&args);
            tokio::select! {
                result = cmd.query_async::<Value>(&mut conn.conn) => Some(result),
                _ = receiver.changed() => None,
            }
        };
        match outcome {
            Some(Ok(value)) => Ok(value),
            Some(Err(error)) => {
                let mapped = map_error(error);
                if mapped.lost_connection() {
                    *guard = None;
                }
                Err(mapped)
            }
            None => {
                *guard = None;
                Err(Error::Cancelled)
            }
        }
    }

    fn selected_db(&self) -> u32 {
        self.selected.load(Ordering::SeqCst)
    }

    fn db_for(&self, database: Option<&str>) -> Result<u32> {
        match database.map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) => parse_db_index(name),
            None => Ok(self.selected_db()),
        }
    }

    fn db_for_schema(&self, schema: &str) -> Result<u32> {
        if schema.trim().is_empty() {
            Ok(self.selected_db())
        } else {
            parse_db_index(schema)
        }
    }

    async fn command_info(&self, db: u32, command: &str) -> Result<CommandInfo> {
        let args = vec!["COMMAND".into(), "INFO".into(), command.to_string()];
        let reply = match self.run_args(db, args).await {
            Ok(value) => value,
            Err(error @ Error::Cancelled) => return Err(error),
            Err(error @ Error::Connection(_)) => return Err(error),
            Err(_) => {
                return Err(refused_driver(
                    "Redis could not verify whether the command is read-only".into(),
                ));
            }
        };
        parse_command_info_reply(&reply).ok_or_else(|| {
            refused_driver(format!(
                "Redis command \"{command}\" is not known to the server"
            ))
        })
    }

    async fn run_user_command(
        &self,
        database: Option<&str>,
        statement: &str,
        max_rows: usize,
    ) -> Result<ResultSet> {
        if !raica_domain::sql::redis_reads(statement) {
            return Err(Error::ReadOnly);
        }
        let args = parse_command_line(statement).map_err(Error::Query)?;
        let command = args[0].to_ascii_uppercase();
        if denied_command(&command) {
            return Err(Error::ReadOnly);
        }
        let db = self.db_for(database)?;
        let info = self.command_info(db, &command).await?;
        if !allows_read(&info, &args) {
            return Err(Error::ReadOnly);
        }
        let value = self.run_args(db, args.clone()).await?;
        let mut result = result_for(&args, &value);
        if result.rows.len() > max_rows {
            result.rows.truncate(max_rows);
            result.truncated = true;
        }
        Ok(result)
    }

    async fn scan_keys(&self, db: u32) -> Result<Vec<String>> {
        let mut cursor = "0".to_string();
        let mut keys = BTreeSet::new();
        let mut rounds = 0;
        loop {
            let reply = self
                .run_args(
                    db,
                    vec![
                        "SCAN".into(),
                        cursor.clone(),
                        "COUNT".into(),
                        SCAN_PAGE.to_string(),
                    ],
                )
                .await?;
            let Some((next, items)) = scan_next(&reply) else {
                break;
            };
            for item in items {
                if let Some(bytes) = bytes_of(&item) {
                    keys.insert(String::from_utf8_lossy(&bytes).into_owned());
                    if keys.len() >= SCAN_MAX_KEYS {
                        break;
                    }
                }
            }
            rounds += 1;
            if next == "0" || rounds >= SCAN_MAX_ROUNDS || keys.len() >= SCAN_MAX_KEYS {
                break;
            }
            cursor = next;
        }
        Ok(keys.into_iter().collect())
    }

    async fn load_set(&self, db: u32, key: &str) -> Result<Value> {
        let mut cursor = "0".to_string();
        let mut members = Vec::new();
        let mut seen = HashSet::new();
        let mut rounds = 0;
        loop {
            let reply = self
                .run_args(
                    db,
                    vec![
                        "SSCAN".into(),
                        key.to_string(),
                        cursor.clone(),
                        "COUNT".into(),
                        SCAN_PAGE.to_string(),
                    ],
                )
                .await?;
            let Some((next, items)) = scan_next(&reply) else {
                break;
            };
            for item in items {
                if let Some(bytes) = bytes_of(&item)
                    && seen.insert(bytes)
                {
                    members.push(item);
                    if members.len() >= FETCH_CAP {
                        return Ok(Value::Array(members));
                    }
                }
            }
            rounds += 1;
            if next == "0" || rounds >= SCAN_MAX_ROUNDS {
                break;
            }
            cursor = next;
        }
        Ok(Value::Array(members))
    }

    async fn key_type(&self, db: u32, key: &str) -> Result<String> {
        let reply = self
            .run_args(db, vec!["TYPE".into(), key.to_string()])
            .await?;
        Ok(text_of(&reply).unwrap_or_default().to_ascii_lowercase())
    }

    async fn load_key(&self, schema: &str, key: &str) -> Result<(Vec<Column>, Vec<Vec<Cell>>)> {
        let db = self.db_for_schema(schema)?;
        let kind = self.key_type(db, key).await?;
        let columns = key_columns(&kind);
        if kind.is_empty() || kind == "none" {
            return Ok((columns, Vec::new()));
        }
        let value = match kind.as_str() {
            "string" => {
                self.run_args(db, vec!["GET".into(), key.to_string()])
                    .await?
            }
            "hash" => {
                self.run_args(db, vec!["HGETALL".into(), key.to_string()])
                    .await?
            }
            "list" => {
                self.run_args(
                    db,
                    vec![
                        "LRANGE".into(),
                        key.to_string(),
                        "0".into(),
                        (FETCH_CAP - 1).to_string(),
                    ],
                )
                .await?
            }
            "set" => self.load_set(db, key).await?,
            "zset" => {
                self.run_args(
                    db,
                    vec![
                        "ZRANGE".into(),
                        key.to_string(),
                        "0".into(),
                        (FETCH_CAP - 1).to_string(),
                        "WITHSCORES".into(),
                    ],
                )
                .await?
            }
            "stream" => {
                self.run_args(
                    db,
                    vec![
                        "XRANGE".into(),
                        key.to_string(),
                        "-".into(),
                        "+".into(),
                        "COUNT".into(),
                        FETCH_CAP.to_string(),
                    ],
                )
                .await?
            }
            _ => return Ok((columns, Vec::new())),
        };
        let rows = key_rows(&kind, &value);
        Ok((columns, rows))
    }

    async fn schemas(&self) -> Result<Vec<String>> {
        let selected = self.selected_db();
        let mut indices = vec![selected];
        match self
            .run_args(selected, vec!["INFO".into(), "keyspace".into()])
            .await
        {
            Ok(value) => {
                if let Some(text) = text_of(&value) {
                    for line in text.lines() {
                        if let Some(index) = keyspace_index(line) {
                            indices.push(index);
                        }
                    }
                }
            }
            Err(error) if error.lost_connection() => return Err(error),
            Err(_) => {}
        }
        indices.sort_unstable();
        indices.dedup();
        Ok(indices
            .into_iter()
            .map(|index| format!("db{index}"))
            .collect())
    }

    async fn tables(&self, schema: &str) -> Result<Vec<TableSummary>> {
        let db = self.db_for_schema(schema)?;
        let keys = self.scan_keys(db).await?;
        Ok(keys
            .into_iter()
            .map(|name| TableSummary {
                table: TableRef {
                    schema: schema.to_string(),
                    name,
                },
                kind: TableKind::Table,
                estimated_rows: None,
            })
            .collect())
    }

    async fn structure(&self, table: &TableRef) -> Result<TableStructure> {
        let db = self.db_for_schema(&table.schema)?;
        let kind = self.key_type(db, &table.name).await?;
        let columns = key_columns(&kind)
            .into_iter()
            .map(|column| ColumnDetail {
                name: column.name,
                type_name: column.type_name,
                nullable: true,
                default: None,
                primary_key: false,
            })
            .collect();
        Ok(TableStructure {
            columns,
            constraints: Vec::new(),
            indexes: Vec::new(),
            foreign_keys: Vec::new(),
            references: Vec::new(),
            ddl: None,
        })
    }

    async fn use_schema(&self, schema: &str) -> Result<()> {
        let db = parse_db_index(schema)?;
        let _guard = self.prepare(db).await?;
        Ok(())
    }

    async fn load_key_page(&self, request: &PageRequest) -> Result<(Vec<Column>, Vec<Vec<Cell>>)> {
        self.load_key(&request.table.schema, &request.table.name)
            .await
    }

    async fn execute_command(
        &self,
        database: Option<&str>,
        statement: &str,
        max_rows: usize,
    ) -> Result<ResultSet> {
        self.run_user_command(database, statement, max_rows).await
    }
}

#[async_trait]
impl Catalog for RedisSession {
    async fn databases(&self) -> Result<Vec<String>> {
        let inner = self.inner.clone();
        on_runtime(async move { inner.schemas().await }).await
    }

    async fn schemas(&self) -> Result<Vec<String>> {
        let inner = self.inner.clone();
        on_runtime(async move { inner.schemas().await }).await
    }

    async fn tables(&self, schema: &str) -> Result<Vec<TableSummary>> {
        let inner = self.inner.clone();
        let schema = schema.to_string();
        on_runtime(async move { inner.tables(&schema).await }).await
    }

    async fn structure(&self, table: &TableRef) -> Result<TableStructure> {
        let inner = self.inner.clone();
        let table = table.clone();
        on_runtime(async move { inner.structure(&table).await }).await
    }

    async fn objects(&self, _schema: &str) -> Result<Vec<SchemaObject>> {
        Ok(Vec::new())
    }

    async fn definition(&self, _object: &SchemaObject) -> Result<Option<String>> {
        Ok(None)
    }
}

#[async_trait]
impl TransactionControl for RedisSession {
    fn state(&self) -> SessionState {
        SessionState {
            commit_mode: CommitMode::Auto,
            read_only: true,
            importing: 0,
            transaction: TransactionState::Idle,
            rows: 0,
            opened: None,
            touched: None,
        }
    }

    async fn set_commit_mode(&self, _commit_mode: CommitMode) -> Result<()> {
        Ok(())
    }

    async fn set_read_only(&self, read_only: bool) -> Result<()> {
        if read_only {
            Ok(())
        } else {
            Err(Error::Refused(Refusal::Unsupported(
                Engine::Redis,
                Feature::Writes,
            )))
        }
    }

    async fn commit(&self) -> Result<()> {
        Ok(())
    }

    async fn rollback(&self) -> Result<()> {
        Ok(())
    }

    async fn expire_idle(&self, _limit: Duration) -> Result<Option<u64>> {
        Ok(None)
    }
}

#[async_trait]
impl Session for RedisSession {
    fn engine(&self) -> Engine {
        Engine::Redis
    }

    fn server(&self) -> Engine {
        Engine::Redis
    }

    fn transport(&self) -> Option<Transport> {
        Some(Transport::Plain)
    }

    fn close_tunnel(&self) {
        if let Some(forward) = &self.inner.forward {
            forward.close();
        }
    }

    fn current_schema(&self) -> Option<String> {
        Some(format!("db{}", self.inner.selected_db()))
    }

    async fn use_schema(&self, schema: &str) -> Result<()> {
        let inner = self.inner.clone();
        let schema = schema.to_string();
        on_runtime(async move { inner.use_schema(&schema).await }).await
    }

    async fn execute_reporting(
        &self,
        database: Option<&str>,
        statement: &str,
        max_rows: usize,
        _confirmed: bool,
    ) -> std::result::Result<Execution, Failure> {
        let inner = self.inner.clone();
        let database = database.map(str::to_string);
        let statement = statement.to_string();
        on_runtime(async move {
            let started = Instant::now();
            let result = inner
                .execute_command(database.as_deref(), &statement, max_rows)
                .await?;
            Ok(Execution {
                outcome: Outcome::Rows(result),
                elapsed: started.elapsed(),
                switched: None,
                messages: ServerMessages::default(),
            })
        })
        .await
        .map_err(Failure::from)
    }

    async fn safe_run_reporting(
        &self,
        _database: Option<&str>,
        work: Work,
        _max_rows: usize,
        _hold: Duration,
    ) -> std::result::Result<Arc<dyn SafeRun>, Failure> {
        let feature = match &work {
            Work::Script(_) => Feature::Writes,
            Work::Changes { .. } => Feature::Editing,
            Work::Undo(_) => Feature::Undo,
            Work::Import(_) => Feature::Import,
        };
        Err(Failure::from(Error::Refused(Refusal::Unsupported(
            Engine::Redis,
            feature,
        ))))
    }

    async fn stream(
        &self,
        database: Option<&str>,
        statement: &str,
        mut sink: Box<dyn RowSink>,
    ) -> Result<()> {
        let inner = self.inner.clone();
        let database = database.map(str::to_string);
        let statement = statement.to_string();
        on_runtime(async move {
            let result = inner
                .execute_command(database.as_deref(), &statement, usize::MAX)
                .await?;
            for row in result.rows {
                sink.row(&result.columns, row)?;
            }
            sink.finish(&result.columns)
        })
        .await
    }

    async fn fetch_page(&self, request: &PageRequest) -> Result<ResultSet> {
        let inner = self.inner.clone();
        let request = request.clone();
        on_runtime(async move {
            let (columns, rows) = inner.load_key_page(&request).await?;
            let total = rows.len();
            let offset = usize::try_from(request.offset).unwrap_or(usize::MAX);
            let limit = usize::try_from(request.limit).unwrap_or(usize::MAX);
            let page: Vec<Vec<Cell>> = rows.into_iter().skip(offset).take(limit).collect();
            let truncated = total > offset.saturating_add(page.len());
            Ok(ResultSet {
                columns,
                rows: page,
                truncated,
            })
        })
        .await
    }

    async fn count_rows(&self, request: &PageRequest) -> Result<u64> {
        let inner = self.inner.clone();
        let request = request.clone();
        on_runtime(async move {
            let (_, rows) = inner.load_key_page(&request).await?;
            Ok(rows.len() as u64)
        })
        .await
    }

    async fn apply_reporting(
        &self,
        _table: &TableRef,
        _changes: &[RowChange],
        _confirmed: bool,
    ) -> std::result::Result<(u64, ServerMessages), Failure> {
        Err(Failure::from(Error::Refused(Refusal::Unsupported(
            Engine::Redis,
            Feature::Editing,
        ))))
    }

    async fn import(&self, _import: &CsvImport) -> Result<u64> {
        Err(Error::Refused(Refusal::Unsupported(
            Engine::Redis,
            Feature::Import,
        )))
    }

    async fn cancel(&self) -> Result<()> {
        let inner = self.inner.clone();
        on_runtime(async move {
            inner
                .cancel
                .send_modify(|generation| *generation = generation.wrapping_add(1));
            if let Ok(mut guard) = inner.connection.try_lock() {
                *guard = None;
            }
            Ok(())
        })
        .await
    }

    async fn server_sessions(&self) -> Result<ServerSessions> {
        Err(Error::Refused(Refusal::Unsupported(
            Engine::Redis,
            Feature::Sessions,
        )))
    }

    async fn end_session(&self, _seen: &ServerSession, _action: SessionAction) -> Result<()> {
        Err(Error::Refused(Refusal::Unsupported(
            Engine::Redis,
            Feature::Sessions,
        )))
    }
}
