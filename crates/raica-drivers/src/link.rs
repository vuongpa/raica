use std::sync::Arc;

use async_trait::async_trait;
use raica_domain::{
    ColumnValues, Engine, Error, Impact, NoUndo, Outcome, Refusal, Result, Reversed, RowSink,
    SchemaObject, ServerMessages, ServerSession, ServerSessions, SessionAction, TableRef,
    TableStructure, TableSummary, Transport, Uncounted, UndoColumn, UndoTable, sql::WriteTarget,
};

use crate::read_only::Answer;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LinkTransaction {
    Idle,
    Active,
    Aborted,
}

pub(crate) struct Ran {
    pub statement: String,
    pub affected: u64,
}

#[derive(Default)]
pub(crate) struct Counted {
    pub impacts: Vec<Impact>,
    pub uncounted: Vec<Uncounted>,
}

#[async_trait]
pub(crate) trait Interrupter: Send + Sync {
    async fn interrupt(&self);
}

#[async_trait]
pub(crate) trait Link: Send {
    async fn is_alive(&mut self) -> bool;
    async fn databases(&mut self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn schemas(&mut self) -> Result<Vec<String>>;
    async fn tables(&mut self, schema: &str) -> Result<Vec<TableSummary>>;
    async fn structure(&mut self, table: &TableRef) -> Result<TableStructure>;
    async fn objects(&mut self, schema: &str) -> Result<Vec<SchemaObject>>;
    async fn definition(&mut self, object: &SchemaObject) -> Result<Option<String>>;
    async fn query(&mut self, statement: &str, max_rows: usize) -> Result<Outcome>;
    fn take_messages(&mut self) -> ServerMessages {
        ServerMessages::default()
    }
    async fn run(&mut self, statement: &str) -> Result<u64>;
    async fn mark_transaction(&mut self) -> Result<()> {
        Ok(())
    }
    async fn check_transaction(&mut self) -> Result<()> {
        Ok(())
    }
    async fn stream(
        &mut self,
        statement: &str,
        own_transaction: bool,
        sink: &mut dyn RowSink,
    ) -> Result<()>;
    async fn read_only_query(&mut self, statement: &str, answer: &mut Answer) -> Result<()>;
    async fn transaction_status(
        &mut self,
        expected: LinkTransaction,
        failed: bool,
    ) -> Result<LinkTransaction>;
    async fn set_read_only(&mut self, read_only: bool) -> Result<()>;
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
    async fn refuse_inexact_keys(
        &mut self,
        _table: &TableRef,
        _keys: &[ColumnValues],
        _loaded_here: bool,
    ) -> Result<()> {
        Ok(())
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
    async fn begin_safe_run(&mut self) -> Result<()>;
    async fn count_safe_run(&mut self, ran: &[Ran]) -> Result<Counted>;
    async fn roll_back_safe_run(&mut self) -> Result<bool> {
        self.run("ROLLBACK").await?;
        Ok(false)
    }
    async fn end_safe_run(&mut self) -> Result<()> {
        Ok(())
    }
    async fn undo_table(
        &mut self,
        target: &WriteTarget,
        reversed: Reversed,
    ) -> Result<std::result::Result<UndoTable, NoUndo>>;
    async fn exact_rows(&mut self, sql: &str, columns: &[UndoColumn]) -> Result<Vec<Vec<String>>>;
    async fn matching_rows(
        &mut self,
        table: &UndoTable,
        reversed: Reversed,
        condition: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Vec<String>>>;
    async fn rows_for(
        &mut self,
        table: &UndoTable,
        reversed: Reversed,
        conditions: &[String],
    ) -> Result<Vec<Option<Vec<String>>>> {
        let mut found = Vec::with_capacity(conditions.len());
        for condition in conditions {
            let mut rows = self
                .matching_rows(table, reversed, Some(condition), 2)
                .await?;
            found.push(rows.pop().filter(|_| rows.is_empty()));
        }
        Ok(found)
    }
    async fn insert_row(
        &mut self,
        statement: &str,
        table: &UndoTable,
        values: &ColumnValues,
    ) -> Result<(u64, Option<Vec<String>>)>;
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
        Err(Error::Refused(Refusal::UnsupportedEngine(Engine::Sqlite)))
    }
    async fn end_session(&mut self, _seen: &ServerSession, _action: SessionAction) -> Result<()> {
        Err(Error::Refused(Refusal::UnsupportedEngine(Engine::Sqlite)))
    }
}

pub(crate) struct Opened {
    pub link: Box<dyn Link>,
    pub interrupter: Arc<dyn Interrupter>,
    pub transport: Option<Transport>,
}

#[async_trait]
pub(crate) trait Connector: Send + Sync {
    fn engine(&self) -> Engine;
    async fn open(&self, forwarded: Option<u16>) -> Result<Opened>;
}
