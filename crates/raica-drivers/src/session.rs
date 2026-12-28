use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use raica_domain::{
    Capabilities, Catalog, CommitMode, ConnectionProfile, CsvImport, Dialect, Engine, Error,
    Execution, Failure, Feature, Outcome, PageRequest, Refusal, Result, ResultSet, RowChange,
    RowSink, SafeRun, SchemaObject, ServerMessages, ServerSession, ServerSessions, Session,
    SessionAction, SessionState, TableRef, TableStructure, TableSummary, TransactionControl,
    TransactionState, Transport, Work,
    sql::{
        Effect, Risk, Safety, can_rerun, count_query, first_word, page_query, risk_of, safety_of,
        statements, write_targets,
    },
};

use crate::{
    changes::{Batch, Job},
    import,
    lease::{Core, Lease, Part, parts},
    ledger::Ledger,
    link::Connector,
    runtime::on_runtime,
    safe_run::{self, Plan, Request},
    tunnel::Forward,
};

pub(crate) struct ManagedSession {
    core: Arc<Core>,
    database: Option<String>,
}

impl ManagedSession {
    pub async fn connect(
        connector: impl Connector + 'static,
        forward: Option<Forward>,
        profile: &ConnectionProfile,
    ) -> Result<Arc<dyn Session>> {
        let capabilities = connector.engine().capabilities();
        Self::connect_declaring(connector, forward, profile, capabilities).await
    }

    async fn connect_declaring(
        connector: impl Connector + 'static,
        forward: Option<Forward>,
        profile: &ConnectionProfile,
        capabilities: &'static Capabilities,
    ) -> Result<Arc<dyn Session>> {
        let commit_mode = profile.environment.policy().commit_mode;
        let read_only = profile.read_only || capabilities.writes.is_none();
        let ledger = Ledger::new(commit_mode, read_only);
        let core = Arc::new(Core::new(
            Box::new(connector),
            forward,
            ledger,
            capabilities,
        ));
        let opening = core.clone();
        on_runtime(async move { opening.lease(0).await.map(drop) }).await?;
        let database = Some(profile.database.trim().to_string()).filter(|name| !name.is_empty());
        Ok(Arc::new(Self { core, database }))
    }

    fn begin(&self) -> (Arc<Core>, u64) {
        (self.core.clone(), self.core.cancellation.ticket())
    }

    fn database_for(&self, asked: Option<&str>) -> Option<String> {
        asked
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .or_else(|| self.core.schema())
            .or_else(|| self.database.clone())
    }

    async fn run_statement(
        &self,
        database: Option<&str>,
        statement: &str,
        max_rows: usize,
        confirmed: bool,
    ) -> std::result::Result<Execution, Failure> {
        let (core, ticket) = self.begin();
        let statement = statement.to_string();
        let database = self.database_for(database);
        let (done, messages) = on_runtime(async move {
            let parts = parts(&statement, core.dialect);
            let reads = risk_of(&statement, core.dialect) == Risk::Read;
            if !reads {
                core.require(Feature::Writes)?;
            }
            let commits = parts.iter().any(|part| {
                matches!(
                    part.effect,
                    Effect::Commit | Effect::Chain | Effect::ImplicitCommit
                )
            });
            if commits {
                core.ledger.may_commit()?;
            }
            let mut lease = core.lease(ticket).await?;
            let rolls_back = matches!(parts.as_slice(), [only] if only.effect == Effect::Rollback);
            if let Some(refusal) = core.ledger.refusal()
                && !rolls_back
            {
                return Err(refusal);
            }
            let state = core.ledger.state();
            if state.read_only && !(reads && core.capabilities.passes_text_check(&statement)) {
                return Err(Error::ReadOnly);
            }
            lease.enter(database.as_deref(), parts.iter()).await?;
            if state.commit_mode == CommitMode::Safe {
                guard(&mut lease, &parts, &statement, confirmed).await?;
            }
            let before = core.current();
            let tracked = state.commit_mode == CommitMode::Manual
                || state.transaction != TransactionState::Idle
                || parts.iter().any(|part| part.effect == Effect::Begin);
            let started = Instant::now();
            let mut heard = ServerMessages::default();
            let result = if tracked {
                lease.query_each(&parts, max_rows, &mut heard).await
            } else {
                let writes = parts
                    .iter()
                    .filter(|part| part.effect == Effect::Write)
                    .count();
                let writes = u32::try_from(writes).unwrap_or(u32::MAX);
                lease
                    .query_script(&statement, writes, max_rows, &mut heard)
                    .await
            };
            let elapsed = started.elapsed();
            let mut switched = None;
            if may_move(core.dialect, &statement) {
                lease.observe_schema().await;
                if core.capabilities.database_is_schema() {
                    switched = core.current().filter(|now| before.as_ref() != Some(now));
                }
            }
            let cancellable = reads && parts.iter().all(|part| part.effect == Effect::Read);
            let outcome = if cancellable {
                lease.settle_read(result)
            } else {
                lease.settle(result)
            };
            Ok((outcome.map(|outcome| (outcome, elapsed, switched)), heard))
        })
        .await?;
        match done {
            Ok((outcome, elapsed, switched)) => Ok(Execution {
                outcome,
                elapsed,
                switched,
                messages,
            }),
            Err(error) => Err(Failure { error, messages }),
        }
    }

    async fn pour(
        &self,
        database: Option<&str>,
        statement: &str,
        mut sink: Box<dyn RowSink>,
    ) -> Result<()> {
        if !can_rerun(self.core.dialect, statement)
            || !self.core.capabilities.passes_text_check(statement)
        {
            return Err(Error::Refused(Refusal::NotExportable));
        }
        let (core, ticket) = self.begin();
        let statement = statement.to_string();
        let database = self.database_for(database);
        on_runtime(async move {
            let mut lease = core.lease(ticket).await?;
            if let Some(refusal) = core.ledger.refusal() {
                return Err(refusal);
            }
            if matches!(core.ledger.transaction(), TransactionState::Failed { .. }) {
                return Err(Error::Refused(Refusal::FailedTransaction));
            }
            let parts = parts(&statement, core.dialect);
            lease.enter(database.as_deref(), parts.iter()).await?;
            let own_transaction = !core.ledger.is_open();
            let shielded = lease.shield().await?;
            let result = lease
                .link()?
                .stream(&statement, own_transaction, sink.as_mut())
                .await;
            let concluded = lease.conclude(shielded, result).await;
            core.ledger.touch();
            concluded
        })
        .await
    }

    async fn load(&self, import: &CsvImport) -> Result<u64> {
        self.core.require(Feature::Import)?;
        let (core, ticket) = self.begin();
        let import = import.clone();
        let importing = Importing::start(core.clone());
        on_runtime(async move {
            let _importing = importing;
            let mut lease = core.lease(ticket).await?;
            let state = writable(&core)?;
            if state.commit_mode == CommitMode::Safe {
                return Err(Error::Refused(Refusal::NeedsSafeRun));
            }
            let shielded = lease.shield().await?;
            let lasting = lease
                .link()?
                .non_transactional(std::slice::from_ref(&import.table))
                .await;
            if let Some(table) = lease.conclude(shielded, lasting).await? {
                return Err(Error::Refused(Refusal::NotTransactional(table)));
            }
            write(&core, &mut lease, state.commit_mode, Job::Import(&import)).await
        })
        .await
    }

    async fn save(
        &self,
        table: &TableRef,
        changes: &[RowChange],
        confirmed: bool,
    ) -> std::result::Result<(u64, ServerMessages), Failure> {
        self.core.require(Feature::Editing)?;
        let (core, ticket) = self.begin();
        let batch = Batch::plan(core.dialect, table, changes)?;
        let table = table.clone();
        let (written, messages) = on_runtime(async move {
            let mut lease = core.lease(ticket).await?;
            let state = writable(&core)?;
            if batch.len() == 0 {
                return Ok((Ok(0), ServerMessages::default()));
            }
            if state.commit_mode == CommitMode::Safe {
                let lasting = confirmed
                    && lease
                        .link()?
                        .non_transactional(std::slice::from_ref(&table))
                        .await?
                        .is_some();
                if !lasting {
                    return Err(Error::Refused(Refusal::NeedsSafeRun));
                }
            }
            let shielded = lease.shield().await?;
            let loaded = core.loaded_under(&table);
            let admitted = batch.admit(lease.link()?.as_mut(), &table, loaded).await;
            lease.conclude(shielded, admitted).await?;
            lease.link()?.take_messages();
            let written = write(&core, &mut lease, state.commit_mode, Job::Changes(&batch)).await;
            let messages = lease
                .link()
                .map(|link| link.take_messages())
                .unwrap_or_default();
            Ok((written, messages))
        })
        .await?;
        match written {
            Ok(rows) => Ok((rows, messages)),
            Err(error) => Err(Failure { error, messages }),
        }
    }
}

fn writable(core: &Core) -> Result<SessionState> {
    if let Some(refusal) = core.ledger.refusal() {
        return Err(refusal);
    }
    let state = core.ledger.state();
    if state.read_only {
        return Err(Error::ReadOnly);
    }
    if matches!(state.transaction, TransactionState::Failed { .. }) {
        return Err(Error::Refused(Refusal::FailedTransaction));
    }
    Ok(state)
}

async fn write(
    core: &Core,
    lease: &mut Lease<'_>,
    commit_mode: CommitMode,
    job: Job<'_>,
) -> Result<u64> {
    if let Job::Import(import) = &job {
        let shielded = lease.shield().await?;
        let admitted = import::admit(lease.link()?.as_mut(), import).await;
        lease.conclude(shielded, admitted).await?;
    }
    if let Some(refusal) = core.ledger.refusal() {
        return Err(refusal);
    }
    let joins = core.ledger.is_open() || commit_mode == CommitMode::Manual;
    let result = if joins {
        lease.write_joined(&job).await
    } else {
        lease.write_alone(&job).await
    };
    core.ledger.touch();
    lease.settle(result)
}

struct Importing(Arc<Core>);

impl Importing {
    fn start(core: Arc<Core>) -> Self {
        core.ledger.import_started();
        Self(core)
    }
}

impl Drop for Importing {
    fn drop(&mut self) {
        self.0.ledger.import_ended();
    }
}

async fn guard(lease: &mut Lease<'_>, parts: &[Part], sent: &str, confirmed: bool) -> Result<()> {
    let dialect = lease.core().dialect;
    let rollback = lease.core().capabilities.rollback();
    for text in parts.iter().map(|part| part.text.as_str()).chain([sent]) {
        let allowed = match safety_of(text, dialect, rollback) {
            Safety::Read => true,
            Safety::Control => return Err(Error::Refused(Refusal::OwnTransaction)),
            Safety::Irreversible => confirmed,
            Safety::Reversible => {
                confirmed
                    && lease
                        .link()?
                        .non_transactional(&write_targets(text, dialect))
                        .await?
                        .is_some()
            }
        };
        if !allowed {
            return Err(Error::Refused(Refusal::NeedsSafeRun));
        }
    }
    Ok(())
}

pub(crate) fn heads(script: &str, dialect: Dialect) -> impl Iterator<Item = String> {
    statements(script, dialect)
        .into_iter()
        .filter_map(move |range| first_word(&script[range], dialect))
}

fn may_move(dialect: Dialect, script: &str) -> bool {
    let movers: &[&str] = match dialect {
        Dialect::Mysql => &["USE", "DROP"],
        Dialect::Postgres => &[
            "SET", "RESET", "DISCARD", "COMMIT", "END", "ROLLBACK", "ABORT",
        ],
        Dialect::Sqlite | Dialect::Oracle | Dialect::Mongo | Dialect::Redis => &[],
    };
    heads(script, dialect).any(|head| movers.contains(&head.as_str()))
}

fn home_of(capabilities: &Capabilities, request: &PageRequest) -> Option<String> {
    (capabilities.database_is_schema() && !request.table.schema.is_empty())
        .then(|| request.table.schema.clone())
}

fn single_read(dialect: Dialect, statement: String) -> Result<String> {
    if statements(&statement, dialect).len() != 1 || risk_of(&statement, dialect) != Risk::Read {
        return Err(Error::Refused(Refusal::UnsafeFilter));
    }
    Ok(statement)
}

fn page_statement(dialect: Dialect, request: &PageRequest) -> Result<String> {
    let request = PageRequest {
        limit: request.limit.saturating_add(1),
        ..request.clone()
    };
    single_read(dialect, page_query(dialect, &request))
}

fn counted(outcome: Outcome) -> Result<u64> {
    let count = match &outcome {
        Outcome::Rows(result) => result
            .rows
            .first()
            .and_then(|row| row.first())
            .and_then(|cell| cell.as_text())
            .and_then(|text| text.parse().ok()),
        Outcome::Affected(_) => None,
    };
    count.ok_or_else(|| Error::Query("The server returned no row count".into()))
}

#[async_trait]
impl Catalog for ManagedSession {
    async fn databases(&self) -> Result<Vec<String>> {
        let (core, ticket) = self.begin();
        on_runtime(async move {
            let mut lease = core.lease(ticket).await?;
            let shielded = lease.shield().await?;
            let result = lease.link()?.databases().await;
            lease.conclude(shielded, result).await
        })
        .await
    }

    async fn schemas(&self) -> Result<Vec<String>> {
        let (core, ticket) = self.begin();
        on_runtime(async move {
            let mut lease = core.lease(ticket).await?;
            let shielded = lease.shield().await?;
            let result = lease.link()?.schemas().await;
            lease.conclude(shielded, result).await
        })
        .await
    }

    async fn tables(&self, schema: &str) -> Result<Vec<TableSummary>> {
        let (core, ticket) = self.begin();
        let schema = schema.to_string();
        on_runtime(async move {
            let mut lease = core.lease(ticket).await?;
            let shielded = lease.shield().await?;
            let result = lease.link()?.tables(&schema).await;
            lease.conclude(shielded, result).await
        })
        .await
    }

    async fn structure(&self, table: &TableRef) -> Result<TableStructure> {
        let (core, ticket) = self.begin();
        let table = table.clone();
        on_runtime(async move {
            let mut lease = core.lease(ticket).await?;
            let shielded = lease.shield().await?;
            let result = lease.link()?.structure(&table).await;
            lease.conclude(shielded, result).await
        })
        .await
    }

    async fn objects(&self, schema: &str) -> Result<Vec<SchemaObject>> {
        let (core, ticket) = self.begin();
        let schema = schema.to_string();
        on_runtime(async move {
            let mut lease = core.lease(ticket).await?;
            let shielded = lease.shield().await?;
            let result = lease.link()?.objects(&schema).await;
            lease.conclude(shielded, result).await
        })
        .await
    }

    async fn definition(&self, object: &SchemaObject) -> Result<Option<String>> {
        let (core, ticket) = self.begin();
        let object = object.clone();
        on_runtime(async move {
            let mut lease = core.lease(ticket).await?;
            let shielded = lease.shield().await?;
            let result = lease.link()?.definition(&object).await;
            lease.conclude(shielded, result).await
        })
        .await
    }
}

#[async_trait]
impl TransactionControl for ManagedSession {
    fn state(&self) -> SessionState {
        self.core.ledger.state()
    }

    async fn set_commit_mode(&self, commit_mode: CommitMode) -> Result<()> {
        if commit_mode == CommitMode::Manual {
            self.core.require(Feature::Writes)?;
        }
        let (core, ticket) = self.begin();
        on_runtime(async move {
            let mut lease = core.lease(ticket).await?;
            if commit_mode != CommitMode::Manual {
                lease.end_without_pending_work().await?;
            }
            core.ledger.set_mode(commit_mode);
            Ok(())
        })
        .await
    }

    async fn set_read_only(&self, read_only: bool) -> Result<()> {
        if !read_only {
            self.core.require(Feature::Writes)?;
        }
        let (core, ticket) = self.begin();
        on_runtime(async move {
            let mut lease = core.lease(ticket).await?;
            if core.ledger.is_open() {
                lease.end_without_pending_work().await?;
            }
            let switched = lease.link()?.set_read_only(read_only).await;
            if switched.is_err() {
                lease.drop_link();
            } else {
                core.ledger.set_read_only(read_only);
            }
            switched
        })
        .await
    }

    async fn commit(&self) -> Result<()> {
        if let Some(refusal) = self.core.ledger.refusal() {
            return Err(refusal);
        }
        self.core.ledger.may_commit()?;
        let (core, ticket) = self.begin();
        on_runtime(async move {
            let mut lease = core.lease(ticket).await?;
            let committed = lease.commit().await;
            lease.observe_schema().await;
            committed
        })
        .await
    }

    async fn rollback(&self) -> Result<()> {
        if self.core.ledger.refusal().is_some() {
            self.core.ledger.set(TransactionState::Idle);
            return Ok(());
        }
        let (core, ticket) = self.begin();
        on_runtime(async move { core.lease(ticket).await?.roll_back_to_idle().await }).await
    }

    async fn expire_idle(&self, limit: Duration) -> Result<Option<u64>> {
        if !self.core.ledger.idle_for(limit) {
            return Ok(None);
        }
        let (core, ticket) = self.begin();
        on_runtime(async move {
            let Some(mut lease) = core.try_lease(ticket) else {
                return Ok(None);
            };
            if !core.ledger.idle_for(limit) {
                return Ok(None);
            }
            let rows = core.ledger.state().rows;
            lease.roll_back_to_idle().await?;
            Ok(Some(rows))
        })
        .await
    }
}

#[async_trait]
impl Session for ManagedSession {
    fn engine(&self) -> Engine {
        self.core.engine
    }

    fn server(&self) -> Engine {
        self.core.server()
    }

    fn transport(&self) -> Option<Transport> {
        self.core.transport()
    }

    fn close_tunnel(&self) {
        self.core.close_tunnel();
    }

    fn current_schema(&self) -> Option<String> {
        self.core.current()
    }

    async fn use_schema(&self, schema: &str) -> Result<()> {
        let (core, ticket) = self.begin();
        let schema = schema.to_string();
        on_runtime(async move {
            let mut lease = core.lease(ticket).await?;
            if matches!(core.ledger.transaction(), TransactionState::Failed { .. }) {
                return Err(Error::Refused(Refusal::FailedTransaction));
            }
            let switched = lease.use_schema(&schema).await;
            if switched.is_ok() {
                core.remember_schema(&schema);
            }
            lease.settle(switched)
        })
        .await
    }

    async fn execute_reporting(
        &self,
        database: Option<&str>,
        statement: &str,
        max_rows: usize,
        confirmed: bool,
    ) -> std::result::Result<Execution, Failure> {
        self.run_statement(database, statement, max_rows, confirmed)
            .await
    }

    async fn safe_run_reporting(
        &self,
        database: Option<&str>,
        work: Work,
        max_rows: usize,
        hold: Duration,
    ) -> std::result::Result<Arc<dyn SafeRun>, Failure> {
        self.core.require(match &work {
            Work::Script(_) => Feature::Writes,
            Work::Changes { .. } => Feature::Editing,
            Work::Undo(_) => Feature::Undo,
            Work::Import(_) => Feature::Import,
        })?;
        let (core, ticket) = self.begin();
        let request = Request {
            plan: Plan::new(core.dialect, core.capabilities.rollback(), work)?,
            database: self.database_for(database),
            max_rows,
            hold,
        };
        let held = safe_run::start(core, ticket, request).await?;
        Ok(Arc::new(held))
    }

    async fn stream(
        &self,
        database: Option<&str>,
        statement: &str,
        sink: Box<dyn RowSink>,
    ) -> Result<()> {
        self.pour(database, statement, sink).await
    }

    async fn fetch_page(&self, request: &PageRequest) -> Result<ResultSet> {
        let (core, ticket) = self.begin();
        let statement = page_statement(core.dialect, request)?;
        if core.ledger.state().read_only && !core.capabilities.passes_text_check(&statement) {
            return Err(Error::ReadOnly);
        }
        let database = home_of(core.capabilities, request);
        let limit = usize::try_from(request.limit).unwrap_or(usize::MAX);
        let table = request.table.clone();
        let from_top = request.offset == 0;
        on_runtime(async move {
            let mut lease = core.lease(ticket).await?;
            if let Some(database) = &database {
                lease.switch_to(database).await?;
            }
            let shielded = lease.shield().await?;
            let link = lease.link()?;
            let result = match link.key_settings().await {
                Ok(settings) => link
                    .read_page(&statement, limit)
                    .await
                    .map(|outcome| (settings, outcome)),
                Err(error) => Err(error),
            };
            let result = lease.conclude(shielded, result).await;
            let (settings, outcome) = lease.settle_read(result)?;
            core.remember_loaded(&table, settings, from_top);
            match outcome {
                Outcome::Rows(rows) => Ok(rows),
                Outcome::Affected(_) => Ok(ResultSet::default()),
            }
        })
        .await
    }

    async fn count_rows(&self, request: &PageRequest) -> Result<u64> {
        let (core, ticket) = self.begin();
        let statement = single_read(core.dialect, count_query(core.dialect, request))?;
        if core.ledger.state().read_only && !core.capabilities.passes_text_check(&statement) {
            return Err(Error::ReadOnly);
        }
        let database = home_of(core.capabilities, request);
        on_runtime(async move {
            let mut lease = core.lease(ticket).await?;
            if let Some(database) = &database {
                lease.switch_to(database).await?;
            }
            let shielded = lease.shield().await?;
            let result = lease.link()?.read_page(&statement, 1).await;
            let result = lease.conclude(shielded, result).await;
            counted(lease.settle_read(result)?)
        })
        .await
    }

    async fn apply_reporting(
        &self,
        table: &TableRef,
        changes: &[RowChange],
        confirmed: bool,
    ) -> std::result::Result<(u64, ServerMessages), Failure> {
        self.save(table, changes, confirmed).await
    }

    async fn import(&self, import: &CsvImport) -> Result<u64> {
        self.load(import).await
    }

    async fn cancel(&self) -> Result<()> {
        let core = self.core.clone();
        on_runtime(async move {
            core.cancellation.cancel().await;
            Ok(())
        })
        .await
    }

    async fn server_sessions(&self) -> Result<ServerSessions> {
        self.core.require(Feature::Sessions)?;
        let (core, ticket) = self.begin();
        on_runtime(async move {
            let mut lease = core.lease(ticket).await?;
            let shielded = lease.shield().await?;
            let result = lease.link()?.server_sessions().await;
            lease.conclude(shielded, result).await
        })
        .await
    }

    async fn end_session(&self, seen: &ServerSession, action: SessionAction) -> Result<()> {
        self.core.require(Feature::Sessions)?;
        let (core, ticket) = self.begin();
        let seen = seen.clone();
        on_runtime(async move {
            let mut lease = core.lease(ticket).await?;
            if core.ledger.state().read_only {
                return Err(Error::ReadOnly);
            }
            let shielded = lease.shield().await?;
            let result = lease.link()?.end_session(&seen, action).await;
            lease.conclude(shielded, result).await
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use futures_executor::block_on;
    use raica_domain::{
        Cell, ConnectionId, CsvFormat, Environment, ImportColumn, Reversibility, RowsDone, Writes,
    };
    use rusqlite::OpenFlags;

    use super::*;
    use crate::sqlite::connector;

    const HOLD: Duration = Duration::from_secs(30);

    const READS_ONLY: &Capabilities = &Capabilities {
        writes: None,
        ..*Engine::Sqlite.capabilities()
    };

    const ROWS_WITHOUT_EXTRAS: &Capabilities = &Capabilities {
        writes: Some(Writes {
            rollback: raica_domain::Rollback::RowWritesOnly,
            editing: false,
            undo: false,
            import: false,
        }),
        ..*Engine::Sqlite.capabilities()
    };

    fn open(profile: &ConnectionProfile, capabilities: &'static Capabilities) -> Arc<dyn Session> {
        let connector = connector(profile, OpenFlags::SQLITE_OPEN_READ_WRITE);
        block_on(ManagedSession::connect_declaring(
            connector,
            None,
            profile,
            capabilities,
        ))
        .unwrap()
    }

    fn unsupported<T>(result: Result<T>, feature: Feature) {
        assert_eq!(
            result.err(),
            Some(Error::Refused(Refusal::Unsupported(
                Engine::Sqlite,
                feature
            ))),
            "{feature:?}"
        );
    }

    fn count(session: &Arc<dyn Session>) -> String {
        let execution = block_on(session.execute(None, "select count(*) from t", 1)).unwrap();
        match execution.outcome {
            Outcome::Rows(rows) => format!("{:?}", rows.rows[0][0]),
            Outcome::Affected(_) => unreachable!(),
        }
    }

    #[test]
    fn an_engine_refuses_what_it_does_not_declare() {
        let folder = std::env::temp_dir().join(format!("raica-{}", ConnectionId::new().0));
        std::fs::create_dir(&folder).unwrap();
        let database = folder.join("shop.db");
        rusqlite::Connection::open(&database)
            .unwrap()
            .execute_batch("create table t (id integer primary key); insert into t values (1)")
            .unwrap();
        let file = folder.join("rows.csv");
        std::fs::write(&file, "id\n2\n").unwrap();
        let profile = ConnectionProfile {
            engine: Engine::Sqlite,
            database: database.display().to_string(),
            environment: Environment::Local,
            ..ConnectionProfile::default()
        };
        let table = TableRef {
            schema: "main".into(),
            name: "t".into(),
        };
        let import = CsvImport {
            path: file,
            format: CsvFormat::default(),
            table: table.clone(),
            columns: vec![ImportColumn {
                source: 0,
                name: "id".into(),
            }],
            first: vec!["id".into()],
            done: RowsDone::default(),
        };
        let added = [RowChange::Insert {
            values: vec![("id".into(), Cell::Text("3".into()))],
        }];
        let script = || Work::Script(vec!["delete from t".into()]);
        let edit = || Work::Changes {
            table: table.clone(),
            changes: added.to_vec(),
        };

        let full = open(&profile, Engine::Sqlite.capabilities());
        unsupported(block_on(full.server_sessions()), Feature::Sessions);
        let run = block_on(full.safe_run(None, script(), 0, HOLD)).unwrap();
        let Reversibility::Ready(capture) = run.report().undo.clone() else {
            panic!("{:?}", run.report().undo);
        };
        run.decide(false);
        block_on(run.verdict()).unwrap();

        let reader = open(&profile, READS_ONLY);
        assert!(reader.state().read_only);
        assert_eq!(count(&reader), count(&full));
        unsupported(
            block_on(reader.execute(None, "delete from t", 1)),
            Feature::Writes,
        );
        unsupported(
            block_on(reader.execute_irreversible(None, "drop table t", 1)),
            Feature::Writes,
        );
        unsupported(
            block_on(reader.safe_run(None, script(), 0, HOLD)).map(drop),
            Feature::Writes,
        );
        unsupported(block_on(reader.set_read_only(false)), Feature::Writes);
        unsupported(
            block_on(reader.set_commit_mode(CommitMode::Manual)),
            Feature::Writes,
        );
        unsupported(block_on(reader.apply(&table, &added)), Feature::Editing);
        unsupported(block_on(reader.import(&import)), Feature::Import);

        let limited = open(&profile, ROWS_WITHOUT_EXTRAS);
        unsupported(block_on(limited.apply(&table, &added)), Feature::Editing);
        unsupported(
            block_on(limited.safe_run(None, edit(), 0, HOLD)).map(drop),
            Feature::Editing,
        );
        unsupported(block_on(limited.import(&import)), Feature::Import);
        unsupported(
            block_on(limited.safe_run(None, Work::Import(import.clone()), 0, HOLD)).map(drop),
            Feature::Import,
        );
        unsupported(
            block_on(limited.safe_run(None, Work::Undo(capture), 0, HOLD)).map(drop),
            Feature::Undo,
        );
        assert_eq!(
            block_on(limited.safe_run(None, Work::Script(vec!["drop table t".into()]), 0, HOLD))
                .err(),
            Some(Error::Refused(Refusal::MixedRollback))
        );
        let run = block_on(limited.safe_run(None, script(), 0, HOLD)).unwrap();
        assert_eq!(
            run.report().undo,
            Reversibility::Refused(raica_domain::NoUndo::Unsupported)
        );
        run.decide(false);
        block_on(run.verdict()).unwrap();

        assert_eq!(count(&full), "Text(\"1\")");
        drop((full, reader, limited));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
