use std::{
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use raica_domain::{
    CommitMode, Dialect, Error, Refusal, Result, SessionState, TransactionState, sql::Effect,
};

use crate::link::LinkTransaction;

pub(crate) struct Ledger {
    state: Mutex<SessionState>,
}

impl Ledger {
    pub fn new(commit_mode: CommitMode, read_only: bool) -> Self {
        Self {
            state: Mutex::new(SessionState {
                commit_mode,
                read_only,
                ..SessionState::default()
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, SessionState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn state(&self) -> SessionState {
        *self.lock()
    }

    pub fn transaction(&self) -> TransactionState {
        self.lock().transaction
    }

    pub fn is_open(&self) -> bool {
        is_open(self.transaction())
    }

    pub fn import_started(&self) {
        self.lock().importing += 1;
    }

    pub fn import_ended(&self) {
        let mut state = self.lock();
        state.importing = state.importing.saturating_sub(1);
    }

    pub fn may_commit(&self) -> Result<()> {
        let state = self.state();
        let joins =
            state.commit_mode == CommitMode::Manual || state.transaction != TransactionState::Idle;
        if state.importing > 0 && joins {
            return Err(Error::Refused(Refusal::ImportRunning));
        }
        Ok(())
    }

    pub fn set_mode(&self, commit_mode: CommitMode) {
        self.lock().commit_mode = commit_mode;
    }

    pub fn set_read_only(&self, read_only: bool) {
        self.lock().read_only = read_only;
    }

    pub fn set(&self, transaction: TransactionState) {
        let mut state = self.lock();
        state.transaction = transaction;
        if transaction == TransactionState::Idle {
            state.rows = 0;
            state.opened = None;
            state.touched = None;
        } else {
            let now = Instant::now();
            state.opened.get_or_insert(now);
            state.touched = Some(now);
        }
    }

    pub fn touch(&self) {
        let mut state = self.lock();
        if is_open(state.transaction) {
            state.touched = Some(Instant::now());
        }
    }

    pub fn add_rows(&self, rows: u64) {
        let mut state = self.lock();
        if is_open(state.transaction) {
            state.rows = state.rows.saturating_add(rows);
        }
    }

    pub fn idle_for(&self, limit: Duration) -> bool {
        let state = self.state();
        is_open(state.transaction) && state.touched.is_some_and(|at| at.elapsed() >= limit)
    }

    pub fn begun(&self) {
        self.set(TransactionState::Open { writes: 0 });
    }

    pub fn wrote(&self, count: u32) {
        let writes = self.transaction().pending_writes().saturating_add(count);
        self.set(TransactionState::Open { writes });
    }

    pub fn refusal(&self) -> Option<Error> {
        match self.transaction() {
            TransactionState::Lost { writes } => {
                Some(Error::Refused(Refusal::TransactionLost(writes)))
            }
            TransactionState::Unknown { .. } => Some(Error::Refused(Refusal::CommitUnknown)),
            _ => None,
        }
    }

    pub fn admit(&self, dialect: Dialect, effect: Effect, may_end: bool) -> Result<()> {
        if let Some(refusal) = self.refusal()
            && effect != Effect::Rollback
        {
            return Err(refusal);
        }
        let writes = self.transaction().pending_writes();
        let commits = effect == Effect::ImplicitCommit
            || (dialect.rules().implicit_commits && effect == Effect::Begin)
            || (may_end && matches!(effect, Effect::Read | Effect::Write));
        if commits && writes > 0 && self.is_open() {
            return Err(Error::Refused(Refusal::ImplicitCommit(writes)));
        }
        Ok(())
    }

    pub fn expected_after(&self, effect: Effect) -> LinkTransaction {
        match effect {
            Effect::Begin | Effect::Chain => LinkTransaction::Active,
            Effect::Commit | Effect::Rollback | Effect::ImplicitCommit => LinkTransaction::Idle,
            Effect::Read | Effect::Write => match self.transaction() {
                TransactionState::Open { .. } => LinkTransaction::Active,
                TransactionState::Failed { .. } => LinkTransaction::Aborted,
                _ => LinkTransaction::Idle,
            },
        }
    }

    pub fn record(
        &self,
        dialect: Dialect,
        effect: Effect,
        succeeded: bool,
        status: LinkTransaction,
    ) {
        let previous = self.transaction();
        let writes = previous.pending_writes();
        match status {
            LinkTransaction::Idle => {
                let ended_on_purpose = (succeeded && !dialect.rules().implicit_commits)
                    || matches!(
                        effect,
                        Effect::Commit | Effect::Rollback | Effect::ImplicitCommit
                    );
                if is_open(previous) && !ended_on_purpose {
                    self.discard();
                } else {
                    self.set(TransactionState::Idle);
                }
            }
            LinkTransaction::Active => {
                let writes = match effect {
                    Effect::Chain if succeeded => 0,
                    Effect::Write if succeeded => writes.saturating_add(1),
                    _ => writes,
                };
                self.set(TransactionState::Open { writes });
            }
            LinkTransaction::Aborted => self.set(TransactionState::Failed { writes }),
        }
    }

    pub fn discard(&self) {
        let transaction = self.transaction();
        if is_open(transaction) {
            let writes = transaction.pending_writes();
            self.set(self.gone(writes, TransactionState::Lost { writes }));
        }
    }

    pub fn commit_unknown(&self) {
        let writes = self.transaction().pending_writes();
        self.set(self.gone(writes, TransactionState::Unknown { writes }));
    }

    fn gone(&self, writes: u32, reported: TransactionState) -> TransactionState {
        if writes > 0 || self.state().commit_mode != CommitMode::Manual {
            reported
        } else {
            TransactionState::Idle
        }
    }
}

fn is_open(transaction: TransactionState) -> bool {
    matches!(
        transaction,
        TransactionState::Open { .. } | TransactionState::Failed { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(mode: CommitMode, writes: u32) -> Ledger {
        let ledger = Ledger::new(mode, false);
        ledger.set(TransactionState::Open { writes });
        ledger
    }

    #[test]
    fn a_vanished_transaction_is_reported_when_something_could_be_lost() {
        let ledger = open(CommitMode::Manual, 2);
        ledger.discard();
        assert_eq!(ledger.transaction(), TransactionState::Lost { writes: 2 });
        assert!(
            ledger
                .admit(Dialect::Postgres, Effect::Read, false)
                .is_err()
        );
        assert!(
            ledger
                .admit(Dialect::Postgres, Effect::Rollback, false)
                .is_ok()
        );

        let ledger = open(CommitMode::Auto, 0);
        ledger.discard();
        assert_eq!(ledger.transaction(), TransactionState::Lost { writes: 0 });

        let ledger = open(CommitMode::Manual, 0);
        ledger.discard();
        assert_eq!(ledger.transaction(), TransactionState::Idle);
    }

    #[test]
    fn a_failed_statement_that_ends_the_transaction_loses_the_work() {
        let ledger = open(CommitMode::Manual, 1);
        ledger.record(
            Dialect::Postgres,
            Effect::Write,
            false,
            LinkTransaction::Idle,
        );
        assert_eq!(ledger.transaction(), TransactionState::Lost { writes: 1 });

        let ledger = open(CommitMode::Manual, 1);
        ledger.record(
            Dialect::Postgres,
            Effect::Commit,
            false,
            LinkTransaction::Idle,
        );
        assert_eq!(ledger.transaction(), TransactionState::Idle);
    }

    #[test]
    fn a_mysql_statement_that_was_not_asked_to_end_the_transaction_loses_the_work() {
        let ledger = open(CommitMode::Manual, 1);
        ledger.record(Dialect::Mysql, Effect::Write, true, LinkTransaction::Idle);
        assert_eq!(ledger.transaction(), TransactionState::Lost { writes: 1 });

        let ledger = open(CommitMode::Manual, 1);
        ledger.record(Dialect::Sqlite, Effect::Read, true, LinkTransaction::Idle);
        assert_eq!(ledger.transaction(), TransactionState::Idle);
    }

    #[test]
    fn only_successful_writes_are_counted() {
        let ledger = open(CommitMode::Manual, 0);
        let record =
            |effect, succeeded, status| ledger.record(Dialect::Postgres, effect, succeeded, status);
        record(Effect::Read, true, LinkTransaction::Active);
        record(Effect::Write, true, LinkTransaction::Active);
        record(Effect::Write, false, LinkTransaction::Active);
        assert_eq!(ledger.transaction(), TransactionState::Open { writes: 1 });
        record(Effect::Write, false, LinkTransaction::Aborted);
        assert_eq!(ledger.transaction(), TransactionState::Failed { writes: 1 });
    }

    #[test]
    fn mysql_statements_that_would_commit_pending_work_are_refused() {
        let ledger = open(CommitMode::Manual, 1);
        for effect in [Effect::ImplicitCommit, Effect::Begin] {
            assert_eq!(
                ledger.admit(Dialect::Mysql, effect, false),
                Err(Error::Refused(Refusal::ImplicitCommit(1)))
            );
        }
        assert_eq!(
            ledger.admit(Dialect::Mysql, Effect::Write, true),
            Err(Error::Refused(Refusal::ImplicitCommit(1)))
        );
        assert!(
            ledger
                .admit(Dialect::Postgres, Effect::Begin, false)
                .is_ok()
        );
    }
}
