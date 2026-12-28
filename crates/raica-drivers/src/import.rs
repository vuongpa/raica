use raica_domain::{
    Cell, CsvFault, CsvImport, Dialect, Error, ImportRow, Refusal, Result,
    sql::{insert_head, insert_rows},
};

use crate::{cancellation::Running, link::Link};

const BATCH_ROWS: usize = 500;
const BATCH_BYTES: usize = 1024 * 1024;
const MARK: &str = "SAVEPOINT raica_import";
const KEEP: &str = "RELEASE SAVEPOINT raica_import";
const DISCARD: &str = "ROLLBACK TO SAVEPOINT raica_import";

pub(crate) fn head(dialect: Dialect, import: &CsvImport) -> String {
    let columns: Vec<&str> = import
        .columns
        .iter()
        .map(|column| column.name.as_str())
        .collect();
    insert_head(dialect, &import.table, &columns)
}

pub(crate) async fn admit(link: &mut dyn Link, import: &CsvImport) -> Result<()> {
    link.refuse_other_charset().await?;
    let unwritable = link.unwritable_columns(&import.table).await?;
    match import
        .columns
        .iter()
        .find(|column| unwritable.contains(&column.name))
    {
        Some(column) => Err(Error::Refused(Refusal::BitColumn(column.name.clone()))),
        None => Ok(()),
    }
}

pub(crate) async fn write(
    link: &mut dyn Link,
    running: &Running<'_>,
    dialect: Dialect,
    import: &CsvImport,
) -> Result<u64> {
    match dialect {
        Dialect::Postgres | Dialect::Mysql => running.resume(),
        Dialect::Sqlite | Dialect::Oracle | Dialect::Mongo | Dialect::Redis => {}
    }
    link.begin_import().await?;
    let written = write_batches(link, running, dialect, import).await;
    running.pause();
    let mut ended = link.end_import().await;
    if ended.is_err() {
        ended = link.end_import().await;
    }
    let total = written?;
    ended?;
    Ok(total)
}

async fn write_batches(
    link: &mut dyn Link,
    running: &Running<'_>,
    dialect: Dialect,
    import: &CsvImport,
) -> Result<u64> {
    let head = head(dialect, import);
    let refuses_nul = match dialect {
        Dialect::Postgres => true,
        Dialect::Mysql | Dialect::Sqlite | Dialect::Oracle | Dialect::Mongo | Dialect::Redis => {
            false
        }
    };
    let mut batch = Vec::with_capacity(BATCH_ROWS);
    let mut bytes = 0;
    let mut total = 0;
    let mut rows = import.rows()?.peekable();
    while let Some(row) = rows.next() {
        let row = row?;
        for cell in &row.cells {
            if let Cell::Text(value) = cell {
                if refuses_nul && value.contains('\0') {
                    return Err(Error::Refused(Refusal::CsvLine {
                        line: row.line,
                        fault: CsvFault::NulCharacter,
                    }));
                }
                bytes += value.len();
            }
        }
        batch.push(row);
        if batch.len() == BATCH_ROWS || bytes >= BATCH_BYTES || rows.peek().is_none() {
            total += insert(link, running, dialect, &head, &batch).await?;
            import.done.add(batch.len() as u64);
            batch.clear();
            bytes = 0;
        }
    }
    if running.is_cancelled() {
        return Err(Error::Cancelled);
    }
    Ok(total)
}

async fn insert(
    link: &mut dyn Link,
    running: &Running<'_>,
    dialect: Dialect,
    head: &str,
    batch: &[ImportRow],
) -> Result<u64> {
    if running.is_cancelled() {
        return Err(Error::Cancelled);
    }
    link.run(MARK).await?;
    let together = insert_rows(dialect, head, batch.iter().map(|row| row.cells.as_slice()));
    let error = match link.run(&together).await {
        Ok(affected) => {
            link.run(KEEP).await?;
            return Ok(affected);
        }
        Err(error) => error,
    };
    if error.lost_connection() || link.run(DISCARD).await.is_err() {
        return Err(error);
    }
    for row in batch {
        if running.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let alone = insert_rows(dialect, head, std::iter::once(row.cells.as_slice()));
        if let Err(refused) = link.run(&alone).await {
            return Err(match refused.lost_connection() {
                true => refused,
                false => Error::Refused(Refusal::ImportRow {
                    line: row.line,
                    message: refused.to_string(),
                }),
            });
        }
    }
    Err(error)
}
