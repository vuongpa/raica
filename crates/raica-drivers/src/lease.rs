use std::{
    collections::HashMap,
    sync::{Mutex as StateMutex, PoisonError},
    time::Duration,
};

use raica_domain::{
    Capabilities, CommitMode, Dialect, Engine, Error, Feature, Outcome, Refusal, Result,
    ServerMessages, TableRef, TransactionState, Transport,
    sql::{Effect, effect_of, may_end_transaction, statements},
};
use tokio::{
    sync::{Mutex, MutexGuard},
    time::timeout,
};

use crate::{
    cancellation::{Cancellation, Running},
    changes::Job,
    ledger::Ledger,
    link::{Connector, Link, LinkTransaction, Opened},
    runtime::runtime,
    session::heads,
    tunnel::Forward,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const PING_TIMEOUT: Duration = Duration::from_secs(5);
const PROBE_ATTEMPTS: usize = 2;
const CLEANUP_ATTEMPTS: usize = 3;

type Slot = Option<Box<dyn Link>>;

pub(crate) struct Core {
    pub(crate) engine: Engine,
    pub(crate) dialect: Dialect,
    pub(crate) capabilities: &'static Capabilities,
    connector: Box<dyn Connector>,
    pub(crate) forward: Option<Forward>,
    pub(crate) ledger: Ledger,
    schema: StateMutex<Option<String>>,
    current: StateMutex<Option<String>>,
    loaded: StateMutex<HashMap<TableRef, Option<String>>>,
    server: StateMutex<Option<Engine>>,
    transport: StateMutex<Option<Transport>>,
    link: Mutex<Slot>,
    pub(crate) cancellation: Cancellation,
}

impl Drop for Core {
    fn drop(&mut self) {
        let _runtime = runtime().enter();
        self.link.get_mut().take();
        self.close_tunnel();
    }
}

impl Core {
    pub fn new(
        connector: Box<dyn Connector>,
        forward: Option<Forward>,
        ledger: Ledger,
        capabilities: &'static Capabilities,
    ) -> Self {
        Self {
            engine: connector.engine(),
            dialect: capabilities.dialect,
            capabilities,
            connector,
            forward,
            ledger,
            schema: StateMutex::new(None),
            current: StateMutex::new(None),
            loaded: StateMutex::default(),
            server: StateMutex::new(None),
            transport: StateMutex::new(None),
            link: Mutex::new(None),
            cancellation: Cancellation::default(),
        }
    }

    pub fn require(&self, feature: Feature) -> Result<()> {
        declared(self.engine, self.capabilities, feature)
    }

    pub async fn lease(&self, ticket: u64) -> Result<Lease<'_>> {
        let mut slot = match self.link.try_lock() {
            Ok(slot) => slot,
            Err(_) => self.cancellation.wait(self.link.lock()).await?,
        };
        let running = self.cancellation.enter(ticket)?;
        if let Some(link) = slot.as_mut()
            && !matches!(timeout(PING_TIMEOUT, link.is_alive()).await, Ok(true))
        {
            *slot = None;
            self.ledger.discard();
            if let Some(forward) = &self.forward {
                forward.reset();
            }
        }
        let link = match slot.take() {
            Some(link) => link,
            None => tokio::select! {
                opened = self.open() => opened?,
                () = running.cancelled() => return Err(Error::Cancelled),
            },
        };
        *slot = Some(link);
        let mut lease = Lease {
            core: self,
            slot,
            running,
        };
        lease.notice_ended_transaction().await;
        Ok(lease)
    }

    pub fn try_lease(&self, ticket: u64) -> Option<Lease<'_>> {
        let slot = self.link.try_lock().ok()?;
        let running = self.cancellation.enter(ticket).ok()?;
        slot.is_some().then_some(Lease {
            core: self,
            slot,
            running,
        })
    }

    pub fn close_tunnel(&self) {
        if let Some(forward) = &self.forward {
            forward.close();
        }
    }

    async fn forwarded(&self) -> Result<Option<u16>> {
        match &self.forward {
            Some(forward) => forward.port().await.map(Some),
            None => Ok(None),
        }
    }

    pub async fn second_link(&self) -> Result<Box<dyn Link>> {
        let forwarded = self.forwarded().await?;
        Ok(self.connector.open(forwarded).await?.link)
    }

    async fn configured(&self, forwarded: Option<u16>) -> Result<Opened> {
        timeout(CONNECT_TIMEOUT, async {
            let mut opened = self.connector.open(forwarded).await?;
            if self.ledger.state().read_only {
                opened.link.set_read_only(true).await?;
            }
            if let Some(schema) = self.schema() {
                let _ = opened.link.use_schema(&schema).await;
            }
            self.set_current(opened.link.current_schema().await?);
            Ok::<_, Error>(opened)
        })
        .await
        .map_err(|_| Error::Refused(Refusal::ConnectTimeout(CONNECT_TIMEOUT.as_secs())))?
    }

    async fn open(&self) -> Result<Box<dyn Link>> {
        let forwarded = self.forwarded().await?;
        let mut opened = match self.configured(forwarded).await {
            Ok(opened) => opened,
            Err(error) => {
                let Some(forward) = &self.forward else {
                    return Err(error);
                };
                let error = forward.explain(error).await;
                forward.reset();
                return Err(error);
            }
        };
        if self.capabilities.writes.is_none() {
            opened.link.set_read_only(true).await?;
        }
        self.cancellation.arm(opened.interrupter);
        *self.server.lock().unwrap_or_else(PoisonError::into_inner) = Some(opened.server);
        *self
            .transport
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = opened.transport;
        Ok(opened.link)
    }

    pub fn server(&self) -> Engine {
        self.server
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .unwrap_or(self.engine)
    }

    pub fn transport(&self) -> Option<Transport> {
        *self
            .transport
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn schema(&self) -> Option<String> {
        self.schema
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn remember_schema(&self, schema: &str) {
        *self.schema.lock().unwrap_or_else(PoisonError::into_inner) = Some(schema.to_string());
    }

    pub fn current(&self) -> Option<String> {
        self.current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn remember_loaded(&self, table: &TableRef, settings: String, from_top: bool) {
        let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        let unchanged = from_top || loaded.get(table) == Some(&Some(settings.clone()));
        loaded.insert(table.clone(), unchanged.then_some(settings));
    }

    pub fn loaded_under(&self, table: &TableRef) -> Option<Option<String>> {
        self.loaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(table)
            .cloned()
    }

    fn set_current(&self, schema: Option<String>) {
        *self.current.lock().unwrap_or_else(PoisonError::into_inner) = schema;
    }
}

pub(crate) struct Lease<'a> {
    core: &'a Core,
    slot: MutexGuard<'a, Slot>,
    running: Running<'a>,
}

impl<'a> Lease<'a> {
    pub fn core(&self) -> &'a Core {
        self.core
    }

    pub fn running(&self) -> &Running<'a> {
        &self.running
    }

    pub fn link_and_running(&mut self) -> Result<(&mut dyn Link, &Running<'a>)> {
        match self.slot.as_mut() {
            Some(link) => Ok((link.as_mut(), &self.running)),
            None => Err(Error::Refused(Refusal::Disconnected)),
        }
    }

    pub async fn enter<'p>(
        &mut self,
        database: Option<&str>,
        script: impl Iterator<Item = &'p Part>,
    ) -> Result<()> {
        if !self.core.capabilities.database_is_schema() {
            return Ok(());
        }
        let only_uses = script
            .flat_map(|part| heads(&part.text, self.core.dialect))
            .all(|head| head == "USE");
        match database {
            Some(database) => self.switch_to(database).await,
            None if self.core.current().is_some() && !only_uses => {
                Err(Error::Refused(Refusal::NoDatabaseChosen))
            }
            None => Ok(()),
        }
    }

    pub fn link(&mut self) -> Result<&mut Box<dyn Link>> {
        self.slot
            .as_mut()
            .ok_or(Error::Refused(Refusal::Disconnected))
    }

    pub async fn use_schema(&mut self, schema: &str) -> Result<()> {
        self.link()?.use_schema(schema).await?;
        self.core.set_current(Some(schema.to_string()));
        Ok(())
    }

    pub async fn switch_to(&mut self, schema: &str) -> Result<()> {
        if self.core.current().as_deref() == Some(schema) {
            return Ok(());
        }
        self.use_schema(schema).await
    }

    pub async fn observe_schema(&mut self) {
        self.running.pause();
        if let Some(link) = self.slot.as_mut()
            && let Ok(schema) = link.current_schema().await
        {
            self.core.set_current(schema);
        }
        self.running.resume();
    }

    pub fn drop_link(&mut self) {
        *self.slot = None;
        self.core.ledger.discard();
    }

    pub async fn alive(&mut self) -> bool {
        match self.slot.as_mut() {
            Some(link) => matches!(timeout(PING_TIMEOUT, link.is_alive()).await, Ok(true)),
            None => false,
        }
    }

    async fn run(&mut self, statement: &str) -> Result<u64> {
        self.link()?.run(statement).await
    }

    async fn begin(&mut self) -> Result<()> {
        self.run("BEGIN").await?;
        self.mark().await;
        Ok(())
    }

    async fn mark(&mut self) {
        for _ in 0..CLEANUP_ATTEMPTS {
            if let Some(link) = self.slot.as_mut()
                && link.mark_transaction().await.is_ok()
            {
                return;
            }
        }
    }

    async fn notice_ended_transaction(&mut self) {
        let reports_abort = match self.core.dialect {
            Dialect::Postgres => true,
            Dialect::Mysql
            | Dialect::Sqlite
            | Dialect::Oracle
            | Dialect::Mongo
            | Dialect::Redis => false,
        };
        if reports_abort || !self.core.ledger.is_open() {
            return;
        }
        if let Some(link) = self.slot.as_mut()
            && matches!(
                link.transaction_status(LinkTransaction::Active, true).await,
                Ok(LinkTransaction::Idle)
            )
        {
            self.core.ledger.discard();
        }
    }

    async fn check_pending(&mut self) -> Result<()> {
        let writes = self.core.ledger.transaction().pending_writes();
        let Err(error) = self.link()?.check_transaction().await else {
            return Ok(());
        };
        if error == Error::Refused(Refusal::TransactionEnded) {
            self.core.ledger.discard();
        } else {
            match self.observe(LinkTransaction::Active, false).await {
                Some(LinkTransaction::Active) => {}
                Some(LinkTransaction::Aborted) => {
                    self.core.ledger.set(TransactionState::Failed { writes });
                }
                Some(LinkTransaction::Idle) => self.core.ledger.discard(),
                None => self.drop_link(),
            }
        }
        Err(self.core.ledger.refusal().unwrap_or(error))
    }

    pub async fn observe(
        &mut self,
        expected: LinkTransaction,
        succeeded: bool,
    ) -> Option<LinkTransaction> {
        self.running.pause();
        let mut status = None;
        for _ in 0..PROBE_ATTEMPTS {
            if !succeeded && !self.alive().await {
                break;
            }
            let Some(link) = self.slot.as_mut() else {
                break;
            };
            status = link.transaction_status(expected, !succeeded).await.ok();
            if status.is_some() {
                break;
            }
        }
        self.running.resume();
        status
    }

    pub async fn roll_back(&mut self) {
        self.running.pause();
        if self.run("ROLLBACK").await.is_err() {
            *self.slot = None;
        }
        self.core.ledger.set(TransactionState::Idle);
        self.running.resume();
    }

    pub async fn roll_back_to_idle(&mut self) -> Result<()> {
        if !self.core.ledger.is_open() {
            self.core.ledger.set(TransactionState::Idle);
            return Ok(());
        }
        self.roll_back().await;
        if let Some(schema) = self.core.schema() {
            self.use_schema(&schema).await?;
        }
        self.observe_schema().await;
        Ok(())
    }

    pub async fn commit_own(&mut self) -> Result<()> {
        self.running.pause();
        if let Err(error) = self.link()?.check_transaction().await {
            if self.run("ROLLBACK").await.is_err() {
                *self.slot = None;
            }
            return Err(error);
        }
        let Err(error) = self.run("COMMIT").await else {
            return Ok(());
        };
        if !self.alive().await || self.run("ROLLBACK").await.is_err() {
            *self.slot = None;
            return Err(Error::Refused(Refusal::CommitUnknown));
        }
        Err(error)
    }

    pub async fn query_script(
        &mut self,
        statement: &str,
        writes: u32,
        max_rows: usize,
        heard: &mut ServerMessages,
    ) -> Result<Outcome> {
        let result = self.link()?.query(statement, max_rows).await;
        heard.append(self.link()?.take_messages());
        match self.observe(LinkTransaction::Idle, result.is_ok()).await {
            Some(LinkTransaction::Idle) => self.core.ledger.set(TransactionState::Idle),
            Some(LinkTransaction::Active) => {
                self.core.ledger.set(TransactionState::Open { writes });
                self.mark().await;
            }
            Some(LinkTransaction::Aborted) => {
                self.core.ledger.set(TransactionState::Failed { writes })
            }
            None => self.drop_link(),
        }
        result
    }

    pub async fn query_each(
        &mut self,
        parts: &[Part],
        max_rows: usize,
        heard: &mut ServerMessages,
    ) -> Result<Outcome> {
        let mut outcome = Outcome::Affected(0);
        for part in parts {
            let next = self.query_part(part, max_rows, heard).await?;
            if matches!(next, Outcome::Rows(_)) || !matches!(outcome, Outcome::Rows(_)) {
                outcome = next;
            }
        }
        Ok(outcome)
    }

    async fn query_part(
        &mut self,
        part: &Part,
        max_rows: usize,
        heard: &mut ServerMessages,
    ) -> Result<Outcome> {
        if self.running.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let ledger = &self.core.ledger;
        ledger.admit(self.core.dialect, part.effect, part.may_end)?;
        if ledger.is_open() && part.commits(self.core.dialect) {
            self.check_pending().await?;
        }
        let state = ledger.state();
        let opens = state.commit_mode == CommitMode::Manual
            && state.transaction == TransactionState::Idle
            && matches!(part.effect, Effect::Read | Effect::Write);
        if opens {
            self.begin().await?;
            ledger.begun();
        }
        let was_open = ledger.is_open();
        let expected = ledger.expected_after(part.effect);
        let result = self.link()?.query(&part.text, max_rows).await;
        heard.append(self.link()?.take_messages());
        match self.observe(expected, result.is_ok()).await {
            Some(status) => {
                ledger.record(self.core.dialect, part.effect, result.is_ok(), status);
                if part.effect == Effect::Write
                    && let Ok(outcome) = &result
                {
                    ledger.add_rows(rows_of(outcome));
                }
            }
            None => {
                self.drop_link();
                if let Some(refusal) = ledger.refusal() {
                    return Err(refusal);
                }
            }
        }
        let still_marked = was_open && matches!(part.effect, Effect::Read | Effect::Write);
        if opens && result.is_err() && ledger.is_open() {
            self.roll_back().await;
        } else if !still_marked && matches!(ledger.transaction(), TransactionState::Open { .. }) {
            self.mark().await;
        }
        result
    }

    pub async fn shield(&mut self) -> Result<bool> {
        let TransactionState::Open { writes } = self.core.ledger.transaction() else {
            return Ok(false);
        };
        self.running.pause();
        let shielded = self.link()?.shield().await;
        self.running.resume();
        let Err(error) = shielded else {
            return Ok(true);
        };
        match self.observe(LinkTransaction::Active, false).await {
            Some(LinkTransaction::Active) => {}
            Some(LinkTransaction::Aborted) => {
                self.core.ledger.set(TransactionState::Failed { writes });
            }
            Some(LinkTransaction::Idle) | None => self.drop_link(),
        }
        Err(error)
    }

    async fn unshield(&mut self) -> bool {
        for _ in 0..CLEANUP_ATTEMPTS {
            if let Some(link) = self.slot.as_mut()
                && link.unshield().await.is_ok()
            {
                return true;
            }
        }
        false
    }

    pub async fn conclude<T>(&mut self, shielded: bool, result: Result<T>) -> Result<T> {
        self.running.pause();
        if shielded {
            if !self.unshield().await {
                self.drop_link();
            }
        } else if result.is_err() && !self.alive().await {
            self.drop_link();
        }
        if result.is_err() {
            self.notice_ended_transaction().await;
        }
        self.settle(result)
    }

    pub async fn write_alone(&mut self, job: &Job<'_>) -> Result<u64> {
        self.begin().await?;
        let dialect = self.core.dialect;
        let link = self
            .slot
            .as_mut()
            .ok_or(Error::Refused(Refusal::Disconnected))?;
        let written = job.write(link.as_mut(), &self.running, dialect).await;
        self.running.pause();
        match written {
            Ok(total) => self.commit_own().await.map(|()| total),
            Err(error) => {
                self.roll_back().await;
                Err(error)
            }
        }
    }

    pub async fn write_joined(&mut self, job: &Job<'_>) -> Result<u64> {
        let opened = !self.core.ledger.is_open();
        if opened {
            self.begin().await?;
            self.core.ledger.begun();
        }
        let mut written = self.run("SAVEPOINT raica_apply").await.map(|_| 0);
        if written.is_ok() {
            let dialect = self.core.dialect;
            let link = self
                .slot
                .as_mut()
                .ok_or(Error::Refused(Refusal::Disconnected))?;
            written = job.write(link.as_mut(), &self.running, dialect).await;
        }
        self.running.pause();
        if written.is_ok()
            && let Err(error) = self.run("RELEASE SAVEPOINT raica_apply").await
        {
            written = Err(error);
        }
        match written {
            Ok(total) => {
                self.core.ledger.wrote(job.statements());
                self.core.ledger.add_rows(total);
                Ok(total)
            }
            Err(error) => {
                self.undo_batch(opened).await;
                Err(self.core.ledger.refusal().unwrap_or(error))
            }
        }
    }

    async fn discard_savepoint(&mut self) -> bool {
        for _ in 0..CLEANUP_ATTEMPTS {
            if self.run("ROLLBACK TO SAVEPOINT raica_apply").await.is_ok()
                && self.run("RELEASE SAVEPOINT raica_apply").await.is_ok()
            {
                return true;
            }
        }
        false
    }

    async fn undo_batch(&mut self, opened: bool) {
        let undone = self.discard_savepoint().await;
        if opened {
            self.roll_back().await;
        } else if !undone {
            match self.observe(LinkTransaction::Active, false).await {
                Some(LinkTransaction::Idle) => self.core.ledger.discard(),
                _ => self.drop_link(),
            }
        }
    }

    pub async fn commit(&mut self) -> Result<()> {
        let ledger = &self.core.ledger;
        if let Some(refusal) = ledger.refusal() {
            return Err(refusal);
        }
        let writes = match ledger.transaction() {
            TransactionState::Open { writes } => writes,
            TransactionState::Failed { .. } => {
                return Err(Error::Refused(Refusal::FailedTransaction));
            }
            _ => return Ok(()),
        };
        self.check_pending().await?;
        let Err(error) = self.run("COMMIT").await else {
            ledger.set(TransactionState::Idle);
            return Ok(());
        };
        match self.observe(LinkTransaction::Active, false).await {
            Some(LinkTransaction::Idle) => ledger.set(TransactionState::Idle),
            Some(LinkTransaction::Active) => {
                ledger.set(TransactionState::Open { writes });
                self.mark().await;
            }
            Some(LinkTransaction::Aborted) => ledger.set(TransactionState::Failed { writes }),
            None => {
                *self.slot = None;
                ledger.commit_unknown();
                return Err(Error::Refused(Refusal::CommitUnknown));
            }
        }
        Err(error)
    }

    pub async fn end_without_pending_work(&mut self) -> Result<()> {
        if let Some(refusal) = self.core.ledger.refusal() {
            return Err(refusal);
        }
        match self.core.ledger.transaction() {
            TransactionState::Open { writes: 0 } | TransactionState::Failed { writes: 0 } => {
                self.roll_back().await;
                Ok(())
            }
            TransactionState::Idle => Ok(()),
            _ => Err(Error::Refused(Refusal::OpenTransaction)),
        }
    }

    pub fn settle_read<T>(&self, result: Result<T>) -> Result<T> {
        if self.running.is_cancelled() {
            Err(Error::Cancelled)
        } else {
            result
        }
    }

    pub fn settle<T>(&self, result: Result<T>) -> Result<T> {
        match result {
            Err(Error::Refused(Refusal::CommitUnknown)) => result,
            Err(_) if self.running.is_cancelled() => Err(Error::Cancelled),
            result => result,
        }
    }
}

pub(crate) fn rows_of(outcome: &Outcome) -> u64 {
    match outcome {
        Outcome::Affected(affected) => *affected,
        Outcome::Rows(result) => result.rows.len() as u64,
    }
}

pub(crate) struct Part {
    pub(crate) text: String,
    pub(crate) effect: Effect,
    may_end: bool,
}

impl Part {
    fn commits(&self, dialect: Dialect) -> bool {
        matches!(
            self.effect,
            Effect::Commit | Effect::Chain | Effect::ImplicitCommit
        ) && !heads(&self.text, dialect).any(|head| head == "ROLLBACK" || head == "ABORT")
    }
}

pub(crate) fn declared(
    engine: Engine,
    capabilities: &Capabilities,
    feature: Feature,
) -> Result<()> {
    if capabilities.allows(feature) {
        Ok(())
    } else {
        Err(Error::Refused(Refusal::Unsupported(engine, feature)))
    }
}

fn only_names_a_statement(statement: &str, dialect: Dialect) -> bool {
    dialect.rules().implicit_commits
        && statement.split_whitespace().next().is_some_and(|word| {
            word.eq_ignore_ascii_case("prepare") || word.eq_ignore_ascii_case("deallocate")
        })
}

pub(crate) fn parts(script: &str, dialect: Dialect) -> Vec<Part> {
    let ranges = statements(script, dialect);
    let whole = ranges.len() == 1;
    ranges
        .into_iter()
        .map(|range| {
            let single = &script[range];
            Part {
                effect: if only_names_a_statement(single, dialect) {
                    Effect::Read
                } else {
                    effect_of(single, dialect)
                },
                may_end: may_end_transaction(single, dialect),
                text: if whole { script } else { single }.to_string(),
            }
        })
        .collect()
}
