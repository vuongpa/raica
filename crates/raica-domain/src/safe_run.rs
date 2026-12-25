use std::{sync::Arc, time::Duration};

use async_trait::async_trait;

use crate::{Capture, CsvImport, Execution, NoUndo, Result, RowChange, Skipped, TableRef};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Work {
    Script(Vec<String>),
    Changes {
        table: TableRef,
        changes: Vec<RowChange>,
    },
    Undo(Arc<Capture>),
    Import(CsvImport),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reversibility {
    Nothing,
    Ready(Arc<Capture>),
    Refused(NoUndo),
    Restores {
        restored: Arc<Capture>,
        statements: Vec<String>,
        skipped: Vec<Skipped>,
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
    NotARowCount,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunReport {
    pub executions: Vec<Execution>,
    pub impacts: Vec<Impact>,
    pub uncounted: Vec<Uncounted>,
    pub undo: Reversibility,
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
