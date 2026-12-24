use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use raica_domain::{
    Capture, Engine, Error, NULL_LITERAL, NoUndo, Refusal, Result, Reversed, Reversibility,
    RowChange, RowEffect, Skip, Skipped, TableRef, UNDO_BYTE_LIMIT, UNDO_ROW_LIMIT, UndoRow,
    UndoTable, ValueForm,
    sql::{
        Effect, WriteTarget, key_condition, qualified_name, quote_identifier, simple_write,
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
    Read(Before),
}

pub(crate) struct Before {
    pub table: UndoTable,
    reversed: Reversed,
    rows: Vec<Old>,
    updated: u64,
    deleted: u64,
    inserted: u64,
}

struct Old {
    row: Row,
    deleted: bool,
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

pub(crate) fn keys_of(table: &UndoTable) -> UndoTable {
    UndoTable {
        columns: table
            .columns
            .iter()
            .filter(|column| column.key)
            .cloned()
            .collect(),
        ..table.clone()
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

async fn refuse_unkeepable(
    link: &mut dyn Link,
    engine: Engine,
    table: &UndoTable,
    rows: &[&Row],
) -> Result<Checked<()>> {
    let size: usize = rows.iter().copied().flatten().map(String::len).sum();
    if size > UNDO_BYTE_LIMIT {
        return Ok(Err(NoUndo::TooLarge));
    }
    let keys: Vec<Row> = rows.iter().map(|row| table.key_of(row)).collect();
    if keys.iter().flatten().any(|key| key == NULL_LITERAL) {
        return Ok(Err(NoUndo::NullKey));
    }
    for batch in keys.chunks(KEYS_PER_QUERY) {
        let condition = matching_any(engine, table, batch);
        if let Some(column) = link.unfaithful_column(table, &condition).await? {
            return Ok(Err(NoUndo::TypedJson(column)));
        }
    }
    Ok(Ok(()))
}

async fn read_old(
    link: &mut dyn Link,
    engine: Engine,
    target: &WriteTarget,
    reversed: Reversed,
    condition: Option<&str>,
    assigned: &[String],
) -> Result<Checked<Before>> {
    let table = match link.undo_table(target, reversed).await? {
        Ok(table) => table,
        Err(refused) => return Ok(Err(refused)),
    };
    if let Some(column) = moves_the_key(engine, &table, assigned) {
        return Ok(Err(NoUndo::KeyChanged(column)));
    }
    let rows = link
        .matching_rows(&table, reversed, condition, UNDO_ROW_LIMIT + 1)
        .await?;
    if rows.is_empty() {
        return Ok(Err(NoUndo::NoRows));
    }
    if rows.len() > UNDO_ROW_LIMIT {
        return Ok(Err(NoUndo::TooManyRows(UNDO_ROW_LIMIT as u64)));
    }
    let kept: Vec<&Row> = rows.iter().collect();
    if let Err(refused) = refuse_unkeepable(link, engine, &table, &kept).await? {
        return Ok(Err(refused));
    }
    let count = rows.len() as u64;
    let deleted = reversed == Reversed::Delete;
    Ok(Ok(Before {
        table,
        reversed,
        rows: rows.into_iter().map(|row| Old { row, deleted }).collect(),
        updated: if deleted { 0 } else { count },
        deleted: if deleted { count } else { 0 },
        inserted: 0,
    }))
}

async fn read_changed(
    link: &mut dyn Link,
    engine: Engine,
    target: &WriteTarget,
    changes: &[&RowChange],
) -> Result<Checked<Before>> {
    let mut conditions = Vec::new();
    let mut deletions = Vec::new();
    let mut assigned = Vec::new();
    for change in changes {
        match change {
            RowChange::Update { key, values } => {
                conditions.push(key_condition(engine, key));
                deletions.push(false);
                assigned.extend(values.iter().map(|(column, _)| column.clone()));
            }
            RowChange::Delete { key } => {
                conditions.push(key_condition(engine, key));
                deletions.push(true);
            }
            RowChange::Insert { .. } => {}
        }
    }
    let deleted = deletions.iter().filter(|deleted| **deleted).count();
    let updated = deletions.len() - deleted;
    let reversed = if deleted > 0 {
        Reversed::Delete
    } else {
        Reversed::Update
    };
    let table = match link.undo_table(target, reversed).await? {
        Ok(table) => table,
        Err(refused) => return Ok(Err(refused)),
    };
    if let Some(column) = moves_the_key(engine, &table, &assigned) {
        return Ok(Err(NoUndo::KeyChanged(column)));
    }
    let found = link.rows_for(&table, reversed, &conditions).await?;
    let Some(found) = found.into_iter().collect::<Option<Vec<Row>>>() else {
        return Ok(Err(NoUndo::Mismatch));
    };
    let kept: Vec<&Row> = found.iter().collect();
    if let Err(refused) = refuse_unkeepable(link, engine, &table, &kept).await? {
        return Ok(Err(refused));
    }
    Ok(Ok(Before {
        table,
        reversed,
        rows: found
            .into_iter()
            .zip(deletions)
            .map(|(row, deleted)| Old { row, deleted })
            .collect(),
        updated: updated as u64,
        deleted: deleted as u64,
        inserted: (changes.len() - updated - deleted) as u64,
    }))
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
    match lease.link()?.refuse_other_charset().await {
        Ok(()) => {}
        Err(Error::Refused(Refusal::SessionSettings)) => {
            return Ok(Prepared::Refused(NoUndo::SessionSettings));
        }
        Err(error) => return Err(error),
    }
    lease.link()?.run(MARK).await?;
    let read = read_old(
        lease.link()?.as_mut(),
        engine,
        &write.target,
        write.reversed,
        write.condition.as_deref(),
        &write.assigned,
    )
    .await;
    Ok(match close_mark(lease, read).await? {
        Ok(before) => Prepared::Read(before),
        Err(refused) => Prepared::Refused(refused),
    })
}

pub(crate) async fn prepare_changes(
    lease: &mut Lease<'_>,
    table: &TableRef,
    changes: &[&RowChange],
) -> Result<Prepared> {
    let engine = lease.core().engine;
    if changes.is_empty() {
        return Ok(Prepared::Nothing);
    }
    if changes.len() > UNDO_ROW_LIMIT {
        return Ok(Prepared::Refused(NoUndo::TooManyRows(
            UNDO_ROW_LIMIT as u64,
        )));
    }
    let target = write_target(table);
    lease.link()?.run(MARK).await?;
    let read = read_changed(lease.link()?.as_mut(), engine, &target, changes).await;
    Ok(match close_mark(lease, read).await? {
        Ok(before) => Prepared::Read(before),
        Err(refused) => Prepared::Refused(refused),
    })
}

fn write_target(table: &TableRef) -> WriteTarget {
    WriteTarget {
        schema: Some(table.schema.clone()).filter(|schema| !schema.is_empty()),
        name: table.name.clone(),
    }
}

async fn read_new(
    link: &mut dyn Link,
    engine: Engine,
    before: Before,
    new_keys: Vec<Row>,
) -> Result<Checked<Capture>> {
    let Before {
        table,
        reversed,
        rows: old,
        ..
    } = before;
    if link
        .undo_table(&write_target(&table.table), reversed)
        .await?
        .as_ref()
        != Ok(&table)
    {
        return Ok(Err(NoUndo::TableChanged));
    }
    let old_keys: Vec<Row> = old.iter().map(|old| table.key_of(&old.row)).collect();
    let taken_again: HashSet<&Row> = new_keys.iter().collect();
    let replaced: HashSet<&Row> = old_keys.iter().collect();
    let added: Vec<Row> = new_keys
        .iter()
        .filter(|key| !replaced.contains(key))
        .cloned()
        .collect();
    let keys: Vec<Row> = old_keys.iter().chain(&added).cloned().collect();
    link.enter_exact().await?;
    let found = rows_by_key(link, engine, &table, &keys, false).await;
    let left = link.leave_exact().await;
    let mut found = found?;
    left?;
    let mut rows = Vec::with_capacity(keys.len());
    for (key, old) in old_keys.iter().zip(old) {
        let after = found.remove(key);
        if after.is_some() != (!old.deleted || taken_again.contains(key)) {
            return Ok(Err(NoUndo::Mismatch));
        }
        if after.as_ref() != Some(&old.row) {
            rows.push(UndoRow {
                before: Some(old.row),
                after,
            });
        }
    }
    for key in &added {
        let Some(after) = found.remove(key) else {
            return Ok(Err(NoUndo::Mismatch));
        };
        rows.push(UndoRow {
            before: None,
            after: Some(after),
        });
    }
    if rows.is_empty() {
        return Ok(Err(NoUndo::Unchanged));
    }
    let kept: usize = rows.iter().flat_map(UndoRow::either).map(String::len).sum();
    if kept > UNDO_BYTE_LIMIT {
        return Ok(Err(NoUndo::TooLarge));
    }
    Ok(Ok(Capture {
        reversed,
        target: table,
        rows,
    }))
}

fn wrote_exactly(counted: &Counted, inserted: u64, updated: u64, deleted: u64) -> Checked<()> {
    if !counted.uncounted.is_empty() {
        return Err(NoUndo::Uncounted);
    }
    let one_table = counted
        .impacts
        .windows(2)
        .all(|pair| pair[0].table == pair[1].table);
    let expected = [
        (RowEffect::Inserted, inserted),
        (RowEffect::Updated, updated),
        (RowEffect::Deleted, deleted),
        (RowEffect::Touched, 0),
    ];
    let matching = expected.iter().all(|(effect, rows)| {
        let found: u64 = counted
            .impacts
            .iter()
            .filter(|impact| impact.effect == *effect)
            .map(|impact| impact.rows)
            .sum();
        found == *rows
    });
    if one_table && matching {
        Ok(())
    } else {
        Err(NoUndo::SideEffects)
    }
}

pub(crate) async fn conclude(
    lease: &mut Lease<'_>,
    prepared: Prepared,
    affected: u64,
    new_keys: Vec<Option<Row>>,
    counted: &Counted,
) -> Result<Reversibility> {
    let engine = lease.core().engine;
    let before = match prepared {
        Prepared::Nothing => return Ok(Reversibility::Nothing),
        Prepared::Refused(refused) => return Ok(Reversibility::Refused(refused)),
        Prepared::Read(before) => before,
    };
    let Some(new_keys) = new_keys.into_iter().collect::<Option<Vec<Row>>>() else {
        return Ok(Reversibility::Refused(NoUndo::NewKey));
    };
    if new_keys.iter().flatten().any(|key| key == NULL_LITERAL) {
        return Ok(Reversibility::Refused(NoUndo::NullKey));
    }
    if affected != before.updated + before.deleted + before.inserted
        || new_keys.len() as u64 != before.inserted
    {
        return Ok(Reversibility::Refused(NoUndo::Mismatch));
    }
    if let Err(refused) = wrote_exactly(counted, before.inserted, before.updated, before.deleted) {
        return Ok(Reversibility::Refused(refused));
    }
    lease.link()?.run(MARK).await?;
    let read = read_new(lease.link()?.as_mut(), engine, before, new_keys).await;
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
    let target = write_target(&recorded.table);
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
    let key = matching_key(engine, table, &table.key_of(row.either()));
    match (&row.before, &row.after) {
        (None, _) => format!("DELETE FROM {name} WHERE {key}"),
        (Some(before), None) => format!(
            "INSERT INTO {name} ({}) VALUES ({})",
            columns.collect::<Vec<_>>().join(", "),
            before.join(", ")
        ),
        (Some(before), Some(after)) => {
            let assignments = columns
                .zip(&table.columns)
                .zip(before.iter().zip(after))
                .filter_map(|((name, column), (before, after))| {
                    match (column.key, before == after) {
                        (false, false) => Some(format!("{name} = {before}")),
                        (false, true) if engine == Engine::Mysql => {
                            Some(format!("{name} = {name}"))
                        }
                        _ => None,
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("UPDATE {name} SET {assignments} WHERE {key}")
        }
    }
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
        .map(|row| table.key_of(row.either()))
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
                key: table.label_of(row.either()),
                why,
            }),
            None => rows.push(row.clone()),
        }
    }
    let mut ran = Vec::new();
    for statement in rows
        .iter()
        .rev()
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
    let restored: Vec<Row> = rows.iter().map(|row| table.key_of(row.either())).collect();
    let read_back = rows_by_key(link, engine, table, &restored, false).await?;
    for (key, row) in restored.iter().zip(&rows) {
        if read_back.get(key) != row.before.as_ref() {
            return Err(not_possible(NoUndo::ReadBack(table.label_of(row.either()))));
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

pub(crate) fn wrote_only_these(counted: &Counted, restored: &Capture) -> Result<()> {
    let of = |effect: RowEffect| {
        let rows = restored.rows.iter().filter(|row| row.effect() == effect);
        rows.count() as u64
    };
    wrote_exactly(
        counted,
        of(RowEffect::Deleted),
        of(RowEffect::Updated),
        of(RowEffect::Inserted),
    )
    .map_err(not_possible)
}
