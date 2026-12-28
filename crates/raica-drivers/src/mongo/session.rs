use std::{
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use async_trait::async_trait;
use futures_util::TryStreamExt;
use mongodb::{
    Client, Collection, Cursor,
    bson::{Bson, Document, doc},
    options::{AggregateOptions, FindOptions},
    results::CollectionType,
};
use raica_domain::{
    Catalog, CommitMode, CsvImport, Engine, Error, Execution, Failure, Feature, IndexInfo, Outcome,
    PageRequest, Refusal, Result, ResultSet, RowChange, RowSink, SafeRun, SchemaObject,
    ServerMessages, ServerSession, ServerSessions, Session, SessionAction, SessionState, TableKind,
    TableRef, TableStructure, TableSummary, TransactionControl, Transport, Work,
};

use super::{
    checked_database, map_query_error,
    query::{AggregateQuery, FindQuery, Query, page_filter, parse_query, sort_document},
    values::{columns_detail, columns_from_docs, document_row},
};
use crate::tunnel::Forward;

const PAGE_LIMIT_MAX: usize = 10_000;
const SAMPLE_LIMIT: i64 = 20;
const STREAM_ROWS: usize = 100_000;

pub(super) struct MongoSession {
    client: Client,
    forward: Option<Forward>,
    current: Mutex<String>,
    cancelled: AtomicBool,
}

impl Drop for MongoSession {
    fn drop(&mut self) {
        if let Some(forward) = &self.forward {
            forward.close();
        }
    }
}

fn refused(feature: Feature) -> Error {
    Error::Refused(Refusal::Unsupported(Engine::Mongo, feature))
}

fn default_index_name(keys: &Document) -> String {
    keys.iter()
        .map(|(key, value)| match value {
            Bson::Int32(number) => format!("{key}_{number}"),
            Bson::Int64(number) => format!("{key}_{number}"),
            Bson::Double(number) => format!("{key}_{number}"),
            _ => key.clone(),
        })
        .collect::<Vec<_>>()
        .join("_")
}

fn result_from_documents(mut docs: Vec<Document>, wanted: usize) -> ResultSet {
    let truncated = docs.len() > wanted;
    if truncated {
        docs.truncate(wanted);
    }
    let columns = columns_from_docs(&docs);
    let rows = docs.iter().map(|doc| document_row(doc, &columns)).collect();
    ResultSet {
        columns,
        rows,
        truncated,
    }
}

impl MongoSession {
    pub(super) fn new(client: Client, forward: Option<Forward>, database: String) -> Self {
        Self {
            client,
            forward,
            current: Mutex::new(database),
            cancelled: AtomicBool::new(false),
        }
    }

    fn reset_cancel(&self) {
        self.cancelled.store(false, Ordering::SeqCst);
    }

    fn check_cancel(&self) -> Result<()> {
        if self.cancelled.load(Ordering::SeqCst) {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }

    fn current(&self) -> String {
        self.current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn resolve_database(&self, database: Option<&str>) -> Result<String> {
        match database.map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) => checked_database(name),
            None => Ok(self.current()),
        }
    }

    fn schema_database(&self, schema: &str) -> Result<String> {
        let schema = schema.trim();
        if schema.is_empty() {
            Ok(self.current())
        } else {
            checked_database(schema)
        }
    }

    fn collection(&self, database: &str, name: &str) -> Collection<Document> {
        self.client.database(database).collection(name)
    }

    async fn collect(&self, mut cursor: Cursor<Document>, limit: usize) -> Result<Vec<Document>> {
        let mut docs = Vec::new();
        while docs.len() < limit {
            self.check_cancel()?;
            match cursor.try_next().await.map_err(map_query_error)? {
                Some(doc) => docs.push(doc),
                None => break,
            }
        }
        Ok(docs)
    }

    async fn run_query(
        &self,
        database: Option<&str>,
        statement: &str,
        max_rows: usize,
    ) -> Result<ResultSet> {
        self.reset_cancel();
        if !raica_domain::sql::mongo_reads(statement) {
            return Err(Error::Refused(Refusal::UnsafeFilter));
        }
        let query = parse_query(statement)?;
        let database = self.resolve_database(database)?;
        self.check_cancel()?;
        match query {
            Query::Find(query) => self.run_find(&database, *query, max_rows).await,
            Query::Aggregate(query) => self.run_aggregate(&database, query, max_rows).await,
        }
    }

    async fn run_find(
        &self,
        database: &str,
        query: FindQuery,
        max_rows: usize,
    ) -> Result<ResultSet> {
        let (wanted, probe) = match query.limit.filter(|limit| *limit > 0) {
            None => (max_rows, max_rows.saturating_add(1)),
            Some(limit) => {
                let limit = limit as usize;
                if limit > max_rows {
                    (max_rows, max_rows.saturating_add(1))
                } else {
                    (limit, limit)
                }
            }
        };
        let mut options = FindOptions::default();
        options.limit = Some(i64::try_from(probe).unwrap_or(i64::MAX));
        if query.skip.is_some_and(|skip| skip > 0) {
            options.skip = query.skip.map(u64::from);
        }
        options.projection = query.projection;
        options.sort = query.sort;
        options.max_time = query.max_time.map(|ms| Duration::from_millis(ms as u64));
        self.check_cancel()?;
        let cursor = self
            .collection(database, &query.collection)
            .find(query.filter)
            .with_options(options)
            .await
            .map_err(map_query_error)?;
        let docs = self.collect(cursor, probe).await?;
        Ok(result_from_documents(docs, wanted))
    }

    async fn run_aggregate(
        &self,
        database: &str,
        query: AggregateQuery,
        max_rows: usize,
    ) -> Result<ResultSet> {
        let mut options = AggregateOptions::default();
        options.max_time = query.max_time.map(|ms| Duration::from_millis(ms as u64));
        self.check_cancel()?;
        let cursor = self
            .collection(database, &query.collection)
            .aggregate(query.pipeline)
            .with_options(options)
            .await
            .map_err(map_query_error)?;
        let docs = self.collect(cursor, max_rows.saturating_add(1)).await?;
        Ok(result_from_documents(docs, max_rows))
    }
}

#[async_trait]
impl Catalog for MongoSession {
    async fn databases(&self) -> Result<Vec<String>> {
        self.client
            .list_database_names()
            .await
            .map_err(map_query_error)
    }

    async fn schemas(&self) -> Result<Vec<String>> {
        self.databases().await
    }

    async fn tables(&self, schema: &str) -> Result<Vec<TableSummary>> {
        let database = self.schema_database(schema)?;
        let mut cursor = self
            .client
            .database(&database)
            .list_collections()
            .await
            .map_err(map_query_error)?;
        let mut tables = Vec::new();
        while let Some(specification) = cursor.try_next().await.map_err(map_query_error)? {
            if specification.name.starts_with("system.") {
                continue;
            }
            let kind = match specification.collection_type {
                CollectionType::View => TableKind::View,
                _ => TableKind::Table,
            };
            tables.push(TableSummary {
                table: TableRef {
                    schema: database.clone(),
                    name: specification.name,
                },
                kind,
                estimated_rows: None,
            });
        }
        Ok(tables)
    }

    async fn structure(&self, table: &TableRef) -> Result<TableStructure> {
        self.reset_cancel();
        let database = self.schema_database(&table.schema)?;
        let collection = self.collection(&database, &table.name);
        let mut options = FindOptions::default();
        options.limit = Some(SAMPLE_LIMIT);
        self.check_cancel()?;
        let cursor = collection
            .find(doc! {})
            .with_options(options)
            .await
            .map_err(map_query_error)?;
        let docs = self.collect(cursor, SAMPLE_LIMIT as usize).await?;
        let columns = columns_detail(&docs);
        let mut indexes = Vec::new();
        let mut index_cursor = collection.list_indexes().await.map_err(map_query_error)?;
        while let Some(index) = index_cursor.try_next().await.map_err(map_query_error)? {
            let name = match &index.options {
                Some(options) => options.name.clone(),
                None => None,
            }
            .unwrap_or_else(|| default_index_name(&index.keys));
            let index_columns = index.keys.keys().cloned().collect();
            let unique = index
                .options
                .as_ref()
                .and_then(|options| options.unique)
                .unwrap_or(false);
            indexes.push(IndexInfo {
                primary: name == "_id_",
                name,
                columns: index_columns,
                unique,
            });
        }
        Ok(TableStructure {
            columns,
            constraints: Vec::new(),
            indexes,
            foreign_keys: Vec::new(),
            references: Vec::new(),
            ddl: None,
        })
    }

    async fn objects(&self, _schema: &str) -> Result<Vec<SchemaObject>> {
        Ok(Vec::new())
    }

    async fn definition(&self, _object: &SchemaObject) -> Result<Option<String>> {
        Ok(None)
    }
}

#[async_trait]
impl TransactionControl for MongoSession {
    fn state(&self) -> SessionState {
        SessionState {
            read_only: true,
            ..Default::default()
        }
    }

    async fn set_commit_mode(&self, _commit_mode: CommitMode) -> Result<()> {
        Ok(())
    }

    async fn set_read_only(&self, read_only: bool) -> Result<()> {
        if read_only {
            Ok(())
        } else {
            Err(refused(Feature::Writes))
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
impl Session for MongoSession {
    fn engine(&self) -> Engine {
        Engine::Mongo
    }

    fn server(&self) -> Engine {
        Engine::Mongo
    }

    fn transport(&self) -> Option<Transport> {
        Some(Transport::Plain)
    }

    fn close_tunnel(&self) {
        if let Some(forward) = &self.forward {
            forward.close();
        }
    }

    fn current_schema(&self) -> Option<String> {
        Some(self.current())
    }

    async fn use_schema(&self, schema: &str) -> Result<()> {
        let name = checked_database(schema)?;
        *self.current.lock().unwrap_or_else(PoisonError::into_inner) = name;
        Ok(())
    }

    async fn execute_reporting(
        &self,
        database: Option<&str>,
        statement: &str,
        max_rows: usize,
        _confirmed: bool,
    ) -> std::result::Result<Execution, Failure> {
        let started = Instant::now();
        match self.run_query(database, statement, max_rows).await {
            Ok(result) => Ok(Execution {
                outcome: Outcome::Rows(result),
                elapsed: started.elapsed(),
                switched: None,
                messages: ServerMessages::default(),
            }),
            Err(error) => Err(Failure::from(error)),
        }
    }

    async fn safe_run_reporting(
        &self,
        _database: Option<&str>,
        _work: Work,
        _max_rows: usize,
        _hold: Duration,
    ) -> std::result::Result<std::sync::Arc<dyn SafeRun>, Failure> {
        Err(Failure::from(refused(Feature::Writes)))
    }

    async fn stream(
        &self,
        database: Option<&str>,
        statement: &str,
        mut sink: Box<dyn RowSink>,
    ) -> Result<()> {
        let result = self.run_query(database, statement, STREAM_ROWS).await?;
        for row in result.rows {
            sink.row(&result.columns, row)?;
        }
        sink.finish(&result.columns)
    }

    async fn fetch_page(&self, request: &PageRequest) -> Result<ResultSet> {
        self.reset_cancel();
        let database = self.schema_database(&request.table.schema)?;
        let filter = page_filter(request.filter.as_deref())?;
        let sort = sort_document(&request.sort);
        let wanted = usize::try_from(request.limit)
            .unwrap_or(usize::MAX)
            .min(PAGE_LIMIT_MAX);
        let probe = wanted.saturating_add(1);
        let mut options = FindOptions::default();
        options.limit = Some(i64::try_from(probe).unwrap_or(i64::MAX));
        if request.offset > 0 {
            options.skip = Some(request.offset);
        }
        if !sort.is_empty() {
            options.sort = Some(sort);
        }
        self.check_cancel()?;
        let cursor = self
            .collection(&database, &request.table.name)
            .find(filter)
            .with_options(options)
            .await
            .map_err(map_query_error)?;
        let docs = self.collect(cursor, probe).await?;
        Ok(result_from_documents(docs, wanted))
    }

    async fn count_rows(&self, request: &PageRequest) -> Result<u64> {
        self.reset_cancel();
        let database = self.schema_database(&request.table.schema)?;
        let filter = page_filter(request.filter.as_deref())?;
        self.check_cancel()?;
        let collection = self.collection(&database, &request.table.name);
        if filter.is_empty() {
            collection
                .estimated_document_count()
                .await
                .map_err(map_query_error)
        } else {
            collection
                .count_documents(filter)
                .await
                .map_err(map_query_error)
        }
    }

    async fn apply_reporting(
        &self,
        _table: &TableRef,
        _changes: &[RowChange],
        _confirmed: bool,
    ) -> std::result::Result<(u64, ServerMessages), Failure> {
        Err(Failure::from(refused(Feature::Editing)))
    }

    async fn import(&self, _import: &CsvImport) -> Result<u64> {
        Err(refused(Feature::Import))
    }

    async fn cancel(&self) -> Result<()> {
        self.cancelled.store(true, Ordering::SeqCst);
        Ok(())
    }

    async fn server_sessions(&self) -> Result<ServerSessions> {
        Err(refused(Feature::Sessions))
    }

    async fn end_session(&self, _seen: &ServerSession, _action: SessionAction) -> Result<()> {
        Err(refused(Feature::Sessions))
    }
}
