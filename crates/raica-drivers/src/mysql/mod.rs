mod activity;
mod catalog;
mod reach;
mod rows;
mod undo;

use std::{path::PathBuf, sync::Arc, time::Duration};

use async_trait::async_trait;
use mysql_async::{
    Conn, DriverError, Error as MysqlError, Opts, OptsBuilder, SslOpts, consts::StatusFlags,
    prelude::Queryable,
};
use raica_domain::{
    ColumnValues, ConnectionProfile, Dialect, Driver, Engine, Error, ErrorAt, Feature,
    KEPT_MESSAGES, NoUndo, Outcome, ReadLimits, Refusal, Result, ResultSet, Reversed, RowSink,
    SchemaObject, ServerMessage, ServerMessages, ServerSession, ServerSessions, Session,
    SessionAction, Severity, SslMode, TableRef, TableStructure, TableSummary, Transport,
    UndoColumn, UndoTable,
    sql::{Risk, WriteTarget, first_word, quote_identifier, risk_of, statements, text_literal},
};

use crate::{
    lease::declared,
    link::{Connector, Counted, Interrupter, Link, LinkTransaction, Opened, Ran, one_row_each},
    read_only::{self, Answer},
    session::ManagedSession,
    tls,
    tunnel::{self, Forward},
    undo::{keys_of, selection},
};

const IMPORT_MODE: &str = "SET SESSION sql_mode = CONCAT_WS(',', \
    NULLIF(REPLACE(@@SESSION.sql_mode, 'NO_BACKSLASH_ESCAPES', ''), ''), \
    'STRICT_ALL_TABLES', 'NO_AUTO_VALUE_ON_ZERO')";
const KEEPALIVE_IDLE: Duration = Duration::from_secs(30);
const READ_ONLY_VIOLATION: u16 = 1792;
const PARSE_ERROR: u16 = 1064;
const UNKNOWN_VARIABLE: u16 = 1193;
const SERVER_SETTINGS_NEED_GLOBAL: &str = "SET SESSION tidb_enable_legacy_instance_scope = OFF";
const SYNTAX_ERROR: u16 = 1149;
const NAME_THAT_TRIPS_THE_SKIP: &str = "NotValidForName";
const CHANGES_NOT_UNDONE: u16 = 1196;
const UNKNOWN_THREAD: u16 = 1094;
const PESSIMISTIC_LOCKS: &str = "SET SESSION tidb_txn_mode = 'pessimistic'";
const NO_SUCH_SAVEPOINT: u16 = 1305;
const ORACLE_MODE_OFF: &str = "SET SESSION sql_mode = REPLACE(@@SESSION.sql_mode, 'ORACLE', '')";
const MARK_TRANSACTION: &str = "SAVEPOINT raica_open";
const CHECK_TRANSACTION: &str = "RELEASE SAVEPOINT raica_open";
const SAFE_RUN_LIMITS: &str = "SET SESSION innodb_lock_wait_timeout = 5, \
    SESSION lock_wait_timeout = 5, SESSION wait_timeout = 45";
const KEY_SETTINGS: &str =
    "SELECT CONCAT_WS(' ', @@SESSION.time_zone, @@SESSION.character_set_results)";
const OTHER_CHARSET: &str = "SELECT @@SESSION.character_set_client <> 'utf8mb4' \
    OR @@SESSION.character_set_connection <> 'utf8mb4' \
    OR NOT (@@SESSION.character_set_results <=> 'utf8mb4')";
const PLAIN_BACKSLASHES: &str =
    "SELECT FIND_IN_SET('NO_BACKSLASH_ESCAPES', @@SESSION.sql_mode) > 0";
const OVERLAPS: [i32; 8] = [900, 1800, 2700, 3600, 4500, 5400, 6300, 7200];
const NON_TRANSACTIONAL: &str = "SELECT t.TABLE_NAME FROM information_schema.TABLES t \
    JOIN information_schema.ENGINES e ON e.ENGINE = t.ENGINE \
    WHERE e.TRANSACTIONS = 'NO' AND t.TABLE_SCHEMA = IF(CHAR_LENGTH(?) = 0, DATABASE(), ?) \
    AND t.TABLE_NAME = ?";
const SETTINGS_BEFORE_EXACT: &str = "SELECT @@SESSION.time_zone, @@SESSION.sql_mode, \
    @@SESSION.character_set_client, @@SESSION.character_set_results, \
    @@SESSION.collation_connection";
const EXACT: &str = "SET NAMES utf8mb4, SESSION time_zone = '+00:00', \
    SESSION sql_mode = CONCAT_WS(',', \
    NULLIF(REPLACE(@@SESSION.sql_mode, 'NO_BACKSLASH_ESCAPES', ''), ''), \
    'NO_AUTO_VALUE_ON_ZERO')";
const BLOCKED: &str = "SELECT DISTINCT waiting.trx_mysql_thread_id, \
    LEFT(COALESCE(waiting.trx_query, ''), 300) \
    FROM performance_schema.data_lock_waits w \
    JOIN information_schema.innodb_trx waiting \
    ON waiting.trx_id = w.REQUESTING_ENGINE_TRANSACTION_ID \
    JOIN information_schema.innodb_trx blocking \
    ON blocking.trx_id = w.BLOCKING_ENGINE_TRANSACTION_ID \
    WHERE blocking.trx_mysql_thread_id = ?";
const MARIADB_BLOCKED: &str = "SELECT DISTINCT waiting.trx_mysql_thread_id, \
    LEFT(COALESCE(waiting.trx_query, ''), 300) \
    FROM information_schema.INNODB_LOCK_WAITS w \
    JOIN information_schema.INNODB_TRX waiting ON waiting.trx_id = w.requesting_trx_id \
    JOIN information_schema.INNODB_TRX blocking ON blocking.trx_id = w.blocking_trx_id \
    WHERE blocking.trx_mysql_thread_id = ?";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Server {
    Mysql,
    Mariadb,
    Tidb,
}

impl Server {
    fn of(version: &str) -> Self {
        if version.contains("TiDB") {
            Server::Tidb
        } else if version.contains("MariaDB") {
            Server::Mariadb
        } else {
            Server::Mysql
        }
    }

    fn engine(self) -> Engine {
        match self {
            Server::Mysql => Engine::Mysql,
            Server::Mariadb => Engine::Mariadb,
            Server::Tidb => Engine::Tidb,
        }
    }

    fn answers_to(self, chosen: Engine) -> bool {
        (self == Server::Tidb) == (chosen == Engine::Tidb)
    }
}

pub(crate) struct MysqlDriver {
    pub(crate) ssh: PathBuf,
    pub(crate) engine: Engine,
}

#[async_trait]
impl Driver for MysqlDriver {
    fn engine(&self) -> Engine {
        self.engine
    }

    async fn connect(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<Arc<dyn Session>> {
        let forward = Forward::of(&self.ssh, profile)?;
        ManagedSession::connect(connector(self.engine, profile, password), forward, profile).await
    }

    async fn read_only_query(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
        statement: &str,
        limits: ReadLimits,
    ) -> Result<ResultSet> {
        declared(
            self.engine(),
            self.engine().capabilities(),
            Feature::AiTools,
        )?;
        let forward = Forward::of(&self.ssh, profile)?;
        read_only::query(
            connector(self.engine, profile, password),
            forward,
            statement,
            limits,
        )
        .await
    }

    async fn test_tunnel(&self, profile: &ConnectionProfile) -> Result<()> {
        tunnel::probe(&self.ssh, profile).await
    }
}

fn connector(
    engine: Engine,
    profile: &ConnectionProfile,
    password: Option<&str>,
) -> MysqlConnector {
    MysqlConnector {
        engine,
        options: options(profile, password),
        host: profile.host.trim().to_string(),
        ssl: profile.ssl,
        root_cert: profile.ssl_root_cert.clone(),
    }
}

fn options(profile: &ConnectionProfile, password: Option<&str>) -> OptsBuilder {
    let given = |value: &str| Some(value.trim().to_string()).filter(|value| !value.is_empty());
    OptsBuilder::default()
        .ip_or_hostname(given(&profile.host).unwrap_or_else(|| "localhost".into()))
        .tcp_port(profile.port.unwrap_or(3306))
        .user(Some(given(&profile.user).unwrap_or_else(|| "root".into())))
        .pass(password)
        .db_name(given(&profile.database))
        .prefer_socket(false)
        .client_found_rows(true)
        .tcp_keepalive(Some(KEEPALIVE_IDLE))
}

struct MysqlConnector {
    engine: Engine,
    options: OptsBuilder,
    host: String,
    ssl: SslMode,
    root_cert: String,
}

impl MysqlConnector {
    fn server_name(&self) -> String {
        match self.host.trim_start_matches('[').trim_end_matches(']') {
            "" => "localhost".into(),
            name => name.into(),
        }
    }

    fn tls_options(&self, tunnelled: bool) -> Result<SslOpts> {
        if !self.ssl.verifies() {
            return Ok(SslOpts::default()
                .with_danger_accept_invalid_certs(true)
                .with_danger_skip_domain_validation(true));
        }
        let roots = tls::root_certificates(self.ssl, &self.root_cert)?
            .into_iter()
            .map(|certificate| certificate.to_vec().into())
            .collect();
        let verified = SslOpts::default()
            .with_disable_built_in_roots(true)
            .with_root_certs(roots);
        Ok(if self.ssl == SslMode::VerifyCa {
            verified
                .with_danger_skip_domain_validation(true)
                .with_danger_tls_hostname_override(Some(NAME_THAT_TRIPS_THE_SKIP))
        } else if tunnelled {
            verified.with_danger_tls_hostname_override(Some(self.server_name()))
        } else {
            verified
        })
    }

    fn transport(&self, options: &Opts) -> Transport {
        if options.ssl_opts().is_none() {
            Transport::Plain
        } else if self.ssl.verifies() {
            Transport::Verified
        } else {
            Transport::Encrypted
        }
    }

    async fn dial(
        &self,
        options: OptsBuilder,
        tls: Option<SslOpts>,
    ) -> std::result::Result<(Conn, Opts), MysqlError> {
        let plain = || Opts::from(options.clone());
        let preferred = match tls {
            Some(tls) => options.clone().ssl_opts(tls).into(),
            None => plain(),
        };
        match Conn::new(preferred.clone()).await {
            Err(MysqlError::Driver(DriverError::NoClientSslFlagFromServer))
                if self.ssl == SslMode::Prefer =>
            {
                Ok((Conn::new(plain()).await?, plain()))
            }
            connected => Ok((connected?, preferred)),
        }
    }

    async fn configure(&self, connection: &mut Conn) -> std::result::Result<Server, MysqlError> {
        connection.query_drop("SET NAMES utf8mb4").await?;
        connection
            .query_drop("SET SESSION sql_mode = REPLACE(@@sql_mode, 'NO_BACKSLASH_ESCAPES', '')")
            .await?;
        let version: Option<String> = connection.query_first("SELECT VERSION()").await?;
        let server = Server::of(&version.unwrap_or_default());
        match server {
            Server::Mysql => {}
            Server::Mariadb => connection.query_drop(ORACLE_MODE_OFF).await?,
            Server::Tidb => {
                connection.query_drop(PESSIMISTIC_LOCKS).await?;
                match connection.query_drop(SERVER_SETTINGS_NEED_GLOBAL).await {
                    Err(MysqlError::Server(server)) if server.code == UNKNOWN_VARIABLE => {}
                    applied => applied?,
                }
            }
        }
        Ok(server)
    }
}

#[async_trait]
impl Connector for MysqlConnector {
    fn engine(&self) -> Engine {
        self.engine
    }

    async fn open(&self, forwarded: Option<u16>) -> Result<Opened> {
        let failed = |error: MysqlError| {
            tls::rejection(&error, &self.host)
                .unwrap_or_else(|| Error::Connection(describe(&error)))
        };
        let tls = match self.ssl {
            SslMode::Disable => None,
            _ => Some(self.tls_options(forwarded.is_some())?),
        };
        let options = match forwarded {
            Some(port) => self
                .options
                .clone()
                .ip_or_hostname("127.0.0.1")
                .tcp_port(port),
            None => self.options.clone(),
        };
        let (mut connection, options) = self.dial(options, tls).await.map_err(failed)?;
        let server = self.configure(&mut connection).await.map_err(failed)?;
        if !server.answers_to(self.engine) {
            return Err(Error::Refused(Refusal::WrongServer(server.engine())));
        }
        let thread = connection
            .query_first("SELECT CONNECTION_ID()")
            .await
            .map_err(failed)?
            .unwrap_or_else(|| u64::from(connection.id()));
        let transport = Some(self.transport(&options));
        let interrupter = Arc::new(MysqlInterrupter { options, thread });
        let link = Box::new(MysqlLink {
            connection,
            server,
            read_only: false,
            broken: false,
            limits_before: None,
            inexact: None,
            mode_before_import: None,
            heard: ServerMessages::default(),
        });
        Ok(Opened {
            server: server.engine(),
            link,
            interrupter,
            transport,
        })
    }
}

struct MysqlInterrupter {
    options: Opts,
    thread: u64,
}

#[async_trait]
impl Interrupter for MysqlInterrupter {
    async fn interrupt(&self) {
        if let Ok(mut killer) = Conn::new(self.options.clone()).await {
            let _ = killer
                .query_drop(format!("KILL QUERY {}", self.thread))
                .await;
            let _ = killer.disconnect().await;
        }
    }
}

fn describe(error: &MysqlError) -> String {
    match error {
        MysqlError::Server(server) => server.message.clone(),
        other => other.to_string(),
    }
}

fn syntax_error_line(error: &MysqlError) -> Option<usize> {
    let MysqlError::Server(server) = error else {
        return None;
    };
    if server.code != PARSE_ERROR && server.code != SYNTAX_ERROR {
        return None;
    }
    let (_, line) = server.message.rsplit_once(" at line ")?;
    line.parse::<usize>().ok()?.checked_sub(1)
}

type Settings = (String, String, String, Option<String>, String);

struct MysqlLink {
    connection: Conn,
    server: Server,
    read_only: bool,
    broken: bool,
    limits_before: Option<(u64, u64, u64)>,
    inexact: Option<Settings>,
    mode_before_import: Option<String>,
    heard: ServerMessages,
}

impl MysqlLink {
    fn failure(&mut self, error: MysqlError) -> Error {
        self.broken |= error.is_fatal();
        match &error {
            MysqlError::Server(server) if self.read_only && server.code == READ_ONLY_VIOLATION => {
                Error::ReadOnly
            }
            _ if error.is_fatal() => Error::Connection(describe(&error)),
            _ => Error::Query(describe(&error)),
        }
    }

    async fn refuse_setting(&mut self, found: &str) -> Result<()> {
        let changed: Option<bool> = self
            .connection
            .query_first(found)
            .await
            .map_err(|error| self.failure(error))?;
        match changed {
            Some(false) => Ok(()),
            _ => Err(Error::Refused(Refusal::SessionSettings)),
        }
    }

    async fn command(&mut self, statement: &str) -> Result<()> {
        self.connection
            .query_drop(statement)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn listen(&mut self, failure: Option<&MysqlError>) {
        let raised = match failure {
            Some(MysqlError::Server(server)) => Some((server.code, server.message.clone())),
            Some(error) if error.is_fatal() => return,
            Some(_) => None,
            None if self.connection.get_warnings() == 0 => return,
            None => None,
        };
        let counted = u64::from(self.connection.get_warnings());
        let heard_before = self.heard.kept.len() as u64 + self.heard.dropped;
        let asked = format!("SHOW WARNINGS LIMIT {}", KEPT_MESSAGES + 1);
        let Ok(mut found) = self
            .connection
            .query::<(String, u16, String), _>(asked)
            .await
        else {
            return;
        };
        if let Some((code, message)) = raised
            && let Some(index) = found.iter().rposition(|(level, found_code, text)| {
                level == "Error" && *found_code == code && *text == message
            })
        {
            found.remove(index);
        }
        for (level, code, text) in found {
            self.heard.push(ServerMessage {
                severity: match level.as_str() {
                    "Error" => Severity::Error,
                    "Warning" => Severity::Warning,
                    _ => Severity::Notice,
                },
                code: code.to_string(),
                text,
            });
        }
        if failure.is_none() {
            let shown = self.heard.kept.len() as u64 + self.heard.dropped - heard_before;
            self.heard.dropped += counted.saturating_sub(shown);
        }
    }

    async fn change(&mut self, statement: &str) -> Result<(u64, Option<u64>)> {
        let done = self.connection.query_drop(statement).await;
        let affected = self.connection.affected_rows();
        let generated = self.connection.last_insert_id();
        self.listen(done.as_ref().err()).await;
        done.map_err(|error| self.failure(error))?;
        Ok((affected, generated))
    }

    async fn read(&mut self, statement: &str, max_rows: usize) -> Result<Outcome> {
        let read = rows::read(&mut self.connection, statement, max_rows).await;
        self.listen(read.as_ref().err()).await;
        read.map_err(|error| {
            let line = syntax_error_line(&error);
            match (self.failure(error), line) {
                (Error::Query(message), Some(line)) => Error::QueryAt {
                    message,
                    at: ErrorAt::Line(line),
                },
                (failure, _) => failure,
            }
        })
    }

    async fn bounded(&mut self, statement: &str, max_rows: usize) -> Result<Outcome> {
        let limit = u64::try_from(max_rows)
            .unwrap_or(u64::MAX)
            .saturating_add(1);
        self.command(&format!("SET SESSION sql_select_limit = {limit}"))
            .await?;
        let outcome = self.read(statement, max_rows).await;
        if self
            .command("SET SESSION sql_select_limit = DEFAULT")
            .await
            .is_err()
        {
            self.broken = true;
        }
        outcome
    }
}

fn repeats(shown: &str) -> String {
    let shown = text_literal(Dialect::Mysql, shown);
    let others: Vec<String> = OVERLAPS
        .iter()
        .flat_map(|seconds| [*seconds, -seconds])
        .map(|seconds| {
            format!(
                "CAST(FROM_UNIXTIME(UNIX_TIMESTAMP({shown}) + {seconds}) AS DATETIME(6)) \
                 = CAST({shown} AS DATETIME(6))"
            )
        })
        .collect();
    format!("SELECT COALESCE({}, FALSE)", others.join(" OR "))
}

fn turns_on_oracle_mode(script: &str) -> bool {
    statements(script, Dialect::Mysql).into_iter().any(|range| {
        let single = script[range].to_ascii_lowercase();
        first_word(&single, Dialect::Mysql).as_deref() == Some("SET")
            && single.contains("sql_mode")
            && single.contains("oracle")
    })
}

fn may_change_modes(script: &str) -> bool {
    let script = script.to_ascii_lowercase();
    ["sql_mode", "execute", "call"]
        .iter()
        .any(|word| script.contains(word))
}

fn selects(statement: &str) -> bool {
    let ranges = statements(statement, Dialect::Mysql);
    let [range] = ranges.as_slice() else {
        return false;
    };
    let head = statement[range.clone()]
        .trim_start_matches(|c: char| c == '(' || c.is_whitespace())
        .to_ascii_uppercase();
    (head.starts_with("SELECT") || head.starts_with("WITH"))
        && risk_of(statement, Dialect::Mysql) == Risk::Read
}

#[async_trait]
impl Link for MysqlLink {
    async fn is_alive(&mut self) -> bool {
        !self.broken && self.connection.ping().await.is_ok()
    }

    async fn databases(&mut self) -> Result<Vec<String>> {
        self.schemas().await
    }

    async fn schemas(&mut self) -> Result<Vec<String>> {
        catalog::schemas(&mut self.connection)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn tables(&mut self, schema: &str) -> Result<Vec<TableSummary>> {
        catalog::tables(&mut self.connection, schema)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn structure(&mut self, table: &TableRef) -> Result<TableStructure> {
        catalog::structure(&mut self.connection, table)
            .await
            .map_err(|error| self.failure(error))?
            .ok_or_else(|| {
                Error::Query(format!(
                    "Table '{}.{}' doesn't exist",
                    table.schema, table.name
                ))
            })
    }

    async fn objects(&mut self, schema: &str) -> Result<Vec<SchemaObject>> {
        catalog::objects(&mut self.connection, schema)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn definition(&mut self, object: &SchemaObject) -> Result<Option<String>> {
        catalog::definition(&mut self.connection, object)
            .await
            .map_err(|error| self.failure(error))
    }

    fn take_messages(&mut self) -> ServerMessages {
        std::mem::take(&mut self.heard)
    }

    async fn server_sessions(&mut self) -> Result<ServerSessions> {
        activity::list(&mut self.connection, self.server)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn end_session(&mut self, seen: &ServerSession, action: SessionAction) -> Result<()> {
        match activity::end(&mut self.connection, seen, action).await {
            Ok(None) => Ok(()),
            Ok(Some(refusal)) => Err(Error::Refused(refusal)),
            Err(MysqlError::Server(server)) if server.code == UNKNOWN_THREAD => {
                Err(Error::Refused(Refusal::SessionChanged))
            }
            Err(error) => Err(self.failure(error)),
        }
    }

    async fn query(&mut self, statement: &str, max_rows: usize) -> Result<Outcome> {
        self.take_messages();
        let guarded = self.server == Server::Mariadb;
        if guarded && turns_on_oracle_mode(statement) {
            return Err(Error::Refused(Refusal::OracleMode));
        }
        let outcome = if selects(statement) {
            self.bounded(statement, max_rows).await
        } else {
            self.read(statement, max_rows).await
        };
        if guarded && may_change_modes(statement) && self.command(ORACLE_MODE_OFF).await.is_err() {
            self.broken = true;
        }
        outcome
    }

    async fn run(&mut self, statement: &str) -> Result<u64> {
        Ok(self.change(statement).await?.0)
    }

    async fn mark_transaction(&mut self) -> Result<()> {
        self.command(MARK_TRANSACTION).await
    }

    async fn check_transaction(&mut self) -> Result<()> {
        match self.connection.query_drop(CHECK_TRANSACTION).await {
            Ok(()) => Ok(()),
            Err(MysqlError::Server(server)) if server.code == NO_SUCH_SAVEPOINT => {
                Err(Error::Refused(Refusal::TransactionEnded))
            }
            Err(error) => Err(self.failure(error)),
        }
    }

    async fn unwritable_columns(&mut self, table: &TableRef) -> Result<Vec<String>> {
        catalog::bit_columns(&mut self.connection, table)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn key_settings(&mut self) -> Result<String> {
        self.connection
            .query_first(KEY_SETTINGS)
            .await
            .map(Option::unwrap_or_default)
            .map_err(|error| self.failure(error))
    }

    async fn refuse_other_charset(&mut self) -> Result<()> {
        self.refuse_setting(OTHER_CHARSET).await
    }

    async fn refuse_inexact_keys(
        &mut self,
        table: &TableRef,
        keys: &[ColumnValues],
        loaded_here: bool,
    ) -> Result<()> {
        self.refuse_setting(PLAIN_BACKSLASHES).await?;
        if keys.is_empty() {
            return Ok(());
        }
        let instants = catalog::timestamp_columns(&mut self.connection, table)
            .await
            .map_err(|error| self.failure(error))?;
        for (column, cell) in keys.iter().flatten() {
            let Some(shown) = cell.as_text().filter(|_| instants.contains(column)) else {
                continue;
            };
            if !loaded_here {
                return Err(Error::Refused(Refusal::SessionSettings));
            }
            let repeated: Option<bool> = self
                .connection
                .query_first(repeats(shown))
                .await
                .map_err(|error| self.failure(error))?;
            if repeated == Some(true) {
                return Err(Error::Refused(Refusal::InexactKey(column.clone())));
            }
        }
        Ok(())
    }

    async fn non_transactional(&mut self, tables: &[TableRef]) -> Result<Option<String>> {
        for table in tables {
            let found: Option<String> = self
                .connection
                .exec_first(
                    NON_TRANSACTIONAL,
                    (&table.schema, &table.schema, &table.name),
                )
                .await
                .map_err(|error| self.failure(error))?;
            if found.is_some() {
                return Ok(found);
            }
        }
        Ok(None)
    }

    async fn stream(
        &mut self,
        statement: &str,
        own_transaction: bool,
        sink: &mut dyn RowSink,
    ) -> Result<()> {
        if own_transaction {
            let start = match self.server {
                Server::Tidb => "START TRANSACTION",
                Server::Mysql | Server::Mariadb => "START TRANSACTION READ ONLY",
            };
            self.command(start).await?;
        }
        let poured = rows::pour(&mut self.connection, statement, statement, sink)
            .await
            .map_err(|error| self.failure(error))
            .and_then(|written| written);
        if own_transaction && self.command("ROLLBACK").await.is_err() {
            self.broken = true;
        }
        poured
    }

    async fn read_only_query(&mut self, statement: &str, answer: &mut Answer) -> Result<()> {
        let limit = answer.limits.time;
        let rows = answer.limits.rows.saturating_add(1);
        let selects = format!("SET SESSION max_execution_time = {}", limit.as_millis());
        if self.command(&selects).await.is_err() {
            let mariadb = format!("SET SESSION max_statement_time = {}", limit.as_secs_f64());
            self.command(&mariadb).await?;
        }
        let written: String = statement
            .bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        for step in [
            "SET SESSION TRANSACTION READ ONLY".to_string(),
            "START TRANSACTION READ ONLY".to_string(),
            format!("SET @raica_statement = CONVERT(X'{written}' USING utf8mb4)"),
            "PREPARE raica_read FROM @raica_statement".to_string(),
            format!("SET SESSION sql_select_limit = {rows}"),
        ] {
            self.command(&step).await?;
        }
        let answered = rows::pour(
            &mut self.connection,
            statement,
            "EXECUTE raica_read",
            answer,
        )
        .await
        .map_err(|error| self.failure(error));
        let rolled_back = self.command("ROLLBACK").await;
        answered??;
        rolled_back
    }

    async fn begin_import(&mut self) -> Result<()> {
        self.mode_before_import = self
            .connection
            .query_first("SELECT @@SESSION.sql_mode")
            .await
            .map_err(|error| self.failure(error))?;
        self.command(IMPORT_MODE).await
    }

    async fn end_import(&mut self) -> Result<()> {
        let Some(mode) = self.mode_before_import.as_deref() else {
            return Ok(());
        };
        let restore = format!(
            "SET SESSION sql_mode = {}",
            text_literal(Dialect::Mysql, mode)
        );
        self.command(&restore).await?;
        self.mode_before_import = None;
        Ok(())
    }

    async fn begin_safe_run(&mut self) -> Result<()> {
        self.limits_before = self
            .connection
            .query_first(
                "SELECT @@SESSION.innodb_lock_wait_timeout, @@SESSION.lock_wait_timeout, \
                 @@SESSION.wait_timeout",
            )
            .await
            .map_err(|error| self.failure(error))?;
        self.command(SAFE_RUN_LIMITS).await?;
        self.command("START TRANSACTION").await?;
        self.mark_transaction().await
    }

    async fn count_safe_run(&mut self, ran: &[Ran]) -> Result<Counted> {
        reach::count(&mut self.connection, ran)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn roll_back_safe_run(&mut self) -> Result<bool> {
        self.command("ROLLBACK").await?;
        if self.connection.get_warnings() == 0 {
            return Ok(false);
        }
        let warnings: Vec<(String, u16, String)> = self
            .connection
            .query("SHOW WARNINGS")
            .await
            .map_err(|error| self.failure(error))?;
        Ok(warnings
            .iter()
            .any(|(_, code, _)| *code == CHANGES_NOT_UNDONE))
    }

    async fn undo_table(
        &mut self,
        target: &WriteTarget,
        _reversed: Reversed,
    ) -> Result<std::result::Result<UndoTable, NoUndo>> {
        undo::table(&mut self.connection, target)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn exact_rows(&mut self, sql: &str, columns: &[UndoColumn]) -> Result<Vec<Vec<String>>> {
        undo::literals(&mut self.connection, sql, columns)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn matching_rows(
        &mut self,
        table: &UndoTable,
        _reversed: Reversed,
        condition: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Vec<String>>> {
        let filter = condition
            .map(|condition| format!(" WHERE ({condition}\n)"))
            .unwrap_or_default();
        let sql = format!(
            "{}{filter} LIMIT {limit} FOR UPDATE",
            selection(Dialect::Mysql, table)
        );
        self.exact_rows(&sql, &table.columns).await
    }

    async fn insert_row(
        &mut self,
        statement: &str,
        table: &UndoTable,
        values: &ColumnValues,
    ) -> Result<(u64, Option<Vec<String>>)> {
        let keys = keys_of(table);
        let numbered = undo::numbered_column(&mut self.connection, &table.table)
            .await
            .map_err(|error| self.failure(error))?;
        let typed = |name: &str| {
            let (_, cell) = values.iter().find(|(column, _)| column == name)?;
            cell.as_text()
                .map(|value| text_literal(Dialect::Mysql, value))
        };
        let selection = selection(Dialect::Mysql, &keys);
        let matching = |terms: &Vec<(String, String)>| {
            let condition = terms
                .iter()
                .map(|(column, value)| {
                    format!("{} = {value}", quote_identifier(Dialect::Mysql, column))
                })
                .collect::<Vec<_>>()
                .join(" AND ");
            format!("{selection} WHERE {condition} FOR UPDATE")
        };
        let all_typed: Option<Vec<(String, String)>> = keys
            .columns
            .iter()
            .map(|column| Some((column.name.clone(), typed(&column.name)?)))
            .collect();
        let taken = match &all_typed {
            Some(terms) => !self
                .exact_rows(&matching(terms), &keys.columns)
                .await?
                .is_empty(),
            None => false,
        };
        let (added, generated) = self.change(statement).await?;
        let named: Option<Vec<(String, String)>> = keys
            .columns
            .iter()
            .map(|column| {
                let value = match generated {
                    Some(number) if numbered.as_ref() == Some(&column.name) => number.to_string(),
                    _ => typed(&column.name)?,
                };
                Some((column.name.clone(), value))
            })
            .collect();
        let Some(named) = named.filter(|_| generated.is_some() || !taken) else {
            return Ok((added, None));
        };
        let mut rows = self.exact_rows(&matching(&named), &keys.columns).await?;
        Ok((added, rows.pop().filter(|_| rows.is_empty())))
    }

    async fn unfaithful_column(
        &mut self,
        table: &UndoTable,
        condition: &str,
    ) -> Result<Option<String>> {
        undo::unfaithful_column(&mut self.connection, table, condition)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn enter_exact(&mut self) -> Result<()> {
        if self.inexact.is_none() {
            self.inexact = self
                .connection
                .query_first(SETTINGS_BEFORE_EXACT)
                .await
                .map_err(|error| self.failure(error))?;
        }
        self.command(EXACT).await
    }

    async fn leave_exact(&mut self) -> Result<()> {
        let Some((zone, mode, client, results, collation)) = self.inexact.take() else {
            return Ok(());
        };
        let results = results.map_or_else(
            || "NULL".to_string(),
            |results| text_literal(Dialect::Mysql, &results),
        );
        self.command(&format!(
            "SET SESSION time_zone = {}, SESSION sql_mode = {}, \
             SESSION character_set_client = {}, SESSION character_set_results = {results}, \
             SESSION collation_connection = {}",
            text_literal(Dialect::Mysql, &zone),
            text_literal(Dialect::Mysql, &mode),
            text_literal(Dialect::Mysql, &client),
            text_literal(Dialect::Mysql, &collation)
        ))
        .await
    }

    async fn end_safe_run(&mut self) -> Result<()> {
        self.leave_exact().await?;
        match self.limits_before.take() {
            Some((row_lock, metadata_lock, idle)) => {
                self.command(&format!(
                    "SET SESSION innodb_lock_wait_timeout = {row_lock}, \
                     SESSION lock_wait_timeout = {metadata_lock}, SESSION wait_timeout = {idle}"
                ))
                .await
            }
            None => Ok(()),
        }
    }

    async fn backend(&mut self) -> Result<Option<u64>> {
        Ok(Some(u64::from(self.connection.id())))
    }

    async fn blocked_by(&mut self, backend: u64) -> Result<Vec<String>> {
        let blocked = match self.server {
            Server::Mariadb => MARIADB_BLOCKED,
            Server::Mysql | Server::Tidb => BLOCKED,
        };
        let waiting: Vec<(u64, String)> = self
            .connection
            .exec(blocked, (backend,))
            .await
            .map_err(|error| self.failure(error))?;
        Ok(waiting.into_iter().map(|(_, query)| query).collect())
    }

    async fn transaction_status(
        &mut self,
        _expected: LinkTransaction,
        _failed: bool,
    ) -> Result<LinkTransaction> {
        self.connection
            .ping()
            .await
            .map_err(|error| self.failure(error))?;
        let inside = self.connection.last_ok_packet().is_some_and(|packet| {
            packet
                .status_flags()
                .contains(StatusFlags::SERVER_STATUS_IN_TRANS)
        });
        Ok(if inside {
            LinkTransaction::Active
        } else {
            LinkTransaction::Idle
        })
    }

    async fn set_read_only(&mut self, read_only: bool) -> Result<()> {
        if self.server == Server::Tidb {
            self.read_only = read_only;
            return Ok(());
        }
        let access = if read_only { "ONLY" } else { "WRITE" };
        self.command(&format!("SET SESSION TRANSACTION READ {access}"))
            .await?;
        self.read_only = read_only;
        Ok(())
    }

    async fn use_schema(&mut self, schema: &str) -> Result<()> {
        let schema = quote_identifier(Dialect::Mysql, schema);
        self.command(&format!("USE {schema}")).await
    }

    async fn current_schema(&mut self) -> Result<Option<String>> {
        self.connection
            .query_first::<Option<String>, _>("SELECT DATABASE()")
            .await
            .map(Option::flatten)
            .map_err(|error| self.failure(error))
    }

    async fn shield(&mut self) -> Result<()> {
        Ok(())
    }

    async fn unshield(&mut self) -> Result<()> {
        Ok(())
    }

    async fn read_page(&mut self, statement: &str, max_rows: usize) -> Result<Outcome> {
        self.query(statement, max_rows).await
    }

    async fn rows_for(
        &mut self,
        table: &UndoTable,
        reversed: Reversed,
        conditions: &[String],
    ) -> Result<Vec<Option<Vec<String>>>> {
        one_row_each(self, table, reversed, conditions).await
    }
}
