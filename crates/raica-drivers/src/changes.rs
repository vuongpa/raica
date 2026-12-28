use raica_domain::{
    Cell, ColumnValues, CsvImport, Dialect, Error, Refusal, Result, RowChange, TableRef, UndoTable,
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
    dialect: Dialect,
    steps: Vec<Step>,
    written: Vec<String>,
    keys: Vec<ColumnValues>,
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
        dialect: Dialect,
    ) -> Result<u64> {
        match self {
            Job::Changes(batch) => batch
                .write(link, running, None)
                .await
                .map(|written| total(&written.ran)),
            Job::Import(import) => import::write(link, running, dialect, import).await,
        }
    }
}

pub(crate) struct Written {
    pub ran: Vec<Ran>,
    pub new_keys: Vec<Option<Vec<String>>>,
}

impl Batch {
    pub fn plan(dialect: Dialect, table: &TableRef, changes: &[RowChange]) -> Result<Self> {
        let steps = changes
            .iter()
            .filter(
                |change| !matches!(change, RowChange::Update { values, .. } if values.is_empty()),
            )
            .map(|change| step(dialect, table, change))
            .collect::<Result<_>>()?;
        let written = changes.iter().flat_map(written_columns).cloned().collect();
        let keys = changes.iter().filter_map(key_of).cloned().collect();
        Ok(Self {
            dialect,
            steps,
            written,
            keys,
        })
    }

    pub fn len(&self) -> u32 {
        u32::try_from(self.steps.len()).unwrap_or(u32::MAX)
    }

    pub fn changes(&self) -> impl Iterator<Item = &RowChange> {
        self.steps.iter().map(|step| &step.change)
    }

    pub async fn admit(
        &self,
        link: &mut dyn Link,
        table: &TableRef,
        loaded: Option<Option<String>>,
    ) -> Result<()> {
        link.refuse_other_charset().await?;
        let unwritable = link.unwritable_columns(table).await?;
        if let Some(column) = self
            .written
            .iter()
            .find(|column| unwritable.contains(column))
        {
            return Err(Error::Refused(Refusal::BitColumn(column.clone())));
        }
        let known = loaded.is_some();
        if let Some(loaded) = loaded
            && !self.keys.is_empty()
            && loaded != Some(link.key_settings().await?)
        {
            return Err(Error::Refused(Refusal::SessionSettings));
        }
        link.refuse_inexact_keys(table, &self.keys, known).await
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
                    let skips_quietly = match self.dialect {
                        Dialect::Sqlite => true,
                        Dialect::Postgres
                        | Dialect::Mysql
                        | Dialect::Oracle
                        | Dialect::Mongo
                        | Dialect::Redis => false,
                    };
                    if added == 0 && skips_quietly {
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

fn step(dialect: Dialect, table: &TableRef, change: &RowChange) -> Result<Step> {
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
    for (column, cell) in key_of(change).into_iter().flatten() {
        if cell
            .as_text()
            .is_some_and(|text| text.contains(char::REPLACEMENT_CHARACTER))
        {
            return Err(Error::Refused(Refusal::InexactKey(column.clone())));
        }
    }
    Ok(Step {
        change: change.clone(),
        statement: change_statement(dialect, table, change),
    })
}

fn key_of(change: &RowChange) -> Option<&ColumnValues> {
    match change {
        RowChange::Update { key, .. } | RowChange::Delete { key } => Some(key),
        RowChange::Insert { .. } => None,
    }
}

fn written_columns(change: &RowChange) -> impl Iterator<Item = &String> {
    let values = match change {
        RowChange::Update { values, .. } | RowChange::Insert { values } => values.as_slice(),
        RowChange::Delete { .. } => &[],
    };
    values.iter().map(|(column, _)| column)
}
