use std::{collections::HashMap, sync::Arc};

use raica_domain::{
    Capture, Engine, Error, NULL_LITERAL, NoUndo, Refusal, Result, Reversed, Reversibility,
    RowEffect, Skip, Skipped, UNDO_BYTE_LIMIT, UNDO_ROW_LIMIT, UndoRow, UndoTable, ValueForm,
    sql::{
        Effect, SimpleWrite, WriteTarget, qualified_name, quote_identifier, simple_write,
        text_literal,
    },
};

use crate::{
    cancellation::Running,
    lease::{Lease, Part},
    link::{Counted, Link, LinkTransaction, Ran},
};

const MARK: &str = "SAVEPOINT raica_undo";
const KEEP: &str = "RELEASE SAVEPOINT raica_undo";
const DISCARD: &str = "ROLLBACK TO SAVEPOINT raica_undo";
const KEYS_PER_QUERY: usize = 100;
const ROWID_NAMES: [&str; 3] = ["rowid", "_rowid_", "oid"];

type Checked<T> = std::result::Result<T, NoUndo>;
type Row = Vec<String>;

pub(crate) enum Prepared {
    Nothing,
    Refused(NoUndo),
    Read {
        table: UndoTable,
        write: SimpleWrite,
        before: Vec<Row>,
    },
}

pub(crate) struct Restoration {
    pub ran: Vec<Ran>,
    pub capture: Capture,
    pub skipped: Vec<Skipped>,
}

pub(crate) fn literal(engine: Engine, form: &ValueForm, value: Option<String>) -> String {
    match (value, form) {
        (None, _) => NULL_LITERAL.to_string(),
        (Some(value), ValueForm::Text) => text_literal(engine, &value),
        (Some(value), ValueForm::Hex(introducer)) => {
            let pad = if value.len() % 2 == 1 { "0" } else { "" };
            format!("{introducer}X'{pad}{value}'")
        }
        (Some(value), ValueForm::Instant) => format!("FROM_UNIXTIME({value})"),
        (Some(value), ValueForm::Literal) => value,
    }
}

pub(crate) fn selection(engine: Engine, table: &UndoTable) -> String {
    let columns = table
        .columns
        .iter()
        .map(|column| {
            let name = quote_identifier(engine, &column.name);
            match column.form {
                ValueForm::Hex(_) => format!("HEX({name})"),
                ValueForm::Instant => format!("UNIX_TIMESTAMP({name})"),
                ValueForm::Text | ValueForm::Literal => name,
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "SELECT {columns} FROM {}",
        qualified_name(engine, &table.table)
    )
}

fn matching_key(engine: Engine, table: &UndoTable, key: &[String]) -> String {
    let terms = table
        .columns
        .iter()
        .filter(|column| column.key)
        .zip(key)
        .map(|(column, value)| format!("{} = {value}", quote_identifier(engine, &column.name)))
        .collect::<Vec<_>>()
        .join(" AND ");
    format!("({terms})")
}

async fn rows_by_key(
    link: &mut dyn Link,
    engine: Engine,
    table: &UndoTable,
    keys: &[Row],
    lock: bool,
) -> Result<HashMap<Row, Row>> {
    let selection = selection(engine, table);
    let suffix = if lock && engine != Engine::Sqlite {
        " FOR UPDATE"
    } else {
        ""
    };
    let mut found = HashMap::new();
    let mut spelled_differently = false;
    for batch in keys.chunks(KEYS_PER_QUERY) {
        let condition = matching_any(engine, table, batch);
        let sql = format!("{selection} WHERE {condition}{suffix}");
        for row in link.exact_rows(&sql, &table.columns).await? {
            let key = table.key_of(&row);
            if batch.contains(&key) {
                found.insert(key, row);
            } else {
                spelled_differently = true;
            }
        }
    }
    if spelled_differently {
        for key in keys {
            if found.contains_key(key) {
                continue;
            }
            let condition = matching_key(engine, table, key);
            let sql = format!("{selection} WHERE {condition}{suffix}");
            if let Some(row) = link.exact_rows(&sql, &table.columns).await?.pop() {
                found.insert(key.clone(), row);
            }
        }
    }
    Ok(found)
}

fn matching_any(engine: Engine, table: &UndoTable, keys: &[Row]) -> String {
    keys.iter()
        .map(|key| matching_key(engine, table, key))
        .collect::<Vec<_>>()
        .join(" OR ")
}

fn moves_the_key(engine: Engine, table: &UndoTable, assigned: &[String]) -> Option<String> {
    let same = |left: &str, right: &str| match engine {
        Engine::Postgres => left == right,
        Engine::Mysql | Engine::Sqlite => left.to_lowercase() == right.to_lowercase(),
    };
    assigned
        .iter()
        .find(|name| {
            let named = table.columns.iter().find(|column| same(name, &column.name));
            match named {
                Some(column) => column.key,
                None => engine == Engine::Sqlite && ROWID_NAMES.iter().any(|id| same(name, id)),
            }
        })
        .cloned()
}

async fn read_old(
    link: &mut dyn Link,
    engine: Engine,
    write: &SimpleWrite,
) -> Result<Checked<(UndoTable, Vec<Row>)>> {
    let table = match link.undo_table(&write.target, write.reversed).await? {
        Ok(table) => table,
        Err(refused) => return Ok(Err(refused)),
    };
    if let Some(column) = moves_the_key(engine, &table, &write.assigned) {
        return Ok(Err(NoUndo::KeyChanged(column)));
    }
    let before = link
        .matching_rows(
            &table,
            write.reversed,
            write.condition.as_deref(),
            UNDO_ROW_LIMIT + 1,
        )
        .await?;
    let size: usize = before.iter().flatten().map(String::len).sum();
    let refused = if before.is_empty() {
        Some(NoUndo::NoRows)
    } else if before.len() > UNDO_ROW_LIMIT {
        Some(NoUndo::TooManyRows(UNDO_ROW_LIMIT as u64))
    } else if size > UNDO_BYTE_LIMIT {
        Some(NoUndo::TooLarge)
    } else if before
        .iter()
        .any(|row| table.key_of(row).iter().any(|key| key == NULL_LITERAL))
    {
        Some(NoUndo::NullKey)
    } else {
        None
    };
    if let Some(refused) = refused {
        return Ok(Err(refused));
    }
    let keys: Vec<Row> = before.iter().map(|row| table.key_of(row)).collect();
    for batch in keys.chunks(KEYS_PER_QUERY) {
        let condition = matching_any(engine, &table, batch);
        if let Some(column) = link.unfaithful_column(&table, &condition).await? {
            return Ok(Err(NoUndo::TypedJson(column)));
        }
    }
    Ok(Ok((table, before)))
}

async fn close_mark<T>(lease: &mut Lease<'_>, result: Result<Checked<T>>) -> Result<Checked<T>> {
    let close = if matches!(result, Ok(Ok(_))) {
        KEEP
    } else {
        DISCARD
    };
    let closed = lease.link()?.run(close).await;
    if lease.running().is_cancelled() {
        return Err(Error::Cancelled);
    }
    if (closed.is_err() || result.is_err())
        && lease.observe(LinkTransaction::Active, false).await != Some(LinkTransaction::Active)
    {
        return Err(Error::Refused(Refusal::TransactionEnded));
    }
    Ok(result.unwrap_or_else(|error| Err(NoUndo::Unreadable(error.to_string()))))
}

pub(crate) async fn prepare(lease: &mut Lease<'_>, scripts: &[Vec<Part>]) -> Result<Prepared> {
    let engine = lease.core().engine;
    let parts: Vec<&Part> = scripts.iter().flatten().collect();
    if parts.iter().all(|part| part.effect == Effect::Read) {
        return Ok(Prepared::Nothing);
    }
    let [part] = parts.as_slice() else {
        return Ok(Prepared::Refused(NoUndo::Script));
    };
    let write = match simple_write(&part.text, engine) {
        Ok(write) => write,
        Err(refused) => return Ok(Prepared::Refused(refused)),
    };
    lease.link()?.run(MARK).await?;
    let read = read_old(lease.link()?.as_mut(), engine, &write).await;
    Ok(match close_mark(lease, read).await? {
        Ok((table, before)) => Prepared::Read {
            table,
            write,
            before,
        },
        Err(refused) => Prepared::Refused(refused),
    })
}

async fn read_new(
    link: &mut dyn Link,
    engine: Engine,
    table: UndoTable,
    write: &SimpleWrite,
    before: Vec<Row>,
) -> Result<Checked<Capture>> {
    if link
        .undo_table(&write.target, write.reversed)
        .await?
        .as_ref()
        != Ok(&table)
    {
        return Ok(Err(NoUndo::TableChanged));
    }
    let keys: Vec<Row> = before.iter().map(|row| table.key_of(row)).collect();
    link.enter_exact().await?;
    let found = rows_by_key(link, engine, &table, &keys, false).await;
    let left = link.leave_exact().await;
    let mut found = found?;
    left?;
    let mut rows = Vec::with_capacity(before.len());
    for (key, before) in keys.iter().zip(before) {
        let after = found.remove(key);
        if after.is_some() != (write.reversed == Reversed::Update) {
            return Ok(Err(NoUndo::Mismatch));
        }
        if after.as_ref() != Some(&before) {
            rows.push(UndoRow { before, after });
        }
    }
    if rows.is_empty() {
        return Ok(Err(NoUndo::Unchanged));
    }
    Ok(Ok(Capture {
        reversed: write.reversed,
        target: table,
        rows,
    }))
}

pub(crate) async fn conclude(
    lease: &mut Lease<'_>,
    prepared: Prepared,
    affected: u64,
    counted: &Counted,
) -> Result<Reversibility> {
    let engine = lease.core().engine;
    let (table, write, before) = match prepared {
        Prepared::Nothing => return Ok(Reversibility::Nothing),
        Prepared::Refused(refused) => return Ok(Reversibility::Refused(refused)),
        Prepared::Read {
            table,
            write,
            before,
        } => (table, write, before),
    };
    if affected != before.len() as u64 {
        return Ok(Reversibility::Refused(NoUndo::Mismatch));
    }
    if !counted.uncounted.is_empty() {
        return Ok(Reversibility::Refused(NoUndo::Uncounted));
    }
    let expected = match write.reversed {
        Reversed::Update => RowEffect::Updated,
        Reversed::Delete => RowEffect::Deleted,
    };
    let only_the_target = matches!(
        counted.impacts.as_slice(),
        [impact] if impact.effect == expected && impact.rows == affected
    );
    if !only_the_target {
        return Ok(Reversibility::Refused(NoUndo::SideEffects));
    }
    lease.link()?.run(MARK).await?;
    let read = read_new(lease.link()?.as_mut(), engine, table, &write, before).await;
    Ok(match close_mark(lease, read).await? {
        Ok(capture) => Reversibility::Ready(Arc::new(capture)),
        Err(refused) => Reversibility::Refused(refused),
    })
}

fn not_possible(reason: NoUndo) -> Error {
    Error::Refused(Refusal::Undo(reason))
}

async fn unchanged_table(link: &mut dyn Link, capture: &Capture) -> Result<()> {
    let recorded = &capture.target;
    let target = WriteTarget {
        schema: Some(recorded.table.schema.clone()),
        name: recorded.table.name.clone(),
    };
    match link.undo_table(&target, capture.reversed).await? {
        Ok(now) if now.origin != recorded.origin => Err(not_possible(NoUndo::OtherServer)),
        Ok(now) if now != *recorded => Err(not_possible(NoUndo::TableChanged)),
        Ok(_) => Ok(()),
        Err(refused) => Err(not_possible(refused)),
    }
}

fn restoring_statement(engine: Engine, table: &UndoTable, row: &UndoRow) -> String {
    let name = qualified_name(engine, &table.table);
    let columns = table
        .columns
        .iter()
        .map(|column| quote_identifier(engine, &column.name));
    let Some(after) = &row.after else {
        return format!(
            "INSERT INTO {name} ({}) VALUES ({})",
            columns.collect::<Vec<_>>().join(", "),
            row.before.join(", ")
        );
    };
    let assignments = columns
        .zip(&table.columns)
        .zip(row.before.iter().zip(after))
        .filter_map(
            |((name, column), (before, after))| match (column.key, before == after) {
                (false, false) => Some(format!("{name} = {before}")),
                (false, true) if engine == Engine::Mysql => Some(format!("{name} = {name}")),
                _ => None,
            },
        )
        .collect::<Vec<_>>()
        .join(", ");
    let key = matching_key(engine, table, &table.key_of(&row.before));
    format!("UPDATE {name} SET {assignments} WHERE {key}")
}

pub(crate) async fn restore(
    link: &mut dyn Link,
    running: &Running<'_>,
    engine: Engine,
    capture: &Capture,
) -> Result<Restoration> {
    let table = &capture.target;
    link.enter_exact().await?;
    unchanged_table(link, capture).await?;
    let keys: Vec<Row> = capture
        .rows
        .iter()
        .map(|row| table.key_of(&row.before))
        .collect();
    let current = rows_by_key(link, engine, table, &keys, true).await?;
    let mut rows = Vec::new();
    let mut skipped = Vec::new();
    for (key, row) in keys.iter().zip(&capture.rows) {
        let why = match (&row.after, current.get(key)) {
            (Some(written), Some(now)) if written == now => None,
            (Some(_), Some(_)) => Some(Skip::Changed),
            (Some(_), None) => Some(Skip::Gone),
            (None, Some(_)) => Some(Skip::Present),
            (None, None) => None,
        };
        match why {
            Some(why) => skipped.push(Skipped {
                key: table.label_of(&row.before),
                why,
            }),
            None => rows.push(row.clone()),
        }
    }
    let mut ran = Vec::new();
    for statement in rows
        .iter()
        .map(|row| restoring_statement(engine, table, row))
    {
        if running.is_cancelled() {
            return Err(Error::Cancelled);
        }
        match link.run(&statement).await? {
            1 => ran.push(Ran {
                statement,
                affected: 1,
            }),
            affected => return Err(Error::Conflict(Refusal::AmbiguousChange(affected))),
        }
    }
    let restored: Vec<Row> = rows.iter().map(|row| table.key_of(&row.before)).collect();
    let read_back = rows_by_key(link, engine, table, &restored, false).await?;
    for (key, row) in restored.iter().zip(&rows) {
        if read_back.get(key) != Some(&row.before) {
            return Err(not_possible(NoUndo::ReadBack(table.label_of(&row.before))));
        }
    }
    unchanged_table(link, capture).await?;
    Ok(Restoration {
        ran,
        capture: Capture {
            reversed: capture.reversed,
            target: table.clone(),
            rows,
        },
        skipped,
    })
}

pub(crate) fn wrote_only_these(counted: &Counted, statements: usize) -> Result<()> {
    let rows: u64 = counted.impacts.iter().map(|impact| impact.rows).sum();
    if !counted.uncounted.is_empty() {
        Err(not_possible(NoUndo::Uncounted))
    } else if rows != statements as u64 || counted.impacts.len() > 1 {
        Err(not_possible(NoUndo::SideEffects))
    } else {
        Ok(())
    }
}
