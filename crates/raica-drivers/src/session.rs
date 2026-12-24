use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use raica_domain::{
    Catalog, CommitMode, ConnectionProfile, CsvImport, Engine, Error, Execution, Failure, Outcome,
    PageRequest, Refusal, Result, ResultSet, RowChange, RowSink, SafeRun, SchemaObject,
    ServerMessages, ServerSession, ServerSessions, Session, SessionAction, SessionState, TableRef,
    TableStructure, TableSummary, TransactionControl, TransactionState, Transport, Work,
    sql::{
        Effect, Risk, Safety, can_rerun, count_query, first_word, page_query, risk_of, safety_of,
        statements, write_targets,
    },
};

use crate::{
    changes::{Batch, Job},
    import::refuse_unwritable,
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
        let commit_mode = profile.environment.policy().commit_mode;
        let ledger = Ledger::new(commit_mode, profile.read_only);
        let core = Arc::new(Core::new(Box::new(connector), forward, ledger));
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
            let parts = parts(&statement, core.engine);
            let reads = risk_of(&statement, core.engine) == Risk::Read;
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
            if state.read_only && !reads {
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
            if may_move(core.engine, &statement) {
                lease.observe_schema().await;
                if core.engine == Engine::Mysql {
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
        if !can_rerun(self.core.engine, statement) {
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
            let parts = parts(&statement, core.engine);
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
            write(
                &core,
                &mut lease,
                state.commit_mode,
                Job::Import(&import),
                &import.table,
            )
            .await
        })
        .await
    }

    async fn save(
        &self,
        table: &TableRef,
        changes: &[RowChange],
        confirmed: bool,
    ) -> std::result::Result<(u64, ServerMessages), Failure> {
        let (core, ticket) = self.begin();
        let batch = Batch::plan(core.engine, table, changes)?;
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
            let written = write(
                &core,
                &mut lease,
                state.commit_mode,
                Job::Changes(&batch),
                &table,
            )
            .await;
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
    table: &TableRef,
) -> Result<u64> {
    if let Job::Import(import) = &job {
        let shielded = lease.shield().await?;
        let unwritable = lease.link()?.unwritable_columns(table).await;
        let unwritable = lease.conclude(shielded, unwritable).await?;
        refuse_unwritable(import, &unwritable)?;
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
    let engine = lease.core().engine;
    for text in parts.iter().map(|part| part.text.as_str()).chain([sent]) {
        let allowed = match safety_of(text, engine) {
            Safety::Read => true,
            Safety::Control => return Err(Error::Refused(Refusal::OwnTransaction)),
            Safety::Irreversible => confirmed,
            Safety::Reversible => {
                confirmed
                    && lease
                        .link()?
                        .non_transactional(&write_targets(text, engine))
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

pub(crate) fn heads(script: &str, engine: Engine) -> impl Iterator<Item = String> {
    statements(script, engine)
        .into_iter()
        .filter_map(move |range| first_word(&script[range], engine))
}

fn may_move(engine: Engine, script: &str) -> bool {
    let movers: &[&str] = match engine {
        Engine::Mysql => &["USE", "DROP"],
        Engine::Postgres => &[
            "SET", "RESET", "DISCARD", "COMMIT", "END", "ROLLBACK", "ABORT",
        ],
        Engine::Sqlite => &[],
    };
    heads(script, engine).any(|head| movers.contains(&head.as_str()))
}

fn home_of(engine: Engine, request: &PageRequest) -> Option<String> {
    (engine == Engine::Mysql && !request.table.schema.is_empty())
        .then(|| request.table.schema.clone())
}

fn single_read(engine: Engine, statement: String) -> Result<String> {
    if statements(&statement, engine).len() != 1 || risk_of(&statement, engine) != Risk::Read {
        return Err(Error::Refused(Refusal::UnsafeFilter));
    }
    Ok(statement)
}

fn page_statement(engine: Engine, request: &PageRequest) -> Result<String> {
    let request = PageRequest {
        limit: request.limit.saturating_add(1),
        ..request.clone()
    };
    single_read(engine, page_query(engine, &request))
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
        let (core, ticket) = self.begin();
        let request = Request {
            plan: Plan::new(core.engine, work)?,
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
        let statement = page_statement(core.engine, request)?;
        let database = home_of(core.engine, request);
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
        let statement = single_read(core.engine, count_query(core.engine, request))?;
        let database = home_of(core.engine, request);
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
