use raica_domain::{
    Cell, CsvImport, Engine, Error, Refusal, Result, RowChange, TableRef, UndoTable,
    sql::change_statement,
};

use crate::{
    cancellation::Running,
    import,
    link::{Link, Ran},
};

struct Step {
    change: RowChange,
    statement: String,
}

pub(crate) struct Batch {
    engine: Engine,
    steps: Vec<Step>,
    written: Vec<String>,
}

pub(crate) enum Job<'a> {
    Changes(&'a Batch),
    Import(&'a CsvImport),
}

impl Job<'_> {
    pub fn statements(&self) -> u32 {
        match self {
            Job::Changes(batch) => batch.len(),
            Job::Import(_) => 1,
        }
    }

    pub async fn write(
        &self,
        link: &mut dyn Link,
        running: &Running<'_>,
        engine: Engine,
    ) -> Result<u64> {
        match self {
            Job::Changes(batch) => batch
                .write(link, running, None)
                .await
                .map(|written| total(&written.ran)),
            Job::Import(import) => import::write(link, running, engine, import).await,
        }
    }
}

pub(crate) struct Written {
    pub ran: Vec<Ran>,
    pub new_keys: Vec<Option<Vec<String>>>,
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
        Ok(Self {
            engine,
            steps,
            written,
        })
    }

    pub fn len(&self) -> u32 {
        u32::try_from(self.steps.len()).unwrap_or(u32::MAX)
    }

    pub fn changes(&self) -> impl Iterator<Item = &RowChange> {
        self.steps.iter().map(|step| &step.change)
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

    pub async fn write(
        &self,
        link: &mut dyn Link,
        running: &Running<'_>,
        undo: Option<&UndoTable>,
    ) -> Result<Written> {
        let mut ran = Vec::with_capacity(self.steps.len());
        let mut new_keys = Vec::new();
        for Step { change, statement } in &self.steps {
            if running.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let affected = match change {
                RowChange::Insert { values } => {
                    let added = match undo {
                        Some(table) => {
                            let (added, key) = link.insert_row(statement, table, values).await?;
                            new_keys.push(key);
                            added
                        }
                        None => link.run(statement).await?,
                    };
                    if added == 0 && self.engine == Engine::Sqlite {
                        return Err(Error::Conflict(Refusal::SkippedInsert));
                    }
                    added
                }
                RowChange::Update { .. } | RowChange::Delete { .. } => {
                    match link.run(statement).await? {
                        1 => 1,
                        affected => {
                            return Err(Error::Conflict(Refusal::AmbiguousChange(affected)));
                        }
                    }
                }
            };
            ran.push(Ran {
                statement: statement.clone(),
                affected,
            });
        }
        Ok(Written { ran, new_keys })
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
    Ok(Step {
        change: change.clone(),
        statement: change_statement(engine, table, change),
    })
}

fn written_columns(change: &RowChange) -> impl Iterator<Item = &String> {
    let values = match change {
        RowChange::Update { values, .. } | RowChange::Insert { values } => values.as_slice(),
        RowChange::Delete { .. } => &[],
    };
    values.iter().map(|(column, _)| column)
}
