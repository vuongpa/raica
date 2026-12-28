use std::{
    convert::Infallible,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use async_trait::async_trait;
use raica_domain::{
    Capture, CsvImport, Dialect, Error, Execution, Failure, Feature, NoUndo, Outcome, Refusal,
    Result, Reversibility, Rollback, RowChange, RunReport, SafeRun, ServerMessages, TableRef,
    TransactionState, Verdict, Work,
    sql::{Effect, Safety, left_changed, safety_of, write_targets},
};
use tokio::{
    sync::{oneshot, watch},
    time::sleep,
};

use crate::{
    changes::{Batch, total},
    import,
    lease::{Core, Lease, Part, parts, rows_of},
    link::{LinkTransaction, Ran},
    runtime::runtime,
    undo,
};

const BLOCKED_REFRESH: Duration = Duration::from_secs(1);

pub(crate) enum Plan {
    Script(Vec<Vec<Part>>),
    Changes { table: TableRef, batch: Batch },
    Undo(Arc<Capture>),
    Import(CsvImport),
}

impl Plan {
    pub fn new(dialect: Dialect, rollback: Rollback, work: Work) -> Result<Self> {
        match work {
            Work::Script(scripts) => {
                let scripts: Vec<Vec<Part>> = scripts
                    .iter()
                    .map(|script| parts(script, dialect))
                    .collect();
                for part in scripts.iter().flatten() {
                    if part.effect == Effect::Rollback {
                        return Err(Error::Refused(Refusal::OwnTransaction));
                    }
                    match safety_of(&part.text, dialect, rollback) {
                        Safety::Read | Safety::Reversible => {}
                        Safety::Control => return Err(Error::Refused(Refusal::OwnTransaction)),
                        Safety::Irreversible => {
                            return Err(Error::Refused(Refusal::MixedRollback));
                        }
                    }
                }
                Ok(Plan::Script(scripts))
            }
            Work::Changes { table, changes } => {
                let batch = Batch::plan(dialect, &table, &changes)?;
                Ok(Plan::Changes { table, batch })
            }
            Work::Undo(capture) => Ok(Plan::Undo(capture)),
            Work::Import(import) => Ok(Plan::Import(import)),
        }
    }

    fn targets(&self, dialect: Dialect) -> Vec<TableRef> {
        match self {
            Plan::Script(scripts) => scripts
                .iter()
                .flatten()
                .filter(|part| part.effect != Effect::Read)
                .flat_map(|part| write_targets(&part.text, dialect))
                .collect(),
            Plan::Changes { table, .. } => vec![table.clone()],
            Plan::Undo(capture) => vec![capture.target.table.clone()],
            Plan::Import(import) => vec![import.table.clone()],
        }
    }

    pub fn scripts(&self) -> impl Iterator<Item = &Part> {
        match self {
            Plan::Script(scripts) => scripts.as_slice(),
            Plan::Changes { .. } | Plan::Undo(_) | Plan::Import(_) => &[],
        }
        .iter()
        .flatten()
    }
}

pub(crate) struct Request {
    pub database: Option<String>,
    pub plan: Plan,
    pub max_rows: usize,
    pub hold: Duration,
}

struct Opening {
    report: oneshot::Sender<std::result::Result<RunReport, Failure>>,
    decision: oneshot::Receiver<bool>,
    waiting: watch::Sender<Vec<String>>,
    verdict: oneshot::Sender<Result<Verdict>>,
}

pub(crate) async fn start(
    core: Arc<Core>,
    ticket: u64,
    request: Request,
) -> std::result::Result<Held, Failure> {
    let (report, reported) = oneshot::channel();
    let (decide, decision) = oneshot::channel();
    let (waiting, blocked) = watch::channel(Vec::new());
    let (verdict, settled) = oneshot::channel();
    let opening = Opening {
        report,
        decision,
        waiting,
        verdict,
    };
    runtime().spawn(drive(core, ticket, request, opening));
    let report = reported.await.map_err(|_| abandoned())??;
    Ok(Held {
        report,
        decision: Mutex::new(Some(decide)),
        waiting: blocked,
        verdict: tokio::sync::Mutex::new(Some(settled)),
    })
}

fn abandoned() -> Error {
    Error::Refused(Refusal::Driver("the safe run stopped early".into()))
}

async fn drive(core: Arc<Core>, ticket: u64, request: Request, opening: Opening) {
    let mut lease = match core.lease(ticket).await {
        Ok(lease) => lease,
        Err(error) => {
            let _ = opening.report.send(Err(error.into()));
            return;
        }
    };
    let mut heard = ServerMessages::default();
    let (report, backend) = match rehearse(&mut lease, &request, &mut heard).await {
        Ok(rehearsed) => rehearsed,
        Err(error) => {
            let failed = lease.settle(Err(error)).map_err(|error| Failure {
                error,
                messages: heard,
            });
            let _ = opening.report.send(failed);
            return;
        }
    };
    if opening.report.send(Ok(report)).is_err() {
        abandon(&mut lease).await;
        return;
    }
    let choice = tokio::select! {
        decided = opening.decision => match decided {
            Ok(true) => Verdict::Committed,
            _ => Verdict::RolledBack,
        },
        () = sleep(request.hold) => Verdict::Expired,
        () = lease.running().cancelled() => Verdict::RolledBack,
        never = watch_blocked(&core, backend, &opening.waiting) => match never {},
    };
    let settled = settle(&mut lease, choice).await;
    finish(&mut lease).await;
    let _ = opening.verdict.send(settled);
}

async fn rehearse(
    lease: &mut Lease<'_>,
    request: &Request,
    heard: &mut ServerMessages,
) -> Result<(RunReport, Option<u64>)> {
    let core = lease.core();
    if let Some(refusal) = core.ledger.refusal() {
        return Err(refusal);
    }
    let state = core.ledger.state();
    if state.read_only {
        return Err(Error::ReadOnly);
    }
    if state.transaction != TransactionState::Idle {
        return Err(Error::Refused(Refusal::OpenTransaction));
    }
    lease
        .enter(request.database.as_deref(), request.plan.scripts())
        .await?;
    let targets = request.plan.targets(core.dialect);
    if let Some(table) = lease.link()?.non_transactional(&targets).await? {
        return Err(Error::Refused(Refusal::NotTransactional(table)));
    }
    if let Plan::Changes { table, batch } = &request.plan {
        let loaded = core.loaded_under(table);
        batch.admit(lease.link()?.as_mut(), table, loaded).await?;
    }
    if let Plan::Import(import) = &request.plan {
        import::admit(lease.link()?.as_mut(), import).await?;
    }
    let backend = lease.link()?.backend().await?;
    if let Err(error) = lease.link()?.begin_safe_run().await {
        abandon(lease).await;
        return Err(error);
    }
    lease.link()?.take_messages();
    let mut succeeded = 0;
    match attempt(lease, request, heard, &mut succeeded).await {
        Ok(report) => Ok((report, backend)),
        Err(error) => {
            if let Ok(link) = lease.link() {
                heard.append(link.take_messages());
            }
            abandon(lease).await;
            restore_settings(lease, &request.plan, succeeded).await;
            Err(error)
        }
    }
}

async fn restore_settings(lease: &mut Lease<'_>, plan: &Plan, succeeded: usize) {
    let dialect = lease.core().dialect;
    let statements: Vec<&str> = plan.scripts().map(|part| part.text.as_str()).collect();
    for restore in left_changed(dialect, &statements, succeeded) {
        if let Ok(link) = lease.link()
            && link.run(restore).await.is_err()
        {
            lease.drop_link();
        }
    }
}

async fn attempt(
    lease: &mut Lease<'_>,
    request: &Request,
    heard: &mut ServerMessages,
    succeeded: &mut usize,
) -> Result<RunReport> {
    let dialect = lease.core().dialect;
    let mut executions = Vec::new();
    let mut ran = Vec::new();
    let keeps_undo = lease.core().capabilities.allows(Feature::Undo);
    let mut prepared = if keeps_undo {
        undo::Prepared::Nothing
    } else {
        undo::Prepared::Refused(NoUndo::Unsupported)
    };
    let mut new_keys = Vec::new();
    let mut restoration = None;
    match &request.plan {
        Plan::Script(scripts) => {
            if keeps_undo {
                prepared = undo::prepare(lease, scripts).await?;
            }
            for script in scripts {
                let started = Instant::now();
                let mut outcome = Outcome::Affected(0);
                *heard = ServerMessages::default();
                for part in script {
                    let next = run_part(lease, part, request.max_rows, heard).await?;
                    *succeeded += 1;
                    if part.effect != Effect::Read {
                        ran.push(Ran {
                            statement: part.text.clone(),
                            affected: rows_of(&next),
                        });
                    }
                    if matches!(next, Outcome::Rows(_)) || !matches!(outcome, Outcome::Rows(_)) {
                        outcome = next;
                    }
                }
                executions.push(Execution {
                    outcome,
                    elapsed: started.elapsed(),
                    switched: None,
                    messages: std::mem::take(heard),
                });
            }
        }
        Plan::Changes { table, batch } => {
            let changes: Vec<&RowChange> = batch.changes().collect();
            if keeps_undo {
                prepared = undo::prepare_changes(lease, table, &changes).await?;
            }
            let named = match &prepared {
                undo::Prepared::Read(before) => Some(&before.table),
                _ => None,
            };
            let started = Instant::now();
            let (link, running) = lease.link_and_running()?;
            let written = batch.write(link, running, named).await?;
            (ran, new_keys) = (written.ran, written.new_keys);
            executions.push(Execution {
                outcome: Outcome::Affected(total(&ran)),
                elapsed: started.elapsed(),
                switched: None,
                messages: ServerMessages::default(),
            });
        }
        Plan::Undo(capture) => {
            let started = Instant::now();
            let (link, running) = lease.link_and_running()?;
            let mut restored = undo::restore(link, running, dialect, capture).await?;
            still_inside(lease).await?;
            ran = std::mem::take(&mut restored.ran);
            executions.push(Execution {
                outcome: Outcome::Affected(total(&ran)),
                elapsed: started.elapsed(),
                switched: None,
                messages: ServerMessages::default(),
            });
            restoration = Some(restored);
        }
        Plan::Import(import) => {
            prepared = undo::Prepared::Refused(NoUndo::Import);
            let started = Instant::now();
            let (link, running) = lease.link_and_running()?;
            let rows = import::write(link, running, dialect, import).await?;
            still_inside(lease).await?;
            ran.push(Ran {
                statement: import::head(dialect, import),
                affected: rows,
            });
            executions.push(Execution {
                outcome: Outcome::Affected(rows),
                elapsed: started.elapsed(),
                switched: None,
                messages: ServerMessages::default(),
            });
        }
    }
    if !matches!(request.plan, Plan::Script(_))
        && let Some(written) = executions.last_mut()
    {
        written.messages = lease.link()?.take_messages();
    }
    let counted = lease.link()?.count_safe_run(&ran).await?;
    let undo = match restoration {
        Some(restored) => {
            undo::wrote_only_these(&counted, &restored.capture)?;
            Reversibility::Restores {
                restored: Arc::new(restored.capture),
                statements: ran.iter().map(|ran| ran.statement.clone()).collect(),
                skipped: restored.skipped,
            }
        }
        None => {
            let affected = ran.iter().map(|ran| ran.affected).sum();
            undo::conclude(lease, prepared, affected, new_keys, &counted).await?
        }
    };
    lease.running().pause();
    if lease.running().is_cancelled() {
        return Err(Error::Cancelled);
    }
    Ok(RunReport {
        executions,
        impacts: counted.impacts,
        uncounted: counted.uncounted,
        undo,
        hold: request.hold,
    })
}

async fn still_inside(lease: &mut Lease<'_>) -> Result<()> {
    match lease.observe(LinkTransaction::Active, true).await {
        Some(LinkTransaction::Active) => match lease.core().dialect {
            Dialect::Postgres => lease.link()?.check_transaction().await,
            Dialect::Mysql
            | Dialect::Sqlite
            | Dialect::Oracle
            | Dialect::Mongo
            | Dialect::Redis => Ok(()),
        },
        _ => Err(Error::Refused(Refusal::TransactionEnded)),
    }
}

async fn run_part(
    lease: &mut Lease<'_>,
    part: &Part,
    max_rows: usize,
    heard: &mut ServerMessages,
) -> Result<Outcome> {
    if lease.running().is_cancelled() {
        return Err(Error::Cancelled);
    }
    let outcome = lease.link()?.query(&part.text, max_rows).await;
    heard.append(lease.link()?.take_messages());
    let outcome = outcome?;
    still_inside(lease).await?;
    Ok(outcome)
}

async fn watch_blocked(
    core: &Core,
    backend: Option<u64>,
    waiting: &watch::Sender<Vec<String>>,
) -> Infallible {
    if let Some(backend) = backend
        && let Ok(mut watcher) = core.second_link().await
    {
        while let Ok(blocked) = watcher.blocked_by(backend).await {
            waiting.send_replace(blocked);
            sleep(BLOCKED_REFRESH).await;
        }
        waiting.send_replace(Vec::new());
    }
    std::future::pending().await
}

async fn settle(lease: &mut Lease<'_>, choice: Verdict) -> Result<Verdict> {
    if choice == Verdict::Committed {
        if !lease.alive().await {
            lease.drop_link();
            return Err(Error::Refused(Refusal::LostBeforeCommit));
        }
        let committed = lease.commit_own().await;
        lease.observe_schema().await;
        return committed.map(|()| Verdict::Committed);
    }
    Ok(match undo(lease).await {
        true => Verdict::PartlyRolledBack,
        false => choice,
    })
}

async fn undo(lease: &mut Lease<'_>) -> bool {
    lease.running().pause();
    let undone = match lease.link() {
        Ok(link) => link.roll_back_safe_run().await,
        Err(error) => Err(error),
    };
    undone.unwrap_or_else(|_| {
        lease.drop_link();
        false
    })
}

async fn finish(lease: &mut Lease<'_>) {
    if let Ok(link) = lease.link()
        && link.end_safe_run().await.is_err()
    {
        lease.drop_link();
    }
}

async fn abandon(lease: &mut Lease<'_>) {
    undo(lease).await;
    finish(lease).await;
}

pub(crate) struct Held {
    report: RunReport,
    decision: Mutex<Option<oneshot::Sender<bool>>>,
    waiting: watch::Receiver<Vec<String>>,
    verdict: tokio::sync::Mutex<Option<oneshot::Receiver<Result<Verdict>>>>,
}

#[async_trait]
impl SafeRun for Held {
    fn report(&self) -> &RunReport {
        &self.report
    }

    fn waiting(&self) -> Vec<String> {
        self.waiting.borrow().clone()
    }

    fn decide(&self, commit: bool) {
        let decision = self
            .decision
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(decision) = decision {
            let _ = decision.send(commit);
        }
    }

    async fn verdict(&self) -> Result<Verdict> {
        match self.verdict.lock().await.take() {
            Some(settled) => settled.await.map_err(|_| abandoned())?,
            None => Err(abandoned()),
        }
    }
}
