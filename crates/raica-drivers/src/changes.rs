use raica_domain::{
    Cell, Engine, Error, Refusal, Result, RowChange, TableRef, sql::change_statement,
};

use crate::{
    cancellation::Running,
    link::{Link, Ran},
};

enum Step {
    Insert(String),
    SingleRow(String),
}

pub(crate) struct Batch {
    steps: Vec<Step>,
    written: Vec<String>,
}

impl Batch {
    pub fn plan(engine: Engine, table: &TableRef, changes: &[RowChange]) -> Result<Self> {
        let steps = changes
            .iter()
            .filter(
                |change| !matches!(change, RowChange::Update { values, .. } if values.is_empty()),
            )
            .map(|change| step(engine, table, change))
            .collect::<Result<_>>()?;
        let written = changes.iter().flat_map(written_columns).cloned().collect();
        Ok(Self { steps, written })
    }

    pub fn len(&self) -> u32 {
        u32::try_from(self.steps.len()).unwrap_or(u32::MAX)
    }

    pub fn refuse_unwritable(&self, unwritable: &[String]) -> Result<()> {
        match self
            .written
            .iter()
            .find(|column| unwritable.contains(column))
        {
            Some(column) => Err(Error::Refused(Refusal::BitColumn(column.clone()))),
            None => Ok(()),
        }
    }

    pub async fn write(&self, link: &mut dyn Link, running: &Running<'_>) -> Result<Vec<Ran>> {
        let mut ran = Vec::with_capacity(self.steps.len());
        for step in &self.steps {
            if running.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let (statement, affected) = match step {
                Step::Insert(statement) => (statement, link.run(statement).await?),
                Step::SingleRow(statement) => match link.run(statement).await? {
                    1 => (statement, 1),
                    affected => {
                        return Err(Error::Conflict(Refusal::AmbiguousChange(affected)));
                    }
                },
            };
            ran.push(Ran {
                statement: statement.clone(),
                affected,
            });
        }
        Ok(ran)
    }
}

pub(crate) fn total(ran: &[Ran]) -> u64 {
    ran.iter().map(|ran| ran.affected).sum()
}

fn step(engine: Engine, table: &TableRef, change: &RowChange) -> Result<Step> {
    let cells = match change {
        RowChange::Update { key, values } => key.iter().chain(values),
        RowChange::Insert { values } => values.iter().chain(&[]),
        RowChange::Delete { key } => key.iter().chain(&[]),
    };
    for (column, cell) in cells {
        if matches!(cell, Cell::Binary(_)) {
            return Err(Error::Refused(Refusal::BinaryColumn(column.clone())));
        }
    }
    let statement = change_statement(engine, table, change);
    Ok(match change {
        RowChange::Insert { .. } => Step::Insert(statement),
        RowChange::Update { .. } | RowChange::Delete { .. } => Step::SingleRow(statement),
    })
}

fn written_columns(change: &RowChange) -> impl Iterator<Item = &String> {
    let values = match change {
        RowChange::Update { values, .. } | RowChange::Insert { values } => values.as_slice(),
        RowChange::Delete { .. } => &[],
    };
    values.iter().map(|(column, _)| column)
}
