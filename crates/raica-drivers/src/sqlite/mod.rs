mod catalog;
mod tally;
mod undo;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use raica_domain::{
    Cell, Column, ColumnKind, ColumnValues, ConnectionProfile, Dialect, Driver, Engine, Error,
    ErrorAt, Feature, NoUndo, Outcome, ReadLimits, Refusal, Result, ResultSet, Reversed, RowSink,
    SchemaObject, ServerMessages, ServerSession, ServerSessions, Session, SessionAction, TableRef,
    TableStructure, TableSummary, UndoColumn, UndoTable,
    sql::{WriteTarget, qualified_name, quote_identifier, statements, text_literal},
};
use rusqlite::{
    Connection, ErrorCode, InterruptHandle, OpenFlags, Row, Statement,
    hooks::{AuthAction, AuthContext, Authorization},
    limits::Limit,
    types::ValueRef,
};
use tokio::task::block_in_place;

use crate::{
    lease::declared,
    link::{Connector, Counted, Interrupter, Link, LinkTransaction, Opened, Ran, one_row_each},
    paths::expand_home,
    read_only::{self, Answer},
    session::ManagedSession,
    undo::{keys_of, selection},
};

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const PROGRESS_STEPS: i32 = 100;
const LONGEST_VALUE: i32 = 16 * 1024 * 1024;
const LONGEST_PATTERN: i32 = 1000;
const MOST_HEAP: &str = "PRAGMA hard_heap_limit = 268435456";
const TEMPORARIES_IN_MEMORY: &str = "PRAGMA temp_store = MEMORY";

pub(crate) struct SqliteDriver;

#[async_trait]
impl Driver for SqliteDriver {
    fn engine(&self) -> Engine {
        Engine::Sqlite
    }

    async fn connect(
        &self,
        profile: &ConnectionProfile,
        _password: Option<&str>,
    ) -> Result<Arc<dyn Session>> {
        let connector = connector(profile, OpenFlags::SQLITE_OPEN_READ_WRITE);
        ManagedSession::connect(connector, None, profile).await
    }

    async fn connect_to_look(
        &self,
        profile: &ConnectionProfile,
        _password: Option<&str>,
    ) -> Result<Arc<dyn Session>> {
        let connector = connector(profile, OpenFlags::SQLITE_OPEN_READ_ONLY);
        ManagedSession::connect(connector, None, profile).await
    }

    async fn read_only_query(
        &self,
        profile: &ConnectionProfile,
        _password: Option<&str>,
        statement: &str,
        limits: ReadLimits,
    ) -> Result<ResultSet> {
        declared(
            self.engine(),
            self.engine().capabilities(),
            Feature::AiTools,
        )?;
        let connector = connector(profile, OpenFlags::SQLITE_OPEN_READ_ONLY);
        read_only::query(connector, None, statement, limits).await
    }
}

pub(crate) fn connector(profile: &ConnectionProfile, access: OpenFlags) -> SqliteConnector {
    SqliteConnector {
        path: expand_home(profile.database.trim()),
        access,
    }
}

pub(crate) struct SqliteConnector {
    path: String,
    access: OpenFlags,
}

impl SqliteConnector {
    fn open_file(&self) -> rusqlite::Result<Connection> {
        let connection = Connection::open_with_flags(&self.path, self.access)?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        connection.query_row("PRAGMA schema_version", [], |_| Ok(()))?;
        Ok(connection)
    }
}

#[async_trait]
impl Connector for SqliteConnector {
    fn engine(&self) -> Engine {
        Engine::Sqlite
    }

    async fn open(&self, _forwarded: Option<u16>) -> Result<Opened> {
        if self.path.is_empty() {
            return Err(Error::Refused(Refusal::MissingSqliteFile));
        }
        let connection = block_in_place(|| self.open_file())
            .map_err(|error| Error::Connection(format!("{}: {}", self.path, message(error))))?;
        let interrupter = Arc::new(SqliteInterrupter(connection.get_interrupt_handle()));
        let link = Box::new(SqliteLink {
            connection,
            read_only: false,
        });
        Ok(Opened {
            server: Engine::Sqlite,
            link,
            interrupter,
            transport: None,
        })
    }
}

struct SqliteInterrupter(InterruptHandle);

#[async_trait]
impl Interrupter for SqliteInterrupter {
    async fn interrupt(&self) {
        self.0.interrupt();
    }
}

fn message(error: rusqlite::Error) -> String {
    match error {
        rusqlite::Error::SqliteFailure(_, Some(message)) => message,
        rusqlite::Error::SqlInputError { msg, .. } => msg,
        other => other.to_string(),
    }
}

struct SqliteLink {
    connection: Connection,
    read_only: bool,
}

impl SqliteLink {
    fn blocking<T>(&mut self, work: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T> {
        let read_only = self.read_only;
        block_in_place(|| work(&self.connection)).map_err(|error| {
            if read_only && error.sqlite_error_code() == Some(ErrorCode::ReadOnly) {
                Error::ReadOnly
            } else {
                Error::Query(message(error))
            }
        })
    }
}

#[async_trait]
impl Link for SqliteLink {
    async fn is_alive(&mut self) -> bool {
        true
    }

    async fn schemas(&mut self) -> Result<Vec<String>> {
        self.blocking(catalog::schemas)
    }

    async fn tables(&mut self, schema: &str) -> Result<Vec<TableSummary>> {
        self.blocking(|connection| catalog::tables(connection, schema))
    }

    async fn structure(&mut self, table: &TableRef) -> Result<TableStructure> {
        let structure = self.blocking(|connection| catalog::structure(connection, table))?;
        if structure.columns.is_empty() {
            return Err(Error::Query(format!("no such table: {}", table.name)));
        }
        Ok(structure)
    }

    async fn objects(&mut self, schema: &str) -> Result<Vec<SchemaObject>> {
        self.blocking(|connection| catalog::objects(connection, schema))
    }

    async fn definition(&mut self, object: &SchemaObject) -> Result<Option<String>> {
        self.blocking(|connection| catalog::definition(connection, object))
    }

    async fn refuse_inexact_keys(
        &mut self,
        table: &TableRef,
        keys: &[ColumnValues],
        _loaded_here: bool,
    ) -> Result<()> {
        for key in keys {
            let Some((column, _)) = key
                .iter()
                .find(|(_, cell)| cell.as_text().is_some_and(shows_a_number))
            else {
                continue;
            };
            let sql = shown_alike(table, key);
            let alike = self.blocking(|connection| {
                connection.query_row(&sql, [], |row| row.get::<_, i64>(0))
            })?;
            if alike > 1 {
                return Err(Error::Refused(Refusal::InexactKey(column.clone())));
            }
        }
        Ok(())
    }

    async fn query(&mut self, statement: &str, max_rows: usize) -> Result<Outcome> {
        let ranges = statements(statement, Dialect::Sqlite);
        let mut at = None;
        let outcome = self.blocking(|connection| {
            let mut outcome = Outcome::Affected(0);
            for range in ranges {
                let start = range.start;
                outcome =
                    run_one(connection, &statement[range], max_rows).inspect_err(|error| {
                        if let rusqlite::Error::SqlInputError { offset, .. } = error {
                            at = usize::try_from(*offset).ok().map(|offset| start + offset);
                        }
                    })?;
            }
            Ok(outcome)
        });
        outcome.map_err(|failure| match (failure, at) {
            (Error::Query(message), Some(offset)) => Error::QueryAt {
                message,
                at: ErrorAt::Offset(offset),
            },
            (failure, _) => failure,
        })
    }

    async fn run(&mut self, statement: &str) -> Result<u64> {
        self.blocking(|connection| {
            connection
                .prepare(statement)?
                .raw_execute()
                .map(|affected| affected as u64)
        })
    }

    async fn stream(
        &mut self,
        statement: &str,
        _own_transaction: bool,
        sink: &mut dyn RowSink,
    ) -> Result<()> {
        let Some(range) = statements(statement, Dialect::Sqlite).into_iter().next() else {
            return Err(Error::Refused(Refusal::NotExportable));
        };
        self.blocking(|connection| pour(connection, &statement[range], sink))?
    }

    async fn read_only_query(&mut self, statement: &str, answer: &mut Answer) -> Result<()> {
        let deadline = Instant::now() + answer.limits.time;
        block_in_place(|| {
            let connection = &mut self.connection;
            connection
                .progress_handler(PROGRESS_STEPS, Some(move || Instant::now() >= deadline))?;
            connection.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)?;
            connection.set_limit(Limit::SQLITE_LIMIT_LENGTH, LONGEST_VALUE)?;
            connection.set_limit(Limit::SQLITE_LIMIT_LIKE_PATTERN_LENGTH, LONGEST_PATTERN)?;
            connection.query_row(MOST_HEAP, [], |_| Ok(()))?;
            connection.execute_batch(TEMPORARIES_IN_MEMORY)?;
            connection.execute_batch("BEGIN")?;
            connect_virtual_tables(connection)?;
            connection.authorizer(Some(allow_reading))?;
            let answered = answer_from(connection, statement, answer);
            connection.authorizer(None::<fn(AuthContext<'_>) -> Authorization>)?;
            connection.execute_batch("ROLLBACK")?;
            answered
        })
        .map_err(|error| match error {
            rusqlite::Error::InvalidQuery => Error::ReadOnly,
            error => Error::Query(message(error)),
        })
    }

    async fn transaction_status(
        &mut self,
        _expected: LinkTransaction,
        _failed: bool,
    ) -> Result<LinkTransaction> {
        Ok(if self.connection.is_autocommit() {
            LinkTransaction::Idle
        } else {
            LinkTransaction::Active
        })
    }

    async fn begin_safe_run(&mut self) -> Result<()> {
        self.blocking(|connection| {
            connection.execute_batch("BEGIN IMMEDIATE")?;
            tally::start(connection)
        })
    }

    async fn count_safe_run(&mut self, _ran: &[Ran]) -> Result<Counted> {
        let impacts = self.blocking(tally::finish)?;
        Ok(Counted {
            impacts,
            uncounted: Vec::new(),
        })
    }

    async fn roll_back_safe_run(&mut self) -> Result<bool> {
        if !self.connection.is_autocommit() {
            self.run("ROLLBACK").await?;
        }
        Ok(false)
    }

    async fn undo_table(
        &mut self,
        target: &WriteTarget,
        reversed: Reversed,
    ) -> Result<std::result::Result<UndoTable, NoUndo>> {
        self.blocking(|connection| undo::table(connection, target, reversed))
    }

    async fn exact_rows(&mut self, sql: &str, columns: &[UndoColumn]) -> Result<Vec<Vec<String>>> {
        self.blocking(|connection| undo::literals(connection, sql, columns))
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
            "{}{filter} LIMIT {limit}",
            selection(Dialect::Sqlite, table)
        );
        self.exact_rows(&sql, &table.columns).await
    }

    async fn insert_row(
        &mut self,
        statement: &str,
        table: &UndoTable,
        _values: &ColumnValues,
    ) -> Result<(u64, Option<Vec<String>>)> {
        let keys = keys_of(table);
        let named = keys
            .columns
            .iter()
            .map(|column| quote_identifier(Dialect::Sqlite, &column.name))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!("{statement} RETURNING {named}");
        let mut rows = self.exact_rows(&sql, &keys.columns).await?;
        let added = rows.len() as u64;
        Ok((added, rows.pop().filter(|_| rows.is_empty())))
    }

    async fn set_read_only(&mut self, read_only: bool) -> Result<()> {
        let value = if read_only { "ON" } else { "OFF" };
        self.blocking(|connection| {
            connection.execute_batch(&format!("PRAGMA query_only = {value}"))
        })?;
        self.read_only = read_only;
        Ok(())
    }

    async fn databases(&mut self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    fn take_messages(&mut self) -> ServerMessages {
        ServerMessages::default()
    }

    async fn mark_transaction(&mut self) -> Result<()> {
        Ok(())
    }

    async fn check_transaction(&mut self) -> Result<()> {
        Ok(())
    }

    async fn use_schema(&mut self, _schema: &str) -> Result<()> {
        Ok(())
    }

    async fn current_schema(&mut self) -> Result<Option<String>> {
        Ok(None)
    }

    async fn shield(&mut self) -> Result<()> {
        Ok(())
    }

    async fn unshield(&mut self) -> Result<()> {
        Ok(())
    }

    async fn unwritable_columns(&mut self, _table: &TableRef) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    async fn non_transactional(&mut self, _tables: &[TableRef]) -> Result<Option<String>> {
        Ok(None)
    }

    async fn refuse_other_charset(&mut self) -> Result<()> {
        Ok(())
    }

    async fn key_settings(&mut self) -> Result<String> {
        Ok(String::new())
    }

    async fn read_page(&mut self, statement: &str, max_rows: usize) -> Result<Outcome> {
        self.query(statement, max_rows).await
    }

    async fn begin_import(&mut self) -> Result<()> {
        Ok(())
    }

    async fn end_import(&mut self) -> Result<()> {
        Ok(())
    }

    async fn end_safe_run(&mut self) -> Result<()> {
        Ok(())
    }

    async fn rows_for(
        &mut self,
        table: &UndoTable,
        reversed: Reversed,
        conditions: &[String],
    ) -> Result<Vec<Option<Vec<String>>>> {
        one_row_each(self, table, reversed, conditions).await
    }

    async fn unfaithful_column(
        &mut self,
        _table: &UndoTable,
        _condition: &str,
    ) -> Result<Option<String>> {
        Ok(None)
    }

    async fn enter_exact(&mut self) -> Result<()> {
        Ok(())
    }

    async fn leave_exact(&mut self) -> Result<()> {
        Ok(())
    }

    async fn backend(&mut self) -> Result<Option<u64>> {
        Ok(None)
    }

    async fn blocked_by(&mut self, _backend: u64) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    async fn server_sessions(&mut self) -> Result<ServerSessions> {
        Err(Error::Refused(Refusal::Unsupported(
            Engine::Sqlite,
            Feature::Sessions,
        )))
    }

    async fn end_session(&mut self, _seen: &ServerSession, _action: SessionAction) -> Result<()> {
        Err(Error::Refused(Refusal::Unsupported(
            Engine::Sqlite,
            Feature::Sessions,
        )))
    }
}

fn allow_reading(context: AuthContext<'_>) -> Authorization {
    match context.action {
        AuthAction::Select
        | AuthAction::Read { .. }
        | AuthAction::Function { .. }
        | AuthAction::Recursive
        | AuthAction::Pragma {
            pragma_name: "data_version",
            pragma_value: None,
        } => Authorization::Allow,
        _ => Authorization::Deny,
    }
}

fn connect_virtual_tables(connection: &Connection) -> rusqlite::Result<()> {
    let names: Vec<String> = connection
        .prepare(
            "select name from sqlite_schema \
             where type = 'table' and sql like 'create virtual table%'",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for name in names {
        let name = quote_identifier(Dialect::Sqlite, &name);
        let _ = connection.prepare(&format!("select * from {name} limit 0"));
    }
    Ok(())
}

fn answer_from(connection: &Connection, sql: &str, answer: &mut Answer) -> rusqlite::Result<()> {
    let mut statement = connection.prepare(sql)?;
    if !statement.readonly() || statement.column_count() == 0 {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let mut columns = described(&statement);
    let mut rows = statement.raw_query();
    while let Some(row) = rows.next()? {
        let cells = read_row(row, &mut columns, |cell| answer.shortened(cell))?;
        if !answer.take(cells) {
            break;
        }
    }
    answer.describe(columns);
    Ok(())
}

fn run_one(connection: &Connection, sql: &str, max_rows: usize) -> rusqlite::Result<Outcome> {
    let before = connection.total_changes();
    let mut statement = connection.prepare(sql)?;
    let width = statement.column_count();
    if width == 0 {
        statement.raw_execute()?;
        let changed = connection.total_changes() != before;
        return Ok(Outcome::Affected(if changed {
            connection.changes()
        } else {
            0
        }));
    }
    let mut columns = described(&statement);
    let mut result = ResultSet::default();
    let mut rows = statement.raw_query();
    while let Some(row) = rows.next()? {
        if result.rows.len() == max_rows {
            result.truncated = true;
            break;
        }
        result.rows.push(read_row(row, &mut columns, |cell| cell)?);
    }
    result.columns = columns;
    Ok(Outcome::Rows(result))
}

fn pour(
    connection: &Connection,
    sql: &str,
    sink: &mut dyn RowSink,
) -> rusqlite::Result<Result<()>> {
    let mut statement = connection.prepare(sql)?;
    if !statement.readonly() || statement.column_count() == 0 {
        return Ok(Err(Error::Refused(Refusal::NotExportable)));
    }
    let mut columns = described(&statement);
    let mut rows = statement.raw_query();
    while let Some(row) = rows.next()? {
        let cells = read_row(row, &mut columns, |cell| cell)?;
        if let Err(error) = sink.row(&columns, cells) {
            return Ok(Err(error));
        }
    }
    Ok(sink.finish(&columns))
}

fn described(statement: &Statement<'_>) -> Vec<Column> {
    statement
        .columns()
        .map(|column| {
            let declared = column.decl_type().unwrap_or_default().to_string();
            Column {
                name: column.name().to_string(),
                kind: declared_kind(&declared),
                type_name: declared,
            }
        })
        .collect()
}

fn read_row(
    row: &Row<'_>,
    columns: &mut [Column],
    mut kept: impl FnMut(Cell) -> Cell,
) -> rusqlite::Result<Vec<Cell>> {
    let mut cells = Vec::with_capacity(columns.len());
    for (index, column) in columns.iter_mut().enumerate() {
        let value = row.get_ref(index)?;
        if column.type_name.is_empty() && column.kind == ColumnKind::Other {
            column.kind = stored_kind(value);
        }
        cells.push(kept(cell(value)));
    }
    Ok(cells)
}

fn declared_kind(declared: &str) -> ColumnKind {
    let declared = declared.to_ascii_uppercase();
    let mentions = |words: &[&str]| words.iter().any(|word| declared.contains(word));
    if declared.is_empty() {
        ColumnKind::Other
    } else if mentions(&["BOOL"]) {
        ColumnKind::Bool
    } else if mentions(&["JSON"]) {
        ColumnKind::Json
    } else if mentions(&["DATE", "TIME"]) {
        ColumnKind::Temporal
    } else if mentions(&["INT", "REAL", "FLOA", "DOUB", "NUMERIC", "DECIMAL"]) {
        ColumnKind::Number
    } else if mentions(&["CHAR", "CLOB", "TEXT"]) {
        ColumnKind::Text
    } else if mentions(&["BLOB"]) {
        ColumnKind::Binary
    } else {
        ColumnKind::Other
    }
}

fn stored_kind(value: ValueRef<'_>) -> ColumnKind {
    match value {
        ValueRef::Null => ColumnKind::Other,
        ValueRef::Integer(_) | ValueRef::Real(_) => ColumnKind::Number,
        ValueRef::Text(_) => ColumnKind::Text,
        ValueRef::Blob(_) => ColumnKind::Binary,
    }
}

fn shows_a_number(shown: &str) -> bool {
    matches!(shown, "9e999" | "-9e999")
        || shown
            .parse::<i64>()
            .is_ok_and(|number| number.to_string() == shown)
        || shown
            .parse::<f64>()
            .is_ok_and(|number| number.is_finite() && real_text(number) == shown)
}

fn shown_alike(table: &TableRef, key: &ColumnValues) -> String {
    let matches: Vec<String> = key
        .iter()
        .map(|(column, cell)| {
            let column = quote_identifier(Dialect::Sqlite, column);
            match cell.as_text() {
                None => format!("{column} IS NULL"),
                Some(shown) => {
                    let text = text_literal(Dialect::Sqlite, shown);
                    if shows_a_number(shown) {
                        format!(
                            "({column} = {text} OR (typeof({column}) <> 'text' AND {column} = {shown}))"
                        )
                    } else {
                        format!("{column} = {text}")
                    }
                }
            }
        })
        .collect();
    format!(
        "SELECT COUNT(*) FROM {} WHERE {}",
        qualified_name(Dialect::Sqlite, table),
        matches.join(" AND ")
    )
}

fn real_text(number: f64) -> String {
    if number == f64::INFINITY {
        "9e999".into()
    } else if number == f64::NEG_INFINITY {
        "-9e999".into()
    } else {
        format!("{number:?}")
    }
}

fn cell(value: ValueRef<'_>) -> Cell {
    match value {
        ValueRef::Null => Cell::Null,
        ValueRef::Integer(number) => Cell::text(number.to_string()),
        ValueRef::Real(number) => Cell::text(real_text(number)),
        ValueRef::Text(text) => Cell::text(String::from_utf8_lossy(text).into_owned()),
        ValueRef::Blob(bytes) => Cell::Binary(bytes.len()),
    }
}
