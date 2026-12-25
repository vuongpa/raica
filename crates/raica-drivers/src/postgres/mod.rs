mod activity;
mod catalog;
mod error;
mod reach;
mod rows;
mod undo;

use std::{
    collections::HashMap,
    future::poll_fn,
    net::{IpAddr, Ipv4Addr},
    path::PathBuf,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use raica_domain::{
    Address, ColumnValues, ConnectionProfile, Dialect, Driver, Engine, Error, Feature, Impact,
    NoUndo, Outcome, ReadLimits, Refusal, Result, ResultSet, Reversed, RowEffect, RowSink,
    SchemaObject, ServerMessage, ServerMessages, ServerSession, ServerSessions, Session,
    SessionAction, Severity, SslMode, TableRef, TableStructure, TableSummary, Transport, Uncounted,
    UndoColumn, UndoTable,
    sql::{Risk, WriteTarget, first_word, qualified_name, quote_identifier, risk_of, statements},
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_postgres::{
    AsyncMessage, CancelToken, Client, Config, Connection, config,
    error::{DbError, Severity as Level, SqlState},
};
use tokio_postgres_rustls::MakeRustlsConnect;

use crate::{
    lease::declared,
    link::{Connector, Counted, Interrupter, Link, LinkTransaction, Opened, Ran},
    read_only::{self, Answer},
    session::ManagedSession,
    tls,
    tunnel::{self, Forward},
    undo::{keys_of, selection},
};

const PARSEABLE: &str = "SET LOCAL DateStyle = 'ISO'; SET LOCAL IntervalStyle = 'postgres'; \
    SET LOCAL extra_float_digits = 3; ";
const SESSION_FORMATS: &str = "SET standard_conforming_strings = on; SET DateStyle = 'ISO'; \
    SET IntervalStyle = 'postgres'; SET extra_float_digits = 3";
const SENDS_UTF8: &str = "SELECT current_setting('client_encoding') = 'UTF8'";
const KEY_SETTINGS: &str =
    "SELECT current_setting('client_encoding') || ' ' || current_setting('lc_monetary')";
const READ_ONLY_DEFAULT: &str = "SET default_transaction_read_only = on";
const CHECK_TRANSACTION: &str = "SAVEPOINT raica_proof; RELEASE SAVEPOINT raica_proof";
const READ_ONLY_NOW: &str = "SHOW transaction_read_only";
const WRITABLE_AGAIN: &str = "SET LOCAL transaction_read_only = off";
const KEPT_OFF: [&str; 2] = ["autocommit_before_ddl", "force_savepoint_restart"];
const KEEP_ROLLBACK_POSSIBLE: &str =
    "SET autocommit_before_ddl = off; SET force_savepoint_restart = off";
const KEEPALIVE_IDLE: Duration = Duration::from_secs(30);
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(10);
const KEEPALIVE_RETRIES: u32 = 3;
const UNANSWERED_LIMIT: Duration = Duration::from_secs(30);
const BEGIN_SAFE_RUN: &str = "BEGIN; \
    SET LOCAL lock_timeout = '5s'; \
    SET LOCAL statement_timeout = '60s'; \
    SET LOCAL idle_in_transaction_session_timeout = '45s'";
const TUPLE_COUNTS: &str = "SELECT relid::int8, schemaname::text, relname::text, \
    n_tup_ins, n_tup_upd, n_tup_del FROM pg_stat_xact_user_tables \
    ORDER BY schemaname, relname";
const EXPORT_BATCH: usize = 1000;
const ANSWER_BATCH: usize = 20;
const BLOCKED: &str = "SELECT left(query, 300) FROM pg_stat_activity \
    WHERE $1 = ANY(pg_blocking_pids(pid))";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Server {
    Postgres,
    Cockroach,
}

impl Server {
    fn engine(self) -> Engine {
        match self {
            Server::Postgres => Engine::Postgres,
            Server::Cockroach => Engine::Cockroach,
        }
    }
}

pub(crate) struct PostgresDriver {
    pub(crate) ssh: PathBuf,
    pub(crate) engine: Engine,
}

#[async_trait]
impl Driver for PostgresDriver {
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
        let connector = connector(self.engine, profile, password);
        read_only::query(connector, forward, statement, limits).await
    }

    async fn test_tunnel(&self, profile: &ConnectionProfile) -> Result<()> {
        tunnel::probe(&self.ssh, profile).await
    }
}

fn standard_address(engine: Engine) -> (u16, &'static str) {
    match engine.capabilities().address {
        Address::Server { port, user } => (port, user),
        Address::File => (0, ""),
    }
}

fn connector(
    engine: Engine,
    profile: &ConnectionProfile,
    password: Option<&str>,
) -> PostgresConnector {
    PostgresConnector {
        engine,
        config: configuration(engine, profile, password),
        port: profile.port.unwrap_or(standard_address(engine).0),
        host: profile.host.trim().to_string(),
        ssl: profile.ssl,
        root_cert: profile.ssl_root_cert.clone(),
        show_all_databases: profile.show_all_databases,
    }
}

fn configuration(engine: Engine, profile: &ConnectionProfile, password: Option<&str>) -> Config {
    let or = |value: &str, fallback: &str| match value.trim() {
        "" => fallback.to_string(),
        value => value.to_string(),
    };
    let user = or(&profile.user, standard_address(engine).1);
    let database = match engine {
        Engine::Cockroach => "defaultdb",
        _ => &user,
    };
    let mut config = Config::new();
    config
        .host(or(&profile.host, "localhost"))
        .dbname(or(&profile.database, database))
        .user(user)
        .application_name("raica")
        .keepalives_idle(KEEPALIVE_IDLE)
        .keepalives_interval(KEEPALIVE_INTERVAL)
        .keepalives_retries(KEEPALIVE_RETRIES)
        .tcp_user_timeout(UNANSWERED_LIMIT)
        .ssl_mode(match profile.ssl {
            SslMode::Disable => config::SslMode::Disable,
            SslMode::Prefer => config::SslMode::Prefer,
            SslMode::Require | SslMode::VerifyCa | SslMode::VerifyFull => config::SslMode::Require,
        });
    if let Some(password) = password {
        config.password(password);
    }
    config
}

struct PostgresConnector {
    engine: Engine,
    config: Config,
    port: u16,
    host: String,
    ssl: SslMode,
    root_cert: String,
    show_all_databases: bool,
}

impl PostgresConnector {
    fn transport(&self, encrypted: bool) -> Option<Transport> {
        if self.host.starts_with('/') {
            None
        } else if !encrypted {
            Some(Transport::Plain)
        } else if self.ssl.verifies() {
            Some(Transport::Verified)
        } else {
            Some(Transport::Encrypted)
        }
    }
}

#[async_trait]
impl Connector for PostgresConnector {
    fn engine(&self) -> Engine {
        self.engine
    }

    async fn open(&self, forwarded: Option<u16>) -> Result<Opened> {
        let mut config = self.config.clone();
        config.port(forwarded.unwrap_or(self.port));
        if forwarded.is_some() {
            config.hostaddr(IpAddr::V4(Ipv4Addr::LOCALHOST));
        }
        let handshake = Arc::new(AtomicBool::new(false));
        let tls = MakeRustlsConnect::new(tls::client_config(
            self.ssl,
            &self.root_cert,
            handshake.clone(),
        )?);
        let (client, connection) = config.connect(tls.clone()).await.map_err(|failed| {
            tls::rejection(&failed, &self.host).unwrap_or_else(|| error::connection(failed))
        })?;
        let server = match connection.parameter("crdb_version") {
            Some(_) => Server::Cockroach,
            None => Server::Postgres,
        };
        if server.engine() != self.engine {
            return Err(Error::Refused(Refusal::WrongServer(server.engine())));
        }
        let heard = Arc::new(Mutex::new(ServerMessages::default()));
        tokio::spawn(listen(connection, heard.clone()));
        client
            .batch_execute(SESSION_FORMATS)
            .await
            .map_err(error::connection)?;
        let interrupter = Arc::new(PostgresInterrupter {
            token: client.cancel_token(),
            tls,
        });
        let link = Box::new(PostgresLink {
            client,
            server,
            read_only: false,
            restore_writable: false,
            show_all_databases: self.show_all_databases,
            counted_before: HashMap::new(),
            heard,
        });
        Ok(Opened {
            server: server.engine(),
            link,
            interrupter,
            transport: self.transport(handshake.load(Ordering::SeqCst)),
        })
    }
}

fn server_message(notice: &DbError) -> ServerMessage {
    let severity = match notice.parsed_severity() {
        Some(Level::Warning) => Severity::Warning,
        Some(Level::Error | Level::Fatal | Level::Panic) => Severity::Error,
        Some(Level::Info | Level::Log | Level::Debug) => Severity::Info,
        Some(Level::Notice) | None => Severity::Notice,
    };
    let mut text = notice.message().to_string();
    for (label, more) in [("DETAIL", notice.detail()), ("HINT", notice.hint())] {
        if let Some(more) = more {
            text.push_str(&format!("\n{label}: {more}"));
        }
    }
    let code = notice.code().code();
    ServerMessage {
        severity,
        code: if code == "00000" { "" } else { code }.to_string(),
        text,
    }
}

async fn listen<S, T>(mut connection: Connection<S, T>, heard: Arc<Mutex<ServerMessages>>)
where
    S: AsyncRead + AsyncWrite + Unpin,
    T: AsyncRead + AsyncWrite + Unpin,
{
    while let Some(Ok(message)) = poll_fn(|context| connection.poll_message(context)).await {
        if let AsyncMessage::Notice(notice) = message {
            heard
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(server_message(&notice));
        }
    }
}

struct PostgresInterrupter {
    token: CancelToken,
    tls: MakeRustlsConnect,
}

#[async_trait]
impl Interrupter for PostgresInterrupter {
    async fn interrupt(&self) {
        let _ = self.token.cancel_query(self.tls.clone()).await;
    }
}

struct PostgresLink {
    client: Client,
    server: Server,
    read_only: bool,
    restore_writable: bool,
    show_all_databases: bool,
    counted_before: HashMap<i64, [i64; 3]>,
    heard: Arc<Mutex<ServerMessages>>,
}

fn leading_keyword(statement: &str) -> String {
    statement
        .trim_start_matches(|c: char| c == '(' || c.is_whitespace())
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect::<String>()
        .to_ascii_uppercase()
}

fn turns_on(script: &str) -> Option<&'static str> {
    statements(script, Dialect::Postgres)
        .into_iter()
        .find_map(|range| {
            let single = script[range].to_ascii_lowercase();
            let writes_setting = matches!(
                first_word(&single, Dialect::Postgres).as_deref(),
                Some("SET" | "RESET")
            ) || single.contains("set_config");
            KEPT_OFF
                .into_iter()
                .find(|setting| writes_setting && single.contains(setting))
        })
}

impl PostgresLink {
    fn failure(&self, error: tokio_postgres::Error) -> Error {
        error::query(error, self.read_only)
    }

    fn failure_in(&self, error: tokio_postgres::Error, sent: &str, base: usize) -> Error {
        let position = error
            .as_db_error()
            .and_then(|database| database.position())
            .cloned();
        error::located(self.failure(error), position.as_ref(), sent, base)
    }

    fn reject_client_copy(statement: &str) -> Result<()> {
        let streams = statements(statement, Dialect::Postgres)
            .into_iter()
            .any(|range| {
                let single = statement[range].to_ascii_uppercase();
                leading_keyword(&single) == "COPY"
                    && single
                        .split(|c: char| !c.is_ascii_alphanumeric())
                        .any(|word| word == "STDIN" || word == "STDOUT")
            });
        if streams {
            Err(Error::Refused(Refusal::ClientCopy))
        } else {
            Ok(())
        }
    }

    async fn tuple_counts(&mut self) -> Result<Vec<(i64, String, [i64; 3])>> {
        let rows = self
            .client
            .query(TUPLE_COUNTS, &[])
            .await
            .map_err(|error| self.failure(error))?;
        Ok(rows
            .iter()
            .map(|row| {
                let schema: String = row.get(1);
                let name: String = row.get(2);
                let counts = [row.get(3), row.get(4), row.get(5)];
                (row.get(0), format!("{schema}.{name}"), counts)
            })
            .collect())
    }

    async fn writable(&mut self) -> Result<bool> {
        let row = self
            .client
            .query_one(READ_ONLY_NOW, &[])
            .await
            .map_err(|error| self.failure(error))?;
        Ok(row.get::<_, &str>(0) == "off")
    }

    async fn keep_rollback_possible(&mut self) -> Result<()> {
        match self.client.batch_execute(KEEP_ROLLBACK_POSSIBLE).await {
            Err(error) if error.code() != Some(&SqlState::IN_FAILED_SQL_TRANSACTION) => {
                Err(self.failure(error))
            }
            _ => Ok(()),
        }
    }

    async fn in_transaction(&mut self) -> Result<bool> {
        self.probe()
            .await
            .map(|status| status != LinkTransaction::Idle)
            .map_err(|error| self.failure(error))
    }

    async fn probe(&mut self) -> std::result::Result<LinkTransaction, tokio_postgres::Error> {
        let probe = match self.server {
            Server::Cockroach => "SHOW transaction_status",
            Server::Postgres => "SELECT now() <> statement_timestamp()",
        };
        let outcome = match rows::read(&self.client, probe, Default::default(), 1).await {
            Err(error) if error.code() == Some(&SqlState::INVALID_TRANSACTION_STATE) => {
                return self.close_committed().await;
            }
            outcome => outcome?,
        };
        let answer = match &outcome {
            Outcome::Rows(result) => result
                .rows
                .first()
                .and_then(|row| row.first())
                .and_then(|cell| cell.as_text()),
            Outcome::Affected(_) => None,
        };
        Ok(match answer {
            Some("t" | "Open") => LinkTransaction::Active,
            Some("Aborted") => LinkTransaction::Aborted,
            Some("CommitWait") => return self.close_committed().await,
            _ => LinkTransaction::Idle,
        })
    }

    async fn close_committed(
        &mut self,
    ) -> std::result::Result<LinkTransaction, tokio_postgres::Error> {
        self.client.batch_execute("COMMIT").await?;
        Ok(LinkTransaction::Idle)
    }

    async fn pour(&mut self, statement: &str, sink: &mut dyn RowSink) -> Result<()> {
        let prepared = self
            .client
            .prepare(statement)
            .await
            .map_err(|error| self.failure(error))?;
        let cursor = matches!(
            leading_keyword(statement).as_str(),
            "SELECT" | "VALUES" | "TABLE" | "WITH"
        );
        let (fetch, limit) = if cursor {
            let declare = format!("DECLARE raica_export NO SCROLL CURSOR FOR {statement}");
            self.client
                .batch_execute(&declare)
                .await
                .map_err(|error| self.failure(error))?;
            (
                format!("FETCH FORWARD {EXPORT_BATCH} FROM raica_export"),
                EXPORT_BATCH,
            )
        } else {
            (statement.to_string(), usize::MAX)
        };
        loop {
            let outcome = rows::read(
                &self.client,
                &fetch,
                rows::Described::of(&prepared),
                usize::MAX,
            )
            .await
            .map_err(|error| self.failure(error))?;
            let Outcome::Rows(batch) = outcome else {
                return Err(Error::Refused(Refusal::NotExportable));
            };
            let last = !cursor || batch.rows.len() < limit;
            for row in batch.rows {
                sink.row(&batch.columns, row)?;
            }
            if last {
                sink.finish(&batch.columns)?;
                break;
            }
        }
        if cursor {
            self.run("CLOSE raica_export").await?;
        }
        Ok(())
    }

    async fn answer_from(&mut self, statement: &str, answer: &mut Answer) -> Result<()> {
        let prepared = self
            .client
            .prepare(statement)
            .await
            .map_err(|error| self.failure(error))?;
        let cursor = first_word(statement, Dialect::Postgres).is_some_and(|word| {
            matches!(word.as_str(), "SELECT" | "VALUES" | "TABLE" | "WITH" | "(")
        });
        let fetch = if cursor {
            let declare = format!("DECLARE raica_read NO SCROLL CURSOR FOR {statement}");
            self.client
                .batch_execute(&declare)
                .await
                .map_err(|error| self.failure(error))?;
            format!("FETCH FORWARD {ANSWER_BATCH} FROM raica_read")
        } else {
            statement.to_string()
        };
        loop {
            let columns = rows::Described::of(&prepared);
            let received = rows::answer(&self.client, &fetch, columns, answer)
                .await
                .map_err(|error| self.failure(error))?;
            if !cursor {
                return Ok(());
            }
            let Some(received) = received else {
                return Err(Error::Refused(Refusal::NotExportable));
            };
            if received < ANSWER_BATCH || answer.full() {
                return Ok(());
            }
        }
    }

    async fn through_cursor(
        &mut self,
        statement: &str,
        columns: rows::Described,
        max_rows: usize,
        formats: &str,
    ) -> Result<Outcome> {
        let nested = self.in_transaction().await?;
        let formats = if nested { formats } else { PARSEABLE };
        let fetch = max_rows.saturating_add(1).min(i32::MAX as usize);
        let cursor = format!(
            "{formats}DECLARE raica_cursor NO SCROLL CURSOR FOR {statement}\n;FETCH FORWARD {fetch} FROM raica_cursor;CLOSE raica_cursor"
        );
        let script = if nested {
            cursor
        } else {
            format!("BEGIN;{cursor};COMMIT")
        };
        let outcome = rows::read(&self.client, &script, columns, max_rows).await;
        if outcome.is_err() && !nested {
            let _ = self.client.batch_execute("ROLLBACK").await;
        }
        outcome.map_err(|error| self.failure(error))
    }

    async fn answer(&mut self, statement: &str, max_rows: usize, formats: &str) -> Result<Outcome> {
        Self::reject_client_copy(statement)?;
        if self.read_only {
            let _ = self.client.batch_execute(READ_ONLY_DEFAULT).await;
        }
        let mut columns = rows::Described::default();
        if let [range] = statements(statement, Dialect::Postgres).as_slice() {
            let single = &statement[range.clone()];
            let keyword = leading_keyword(single);
            let selects = matches!(keyword.as_str(), "SELECT" | "VALUES" | "TABLE" | "WITH");
            if selects
                || matches!(
                    keyword.as_str(),
                    "SHOW" | "EXPLAIN" | "INSERT" | "UPDATE" | "DELETE" | "MERGE"
                )
            {
                let prepared = self
                    .client
                    .prepare(single)
                    .await
                    .map_err(|error| self.failure_in(error, single, range.start))?;
                columns = rows::Described::of(&prepared);
            }
            if selects
                && self.server == Server::Postgres
                && risk_of(single, Dialect::Postgres) == Risk::Read
            {
                self.take_messages();
                return self
                    .through_cursor(single, columns, max_rows, formats)
                    .await;
            }
        }
        self.take_messages();
        rows::read(&self.client, statement, columns, max_rows)
            .await
            .map_err(|error| self.failure_in(error, statement, 0))
    }
}

#[async_trait]
impl Link for PostgresLink {
    async fn is_alive(&mut self) -> bool {
        !self.client.is_closed() && self.client.batch_execute("").await.is_ok()
    }

    async fn databases(&mut self) -> Result<Vec<String>> {
        catalog::databases(&self.client, self.show_all_databases)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn schemas(&mut self) -> Result<Vec<String>> {
        let mut schemas = catalog::schemas(&self.client)
            .await
            .map_err(|error| self.failure(error))?;
        if self.server == Server::Cockroach {
            schemas.retain(|schema| schema != "crdb_internal");
        }
        Ok(schemas)
    }

    async fn tables(&mut self, schema: &str) -> Result<Vec<TableSummary>> {
        catalog::tables(&self.client, schema)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn structure(&mut self, table: &TableRef) -> Result<TableStructure> {
        let hides_columns = self.server == Server::Cockroach;
        let structure = catalog::structure(&self.client, table, hides_columns)
            .await
            .map_err(|error| self.failure(error))?;
        structure.ok_or_else(|| {
            Error::Query(format!(
                "relation \"{}.{}\" does not exist",
                table.schema, table.name
            ))
        })
    }

    async fn objects(&mut self, schema: &str) -> Result<Vec<SchemaObject>> {
        catalog::objects(&self.client, schema)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn definition(&mut self, object: &SchemaObject) -> Result<Option<String>> {
        catalog::definition(&self.client, object)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn query(&mut self, statement: &str, max_rows: usize) -> Result<Outcome> {
        if self.server == Server::Postgres {
            return self.answer(statement, max_rows, "").await;
        }
        if let Some(setting) = turns_on(statement) {
            return Err(Error::Refused(Refusal::SettingKeptOff(setting.into())));
        }
        self.keep_rollback_possible().await?;
        let outcome = self.answer(statement, max_rows, "").await?;
        self.probe().await.map_err(|error| self.failure(error))?;
        Ok(outcome)
    }

    async fn read_page(&mut self, statement: &str, max_rows: usize) -> Result<Outcome> {
        self.answer(statement, max_rows, PARSEABLE).await
    }

    fn take_messages(&mut self) -> ServerMessages {
        std::mem::take(&mut self.heard.lock().unwrap_or_else(PoisonError::into_inner))
    }

    async fn refuse_other_charset(&mut self) -> Result<()> {
        let row = self
            .client
            .query_one(SENDS_UTF8, &[])
            .await
            .map_err(|error| self.failure(error))?;
        match row.get(0) {
            true => Ok(()),
            false => Err(Error::Refused(Refusal::SessionSettings)),
        }
    }

    async fn key_settings(&mut self) -> Result<String> {
        let row = self
            .client
            .query_one(KEY_SETTINGS, &[])
            .await
            .map_err(|error| self.failure(error))?;
        Ok(row.get(0))
    }

    async fn run(&mut self, statement: &str) -> Result<u64> {
        match rows::read(&self.client, statement, Default::default(), 0)
            .await
            .map_err(|error| self.failure(error))?
        {
            Outcome::Affected(affected) => Ok(affected),
            Outcome::Rows(_) => Ok(0),
        }
    }

    async fn check_transaction(&mut self) -> Result<()> {
        let Err(error) = self.client.batch_execute(CHECK_TRANSACTION).await else {
            return Ok(());
        };
        Err(match error.code() {
            Some(state) if *state == SqlState::IN_FAILED_SQL_TRANSACTION => {
                Error::Refused(Refusal::FailedTransaction)
            }
            Some(state) if *state == SqlState::NO_ACTIVE_SQL_TRANSACTION => {
                Error::Refused(Refusal::TransactionEnded)
            }
            _ => self.failure(error),
        })
    }

    async fn stream(
        &mut self,
        statement: &str,
        own_transaction: bool,
        sink: &mut dyn RowSink,
    ) -> Result<()> {
        let Some(range) = statements(statement, Dialect::Postgres).into_iter().next() else {
            return Err(Error::Refused(Refusal::NotExportable));
        };
        let guard = if own_transaction {
            "BEGIN READ ONLY"
        } else {
            "SET LOCAL transaction_read_only = on"
        };
        if !own_transaction && self.server == Server::Cockroach {
            self.restore_writable = self.writable().await?;
        }
        self.run(&format!("{guard}; {PARSEABLE}")).await?;
        let result = self.pour(&statement[range], sink).await;
        if own_transaction {
            let _ = self.client.batch_execute("ROLLBACK").await;
        }
        result
    }

    async fn read_only_query(&mut self, statement: &str, answer: &mut Answer) -> Result<()> {
        let limit = answer.limits.time.as_millis();
        let begin = format!(
            "BEGIN READ ONLY; SET LOCAL statement_timeout = {limit}; \
             SET LOCAL lock_timeout = {limit}; \
             SET LOCAL idle_in_transaction_session_timeout = {limit}"
        );
        self.client
            .batch_execute(&begin)
            .await
            .map_err(|error| self.failure(error))?;
        let answered = self.answer_from(statement, answer).await;
        let rolled_back = self
            .client
            .batch_execute("ROLLBACK")
            .await
            .map_err(|error| self.failure(error));
        answered.and(rolled_back)
    }

    async fn begin_safe_run(&mut self) -> Result<()> {
        self.client
            .batch_execute(BEGIN_SAFE_RUN)
            .await
            .map_err(|error| self.failure(error))?;
        if self.server == Server::Cockroach {
            return Ok(());
        }
        self.counted_before = self
            .tuple_counts()
            .await?
            .into_iter()
            .map(|(id, _, counts)| (id, counts))
            .collect();
        Ok(())
    }

    async fn count_safe_run(&mut self, ran: &[Ran]) -> Result<Counted> {
        if self.server == Server::Cockroach {
            return reach::count(&self.client, ran)
                .await
                .map_err(|error| self.failure(error));
        }
        let mut impacts = Vec::new();
        for (id, table, counts) in self.tuple_counts().await? {
            let before = self.counted_before.get(&id).copied().unwrap_or_default();
            let effects = [RowEffect::Inserted, RowEffect::Updated, RowEffect::Deleted];
            for ((effect, now), before) in effects.into_iter().zip(counts).zip(before) {
                let rows = u64::try_from(now - before).unwrap_or_default();
                if rows > 0 {
                    impacts.push(Impact {
                        table: table.clone(),
                        effect,
                        rows,
                    });
                }
            }
        }
        let tracking = self
            .client
            .query_one("SELECT current_setting('track_counts') = 'on'", &[])
            .await
            .map_err(|error| self.failure(error))?;
        let uncounted = if tracking.get(0) {
            Vec::new()
        } else {
            vec![Uncounted::StatisticsOff]
        };
        Ok(Counted { impacts, uncounted })
    }

    async fn undo_table(
        &mut self,
        target: &WriteTarget,
        _reversed: Reversed,
    ) -> Result<std::result::Result<UndoTable, NoUndo>> {
        undo::table(&self.client, target)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn exact_rows(&mut self, sql: &str, columns: &[UndoColumn]) -> Result<Vec<Vec<String>>> {
        let rows = undo::texts(&self.client, sql)
            .await
            .map_err(|error| self.failure(error))?;
        Ok(rows
            .into_iter()
            .map(|row| undo::literals(row, columns))
            .collect())
    }

    async fn matching_rows(
        &mut self,
        table: &UndoTable,
        reversed: Reversed,
        condition: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Vec<String>>> {
        let target = qualified_name(Dialect::Postgres, &table.table);
        let filter = condition
            .map(|condition| format!(" WHERE ({condition}\n)"))
            .unwrap_or_default();
        let lock = match reversed {
            Reversed::Update => "FOR NO KEY UPDATE",
            Reversed::Delete => "FOR UPDATE",
        };
        let places = format!("SELECT ctid FROM {target}{filter} LIMIT {limit} {lock}");
        let places = undo::texts(&self.client, &places)
            .await
            .map_err(|error| self.failure(error))?;
        if places.is_empty() {
            return Ok(Vec::new());
        }
        let places: Vec<String> = places
            .into_iter()
            .filter_map(|row| row.into_iter().next().flatten())
            .collect();
        let selection = selection(Dialect::Postgres, table);
        let sql = format!("{selection} {}", undo::among(&places));
        self.enter_exact().await?;
        let rows = self.exact_rows(&sql, &table.columns).await;
        let left = self.leave_exact().await;
        let rows = rows?;
        left?;
        Ok(rows)
    }

    async fn rows_for(
        &mut self,
        table: &UndoTable,
        reversed: Reversed,
        conditions: &[String],
    ) -> Result<Vec<Option<Vec<String>>>> {
        let target = qualified_name(Dialect::Postgres, &table.table);
        let lock = match reversed {
            Reversed::Update => "FOR NO KEY UPDATE",
            Reversed::Delete => "FOR UPDATE",
        };
        let mut places = Vec::with_capacity(conditions.len());
        for condition in conditions {
            let sql = format!("SELECT ctid FROM {target} WHERE ({condition}\n) LIMIT 2 {lock}");
            let mut found = undo::texts(&self.client, &sql)
                .await
                .map_err(|error| self.failure(error))?;
            let place = found.pop().filter(|_| found.is_empty());
            places.push(place.and_then(|row| row.into_iter().next().flatten()));
        }
        let listed: Vec<String> = places.iter().flatten().cloned().collect();
        if listed.is_empty() {
            return Ok(vec![None; conditions.len()]);
        }
        let columns = selection(Dialect::Postgres, table);
        let columns = columns.strip_prefix("SELECT ").unwrap_or(&columns);
        let sql = format!("SELECT ctid, {columns} {}", undo::among(&listed));
        self.enter_exact().await?;
        let rows = undo::texts(&self.client, &sql)
            .await
            .map_err(|error| self.failure(error));
        let left = self.leave_exact().await;
        let rows = rows?;
        left?;
        let mut read: HashMap<String, Vec<String>> = rows
            .into_iter()
            .filter_map(|mut row| {
                let place = row.remove(0)?;
                Some((place, undo::literals(row, &table.columns)))
            })
            .collect();
        Ok(places
            .into_iter()
            .map(|place| read.remove(&place?))
            .collect())
    }

    async fn insert_row(
        &mut self,
        statement: &str,
        table: &UndoTable,
        _values: &ColumnValues,
    ) -> Result<(u64, Option<Vec<String>>)> {
        let sql = format!("{statement} RETURNING ctid");
        let places: Vec<String> = undo::texts(&self.client, &sql)
            .await
            .map_err(|error| self.failure(error))?
            .into_iter()
            .filter_map(|row| row.into_iter().next().flatten())
            .collect();
        let added = places.len() as u64;
        if added != 1 {
            return Ok((added, None));
        }
        let keys = keys_of(table);
        let selection = selection(Dialect::Postgres, &keys);
        let sql = format!("{selection} {}", undo::among(&places));
        self.enter_exact().await?;
        let rows = self.exact_rows(&sql, &keys.columns).await;
        let left = self.leave_exact().await;
        let mut rows = rows?;
        left?;
        Ok((added, rows.pop()))
    }

    async fn enter_exact(&mut self) -> Result<()> {
        self.client
            .batch_execute(undo::EXACT)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn leave_exact(&mut self) -> Result<()> {
        self.client
            .batch_execute(undo::INEXACT)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn backend(&mut self) -> Result<Option<u64>> {
        let row = self
            .client
            .query_one("SELECT pg_backend_pid()::int8", &[])
            .await
            .map_err(|error| self.failure(error))?;
        Ok(u64::try_from(row.get::<_, i64>(0)).ok())
    }

    async fn blocked_by(&mut self, backend: u64) -> Result<Vec<String>> {
        let backend = i32::try_from(backend).unwrap_or_default();
        let rows = self
            .client
            .query(BLOCKED, &[&backend])
            .await
            .map_err(|error| self.failure(error))?;
        Ok(rows
            .iter()
            .map(|row| row.get::<_, Option<String>>(0).unwrap_or_default())
            .collect())
    }

    async fn transaction_status(
        &mut self,
        expected: LinkTransaction,
        failed: bool,
    ) -> Result<LinkTransaction> {
        let trusted = expected == LinkTransaction::Idle
            || (self.server == Server::Postgres && expected == LinkTransaction::Active);
        if !failed && trusted {
            return Ok(expected);
        }
        let asked = if failed || self.server == Server::Cockroach {
            self.probe().await
        } else {
            self.client
                .batch_execute(CHECK_TRANSACTION)
                .await
                .map(|()| LinkTransaction::Active)
        };
        match asked {
            Err(error) if error.code() == Some(&SqlState::IN_FAILED_SQL_TRANSACTION) => {
                Ok(LinkTransaction::Aborted)
            }
            Err(error) if error.code() == Some(&SqlState::NO_ACTIVE_SQL_TRANSACTION) => {
                Ok(LinkTransaction::Idle)
            }
            asked => asked.map_err(|error| self.failure(error)),
        }
    }

    async fn set_read_only(&mut self, read_only: bool) -> Result<()> {
        let statement = if read_only {
            READ_ONLY_DEFAULT
        } else {
            "RESET default_transaction_read_only"
        };
        self.client
            .batch_execute(statement)
            .await
            .map_err(|error| self.failure(error))?;
        self.read_only = read_only;
        Ok(())
    }

    async fn use_schema(&mut self, schema: &str) -> Result<()> {
        let schema = quote_identifier(Dialect::Postgres, schema);
        self.run(&format!("SET search_path TO {schema}, public"))
            .await
            .map(drop)
    }

    async fn current_schema(&mut self) -> Result<Option<String>> {
        self.client
            .query_one("SELECT current_schema()::text", &[])
            .await
            .and_then(|row| row.try_get::<_, Option<String>>(0))
            .map_err(|error| self.failure(error))
    }

    async fn server_sessions(&mut self) -> Result<ServerSessions> {
        activity::list(&self.client)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn end_session(&mut self, seen: &ServerSession, action: SessionAction) -> Result<()> {
        match activity::end(&self.client, seen, action).await {
            Ok(ended) => ended,
            Err(error) => Err(self.failure(error)),
        }
    }

    async fn shield(&mut self) -> Result<()> {
        self.run("SAVEPOINT raica_read").await.map(drop)
    }

    async fn unshield(&mut self) -> Result<()> {
        self.run("ROLLBACK TO SAVEPOINT raica_read; RELEASE SAVEPOINT raica_read")
            .await?;
        if std::mem::take(&mut self.restore_writable) {
            self.run(WRITABLE_AGAIN).await?;
        }
        Ok(())
    }

    async fn mark_transaction(&mut self) -> Result<()> {
        Ok(())
    }

    async fn unwritable_columns(&mut self, _table: &TableRef) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    async fn non_transactional(&mut self, _tables: &[TableRef]) -> Result<Option<String>> {
        Ok(None)
    }

    async fn refuse_inexact_keys(
        &mut self,
        _table: &TableRef,
        _keys: &[ColumnValues],
        _loaded_here: bool,
    ) -> Result<()> {
        Ok(())
    }

    async fn begin_import(&mut self) -> Result<()> {
        Ok(())
    }

    async fn end_import(&mut self) -> Result<()> {
        Ok(())
    }

    async fn roll_back_safe_run(&mut self) -> Result<bool> {
        self.run("ROLLBACK").await?;
        Ok(false)
    }

    async fn end_safe_run(&mut self) -> Result<()> {
        Ok(())
    }

    async fn unfaithful_column(
        &mut self,
        _table: &UndoTable,
        _condition: &str,
    ) -> Result<Option<String>> {
        Ok(None)
    }
}
