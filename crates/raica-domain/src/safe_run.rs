use std::time::Duration;

use async_trait::async_trait;

use crate::{Execution, Result, RowChange, TableRef};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Work {
    Script(Vec<String>),
    Changes {
        table: TableRef,
        changes: Vec<RowChange>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RowEffect {
    Inserted,
    Updated,
    Deleted,
    Touched,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Impact {
    pub table: String,
    pub effect: RowEffect,
    pub rows: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Uncounted {
    ForeignKey {
        table: String,
        parent: String,
        rule: String,
    },
    Trigger {
        name: String,
        table: String,
    },
    StatisticsOff,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunReport {
    pub executions: Vec<Execution>,
    pub impacts: Vec<Impact>,
    pub uncounted: Vec<Uncounted>,
    pub hold: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Committed,
    RolledBack,
    Expired,
    PartlyRolledBack,
}

#[async_trait]
pub trait SafeRun: Send + Sync {
    fn report(&self) -> &RunReport;
    fn waiting(&self) -> Vec<String>;
    fn decide(&self, commit: bool);
    async fn verdict(&self) -> Result<Verdict>;
}
