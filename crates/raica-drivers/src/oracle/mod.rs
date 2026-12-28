mod catalog;
mod error;
mod rows;

use std::{path::PathBuf, sync::Arc};

use async_trait::async_trait;
use raica_domain::{
    Address, ColumnValues, ConnectionProfile, Dialect, Driver, Engine, Error, Feature, NoUndo,
    Outcome, ReadLimits, Refusal, Result, Reversed, RowSink, SchemaObject, ServerMessages,
    ServerSession, ServerSessions, Session, SessionAction, SslMode, TableRef, TableStructure,
    TableSummary, Transport, UndoColumn, UndoTable,
    sql::{WriteTarget, first_word, statements},
};
use tokio::task::{block_in_place, spawn_blocking};

use crate::{
    lease::declared,
    link::{Connector, Interrupter, Link, LinkTransaction, Opened},
    read_only::{self, Answer},
    session::ManagedSession,
    tunnel::{self, Forward},
};

pub(crate) struct OracleDriver {
    pub(crate) ssh: PathBuf,
}

#[async_trait]
impl Driver for OracleDriver {
    fn engine(&self) -> Engine {
        Engine::Oracle
    }

    async fn connect(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<Arc<dyn Session>> {
        let connector = connector(profile, password)?;
        let forward = Forward::of(&self.ssh, profile)?;
        ManagedSession::connect(connector, forward, profile).await
    }

    async fn read_only_query(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
        statement: &str,
        limits: ReadLimits,
    ) -> Result<raica_domain::ResultSet> {
        declared(
            self.engine(),
            self.engine().capabilities(),
            Feature::AiTools,
        )?;
        let connector = connector(profile, password)?;
        let forward = Forward::of(&self.ssh, profile)?;
        read_only::query(connector, forward, statement, limits).await
    }

    async fn test_tunnel(&self, profile: &ConnectionProfile) -> Result<()> {
        tunnel::probe(&self.ssh, profile).await
    }
}

fn standard_address() -> (u16, &'static str) {
    match Engine::Oracle.capabilities().address {
        Address::Server { port, user } => (port, user),
        Address::File => (1521, "system"),
    }
}

fn display_host(host: &str) -> String {
    let bare = host.trim().trim_start_matches('[').trim_end_matches(']');
    let bare = if bare.is_empty() { "localhost" } else { bare };
    if bare.contains(':') {
        format!("[{bare}]")
    } else {
        bare.to_string()
    }
}

fn connect_string(host: &str, port: u16, service: &str) -> String {
    format!("//{}:{}/{}", display_host(host), port, service.trim())
}

fn connector(profile: &ConnectionProfile, password: Option<&str>) -> Result<OracleConnector> {
    let (default_port, default_user) = standard_address();
    if !matches!(profile.ssl, SslMode::Disable | SslMode::Prefer) {
        return Err(Error::Refused(Refusal::Driver(format!(
            "Oracle TLS with sslmode={} is not supported yet; use sslmode=disable or prefer",
            profile.ssl.label()
        ))));
    }
    let host = profile.host.trim();
    if host.starts_with('/') {
        return Err(Error::Refused(Refusal::Driver(
            "Oracle does not support Unix socket paths; use a host name".to_string(),
        )));
    }
    if host
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '/' | '@' | '?' | '#'))
    {
        return Err(Error::Refused(Refusal::Driver(
            "Oracle host name contains characters that are not allowed".to_string(),
        )));
    }
    let service = profile.database.trim().to_string();
    if service.is_empty() {
        return Err(Error::Refused(Refusal::Driver(
            "Oracle needs a service name in the database field".to_string(),
        )));
    }
    if service
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '/' | ':' | '@' | '?' | '#' | '\\'))
    {
        return Err(Error::Refused(Refusal::Driver(format!(
            "Oracle service name \"{service}\" contains characters that are not allowed"
        ))));
    }
    let user = match profile.user.trim() {
        "" => default_user.to_string(),
        user => user.to_string(),
    };
    Ok(OracleConnector {
        user,
        password: password.unwrap_or("").to_string(),
        host: display_host(host),
        port: profile.port.unwrap_or(default_port),
        service,
    })
}

struct OracleConnector {
    user: String,
    password: String,
    host: String,
    port: u16,
    service: String,
}

#[async_trait]
impl Connector for OracleConnector {
    fn engine(&self) -> Engine {
        Engine::Oracle
    }

    async fn open(&self, forwarded: Option<u16>) -> Result<Opened> {
        let host = match forwarded {
            Some(_) => "127.0.0.1",
            None => &self.host,
        };
        let port = forwarded.unwrap_or(self.port);
        let connect = connect_string(host, port, &self.service);
        let user = self.user.clone();
        let password = self.password.clone();
        let connection =
            spawn_blocking(move || oracle::Connection::connect(user, password, connect))
                .await
                .map_err(|stopped| {
                    Error::Connection(format!("Oracle connector stopped: {stopped}"))
                })?
                .map_err(error::connection)?;
        let connection = Arc::new(connection);
        let interrupter = Arc::new(OracleInterrupter {
            connection: connection.clone(),
        });
        let link = Box::new(OracleLink {
            connection,
            read_only: false,
        });
        Ok(Opened {
            server: Engine::Oracle,
            link,
            interrupter,
            transport: Some(Transport::Plain),
        })
    }
}

struct OracleInterrupter {
    connection: Arc<oracle::Connection>,
}

#[async_trait]
impl Interrupter for OracleInterrupter {
    async fn interrupt(&self) {
        let connection = self.connection.clone();
        let _ = spawn_blocking(move || connection.break_execution()).await;
    }
}

struct OracleLink {
    connection: Arc<oracle::Connection>,
    read_only: bool,
}

impl OracleLink {
    async fn blocking<T, F>(&self, work: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&oracle::Connection) -> oracle::Result<T> + Send + 'static,
    {
        let connection = self.connection.clone();
        let outcome = spawn_blocking(move || work(&connection)).await;
        match outcome {
            Ok(result) => result.map_err(|error| error::query(error, self.read_only)),
            Err(stopped) => Err(Error::Query(format!("Oracle worker stopped: {stopped}"))),
        }
    }
}

fn read_sql(statement: &str) -> Result<String> {
    if !Engine::Oracle.capabilities().passes_text_check(statement) {
        return Err(Error::ReadOnly);
    }
    let ranges = statements(statement, Dialect::Oracle);
    let [range] = ranges.as_slice() else {
        return Err(Error::ReadOnly);
    };
    let sql = statement[range.clone()]
        .trim()
        .trim_end_matches(';')
        .trim_end();
    if sql.is_empty() {
        return Err(Error::ReadOnly);
    }
    Ok(sql.to_string())
}

fn unsupported(feature: Feature) -> Error {
    Error::Refused(Refusal::Unsupported(Engine::Oracle, feature))
}

#[async_trait]
impl Link for OracleLink {
    async fn is_alive(&mut self) -> bool {
        let connection = self.connection.clone();
        spawn_blocking(move || connection.ping().is_ok())
            .await
            .unwrap_or(false)
    }

    async fn databases(&mut self) -> Result<Vec<String>> {
        self.schemas().await
    }

    async fn schemas(&mut self) -> Result<Vec<String>> {
        self.blocking(catalog::schemas).await
    }

    async fn tables(&mut self, schema: &str) -> Result<Vec<TableSummary>> {
        let schema = schema.to_string();
        self.blocking(move |connection| catalog::tables(connection, &schema))
            .await
    }

    async fn structure(&mut self, table: &TableRef) -> Result<TableStructure> {
        let target = table.clone();
        let structure = self
            .blocking(move |connection| catalog::structure(connection, &target))
            .await?;
        structure.ok_or_else(|| {
            Error::Query(format!(
                "relation \"{}.{}\" does not exist",
                table.schema, table.name
            ))
        })
    }

    async fn objects(&mut self, schema: &str) -> Result<Vec<SchemaObject>> {
        let schema = schema.to_string();
        self.blocking(move |connection| catalog::objects(connection, &schema))
            .await
    }

    async fn definition(&mut self, object: &SchemaObject) -> Result<Option<String>> {
        let object = object.clone();
        self.blocking(move |connection| catalog::definition(connection, &object))
            .await
    }

    async fn query(&mut self, statement: &str, max_rows: usize) -> Result<Outcome> {
        let sql = read_sql(statement)?;
        self.blocking(move |connection| rows::read(connection, &sql, max_rows))
            .await
    }

    fn take_messages(&mut self) -> ServerMessages {
        ServerMessages::default()
    }

    async fn run(&mut self, statement: &str) -> Result<u64> {
        let word = first_word(statement, Dialect::Oracle)
            .unwrap_or_default()
            .to_ascii_uppercase();
        match word.as_str() {
            "BEGIN" => Ok(0),
            "COMMIT" => self
                .blocking(|connection| connection.commit())
                .await
                .map(|()| 0),
            "ROLLBACK" => self
                .blocking(|connection| connection.rollback())
                .await
                .map(|()| 0),
            _ => Err(unsupported(Feature::Writes)),
        }
    }

    async fn mark_transaction(&mut self) -> Result<()> {
        Ok(())
    }

    async fn check_transaction(&mut self) -> Result<()> {
        Ok(())
    }

    async fn stream(
        &mut self,
        statement: &str,
        _own_transaction: bool,
        sink: &mut dyn RowSink,
    ) -> Result<()> {
        let sql = read_sql(statement)?;
        let read_only = self.read_only;
        let connection = self.connection.clone();
        let outcome = block_in_place(move || rows::pour(&connection, &sql, sink));
        outcome.map_err(|error| error::query(error, read_only))?
    }

    async fn read_only_query(&mut self, statement: &str, answer: &mut Answer) -> Result<()> {
        let sql = read_sql(statement)?;
        let max_rows = answer.limits.rows.saturating_add(1);
        let outcome = self
            .blocking(move |connection| rows::read(connection, &sql, max_rows))
            .await?;
        let Outcome::Rows(result) = outcome else {
            return Err(Error::Refused(Refusal::NotExportable));
        };
        answer.describe(result.columns);
        for row in result.rows {
            if !answer.take(row) {
                break;
            }
        }
        Ok(())
    }

    async fn transaction_status(
        &mut self,
        _expected: LinkTransaction,
        _failed: bool,
    ) -> Result<LinkTransaction> {
        Ok(LinkTransaction::Idle)
    }

    async fn set_read_only(&mut self, read_only: bool) -> Result<()> {
        if read_only {
            self.read_only = true;
            Ok(())
        } else {
            Err(Error::ReadOnly)
        }
    }

    async fn use_schema(&mut self, schema: &str) -> Result<()> {
        let schema = schema.to_string();
        self.blocking(move |connection| connection.set_current_schema(&schema))
            .await
    }

    async fn current_schema(&mut self) -> Result<Option<String>> {
        let schema = self
            .blocking(|connection| connection.current_schema())
            .await?;
        Ok((!schema.is_empty()).then_some(schema))
    }

    async fn shield(&mut self) -> Result<()> {
        Ok(())
    }

    async fn unshield(&mut self) -> Result<()> {
        Ok(())
    }

    async fn unwritable_columns(&mut self, _table: &TableRef) -> Result<Vec<String>> {
        Err(unsupported(Feature::Writes))
    }

    async fn non_transactional(&mut self, _tables: &[TableRef]) -> Result<Option<String>> {
        Err(unsupported(Feature::Writes))
    }

    async fn refuse_other_charset(&mut self) -> Result<()> {
        Err(unsupported(Feature::Writes))
    }

    async fn key_settings(&mut self) -> Result<String> {
        Ok(String::new())
    }

    async fn refuse_inexact_keys(
        &mut self,
        _table: &TableRef,
        _keys: &[ColumnValues],
        _loaded_here: bool,
    ) -> Result<()> {
        Err(unsupported(Feature::Editing))
    }

    async fn read_page(&mut self, statement: &str, max_rows: usize) -> Result<Outcome> {
        let sql = read_sql(statement)?;
        self.blocking(move |connection| rows::read(connection, &sql, max_rows))
            .await
    }

    async fn begin_import(&mut self) -> Result<()> {
        Err(unsupported(Feature::Import))
    }

    async fn end_import(&mut self) -> Result<()> {
        Err(unsupported(Feature::Import))
    }

    async fn begin_safe_run(&mut self) -> Result<()> {
        Err(unsupported(Feature::Writes))
    }

    async fn count_safe_run(&mut self, _ran: &[crate::link::Ran]) -> Result<crate::link::Counted> {
        Err(unsupported(Feature::Writes))
    }

    async fn roll_back_safe_run(&mut self) -> Result<bool> {
        Err(unsupported(Feature::Writes))
    }

    async fn end_safe_run(&mut self) -> Result<()> {
        Err(unsupported(Feature::Writes))
    }

    async fn undo_table(
        &mut self,
        _target: &WriteTarget,
        _reversed: Reversed,
    ) -> Result<std::result::Result<UndoTable, NoUndo>> {
        Err(unsupported(Feature::Undo))
    }

    async fn exact_rows(
        &mut self,
        _sql: &str,
        _columns: &[UndoColumn],
    ) -> Result<Vec<Vec<String>>> {
        Err(unsupported(Feature::Undo))
    }

    async fn matching_rows(
        &mut self,
        _table: &UndoTable,
        _reversed: Reversed,
        _condition: Option<&str>,
        _limit: usize,
    ) -> Result<Vec<Vec<String>>> {
        Err(unsupported(Feature::Undo))
    }

    async fn rows_for(
        &mut self,
        _table: &UndoTable,
        _reversed: Reversed,
        _conditions: &[String],
    ) -> Result<Vec<Option<Vec<String>>>> {
        Err(unsupported(Feature::Undo))
    }

    async fn insert_row(
        &mut self,
        _statement: &str,
        _table: &UndoTable,
        _values: &ColumnValues,
    ) -> Result<(u64, Option<Vec<String>>)> {
        Err(unsupported(Feature::Editing))
    }

    async fn unfaithful_column(
        &mut self,
        _table: &UndoTable,
        _condition: &str,
    ) -> Result<Option<String>> {
        Err(unsupported(Feature::Undo))
    }

    async fn enter_exact(&mut self) -> Result<()> {
        Err(unsupported(Feature::Undo))
    }

    async fn leave_exact(&mut self) -> Result<()> {
        Err(unsupported(Feature::Undo))
    }

    async fn backend(&mut self) -> Result<Option<u64>> {
        Err(unsupported(Feature::Writes))
    }

    async fn blocked_by(&mut self, _backend: u64) -> Result<Vec<String>> {
        Err(unsupported(Feature::Writes))
    }

    async fn server_sessions(&mut self) -> Result<ServerSessions> {
        Err(unsupported(Feature::Sessions))
    }

    async fn end_session(&mut self, _seen: &ServerSession, _action: SessionAction) -> Result<()> {
        Err(unsupported(Feature::Sessions))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(ssl: SslMode, host: &str, database: &str) -> ConnectionProfile {
        ConnectionProfile {
            engine: Engine::Oracle,
            host: host.to_string(),
            database: database.to_string(),
            ssl,
            ..ConnectionProfile::default()
        }
    }

    #[test]
    fn builds_easy_connect_strings() {
        assert_eq!(
            connect_string("db.example.com", 1521, "FREEPDB1"),
            "//db.example.com:1521/FREEPDB1"
        );
        assert_eq!(connect_string("", 1522, "X"), "//localhost:1522/X");
        assert_eq!(connect_string("::1", 1521, "X"), "//[::1]:1521/X");
        assert_eq!(connect_string("[::1]", 1521, "X"), "//[::1]:1521/X");
    }

    #[test]
    fn refuses_tls_modes_that_were_not_checked() {
        for ssl in [SslMode::Require, SslMode::VerifyCa, SslMode::VerifyFull] {
            let error = connector(&profile(ssl, "db", "FREEPDB1"), None)
                .err()
                .unwrap();
            assert!(matches!(error, Error::Refused(Refusal::Driver(_))));
        }
    }

    #[test]
    fn accepts_plain_modes_and_default_user() {
        for ssl in [SslMode::Disable, SslMode::Prefer] {
            let built = connector(&profile(ssl, "db", "FREEPDB1"), Some("pw"))
                .ok()
                .unwrap();
            assert_eq!(built.host, "db");
            assert_eq!(built.port, 1521);
            assert_eq!(built.user, "system");
            assert_eq!(built.password, "pw");
            assert_eq!(built.service, "FREEPDB1");
        }
    }

    #[test]
    fn refuses_bad_service_and_socket_hosts() {
        for service in ["", "a/b", "a b", "a:b"] {
            let error = connector(&profile(SslMode::Disable, "db", service), None)
                .err()
                .unwrap();
            assert!(matches!(error, Error::Refused(Refusal::Driver(_))));
        }
        let error = connector(&profile(SslMode::Disable, "/tmp/oracle.sock", "X"), None)
            .err()
            .unwrap();
        assert!(matches!(error, Error::Refused(Refusal::Driver(_))));
    }

    #[test]
    fn only_accepts_single_read_statements() {
        assert_eq!(
            read_sql("SELECT 1 FROM DUAL;").unwrap(),
            "SELECT 1 FROM DUAL"
        );
        assert_eq!(
            read_sql("with x as (select 1 from dual) select * from x").unwrap(),
            "with x as (select 1 from dual) select * from x"
        );
        for statement in [
            "INSERT INTO t VALUES (1)",
            "UPDATE t SET x = 1",
            "DELETE FROM t",
            "DROP TABLE t",
            "SELECT 1 FROM DUAL; SELECT 2 FROM DUAL",
            "MERGE INTO t USING dual ON (1 = 1) WHEN MATCHED THEN UPDATE SET x = 1",
        ] {
            assert_eq!(read_sql(statement), Err(Error::ReadOnly), "{statement}");
        }
    }
}
