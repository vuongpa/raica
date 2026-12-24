use std::os::unix::fs::MetadataExt;

use raica_domain::{
    Dialect, NoUndo, Reversed, TableRef, UndoColumn, UndoTable, ValueForm,
    sql::{WriteTarget, quote_identifier, replaces_on_conflict, text_literal},
};
use rusqlite::{Connection, OptionalExtension, Result, params, types::ValueRef};

const ROWID_NAMES: [&str; 3] = ["rowid", "_rowid_", "oid"];

fn holds(connection: &Connection, sql: &str, parameters: [&str; 2]) -> Result<bool> {
    Ok(connection
        .query_row(sql, parameters, |_| Ok(()))
        .optional()?
        .is_some())
}

fn first_name(connection: &Connection, sql: &str, name: &str) -> Result<Option<String>> {
    connection
        .query_row(sql, [name], |row| row.get(0))
        .optional()
}

fn refusal(connection: &Connection, table: &TableRef) -> Result<Option<NoUndo>> {
    let schema = quote_identifier(Dialect::Sqlite, &table.schema);
    let definition: Option<String> = first_name(
        connection,
        &format!("SELECT sql FROM {schema}.sqlite_schema WHERE type = 'table' AND name = ?1"),
        &table.name,
    )?;
    if definition.is_none_or(|definition| replaces_on_conflict(&definition)) {
        return Ok(Some(NoUndo::Replacing));
    }
    let trigger = first_name(
        connection,
        &format!(
            "SELECT name FROM {schema}.sqlite_schema \
             WHERE type = 'trigger' AND tbl_name = ?1 COLLATE NOCASE \
             UNION ALL SELECT name FROM temp.sqlite_schema \
             WHERE type = 'trigger' AND tbl_name = ?1 COLLATE NOCASE \
             AND name NOT LIKE 'raica\\_tally\\_%' ESCAPE '\\' LIMIT 1"
        ),
        &table.name,
    )?;
    if let Some(trigger) = trigger {
        return Ok(Some(NoUndo::Trigger(trigger)));
    }
    let rewriting = "(f.on_update NOT IN ('NO ACTION', 'RESTRICT') \
                     OR f.on_delete NOT IN ('NO ACTION', 'RESTRICT'))";
    let outgoing =
        format!("SELECT 1 FROM pragma_foreign_key_list(?1, ?2) f WHERE {rewriting} LIMIT 1");
    let incoming = format!(
        "SELECT 1 FROM {schema}.sqlite_schema m, pragma_foreign_key_list(m.name, ?2) f \
         WHERE m.type = 'table' AND f.\"table\" = ?1 COLLATE NOCASE AND {rewriting} LIMIT 1"
    );
    for sql in [outgoing, incoming] {
        if holds(connection, &sql, [&table.name, &table.schema])? {
            return Ok(Some(NoUndo::Cascade(table.name.clone())));
        }
    }
    Ok(None)
}

fn origin(connection: &Connection, schema: &str) -> Result<Option<Vec<String>>> {
    let file: Option<String> = first_name(
        connection,
        "SELECT file FROM pragma_database_list WHERE name = ?1",
        schema,
    )?;
    Ok(file.and_then(|file| {
        let metadata = std::fs::metadata(&file).ok()?;
        Some(vec![
            file,
            metadata.dev().to_string(),
            metadata.ino().to_string(),
        ])
    }))
}

pub(super) fn table(
    connection: &Connection,
    target: &WriteTarget,
    reversed: Reversed,
) -> Result<std::result::Result<UndoTable, NoUndo>> {
    let found: Option<(String, String, String, bool)> = connection
        .query_row(
            "SELECT t.schema, t.name, t.type, t.wr FROM pragma_table_list t \
             JOIN pragma_database_list d ON d.name = t.schema \
             WHERE t.name = ?1 COLLATE NOCASE AND (?2 IS NULL OR t.schema = ?2 COLLATE NOCASE) \
             ORDER BY CASE t.schema WHEN 'temp' THEN 0 WHEN 'main' THEN 1 ELSE 2 + d.seq END \
             LIMIT 1",
            params![target.name, target.schema],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let Some((schema, name, kind, without_rowid)) = found else {
        return Ok(Err(NoUndo::Missing));
    };
    if schema == "temp" {
        return Ok(Err(NoUndo::Temporary));
    }
    if kind != "table" || name.to_ascii_lowercase().starts_with("sqlite_") {
        return Ok(Err(NoUndo::NotATable));
    }
    let table = TableRef { schema, name };
    if let Some(refused) = refusal(connection, &table)? {
        return Ok(Err(refused));
    }
    let listed: Vec<(String, String, i64, i64)> = connection
        .prepare("SELECT name, type, pk, hidden FROM pragma_table_xinfo(?1, ?2) ORDER BY cid")?
        .query_map([&table.name, &table.schema], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<Result<_>>()?;
    let mut columns = Vec::new();
    for (name, type_name, primary, hidden) in listed {
        if hidden != 0 {
            return Ok(Err(NoUndo::Generated(name)));
        }
        columns.push(UndoColumn {
            name,
            type_name,
            key: primary > 0,
            form: ValueForm::Literal,
        });
    }
    if !columns.iter().any(|column| column.key) {
        return Ok(Err(NoUndo::NoPrimaryKey));
    }
    let keyed_apart = holds(
        connection,
        "SELECT 1 FROM pragma_index_list(?1, ?2) WHERE origin = 'pk'",
        [&table.name, &table.schema],
    )?;
    if reversed == Reversed::Delete && !without_rowid && keyed_apart {
        let free = ROWID_NAMES.iter().find(|hidden| {
            !columns
                .iter()
                .any(|column| column.name.eq_ignore_ascii_case(hidden))
        });
        let Some(rowid) = free else {
            return Ok(Err(NoUndo::NotATable));
        };
        columns.push(UndoColumn {
            name: rowid.to_string(),
            type_name: "INTEGER".into(),
            key: false,
            form: ValueForm::Literal,
        });
    }
    let Some(origin) = origin(connection, &table.schema)? else {
        return Ok(Err(NoUndo::OtherServer));
    };
    Ok(Ok(UndoTable {
        table,
        columns,
        origin,
    }))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn literal(value: ValueRef<'_>) -> String {
    match value {
        ValueRef::Null => "NULL".to_string(),
        ValueRef::Integer(number) => number.to_string(),
        ValueRef::Real(number) if number.is_infinite() => {
            let sign = if number < 0.0 { "-" } else { "" };
            format!("{sign}9e999")
        }
        ValueRef::Real(number) => format!("{number:?}"),
        ValueRef::Text(bytes) => match std::str::from_utf8(bytes) {
            Ok(text) => text_literal(Dialect::Sqlite, text),
            Err(_) => format!("CAST(x'{}' AS TEXT)", hex(bytes)),
        },
        ValueRef::Blob(bytes) => format!("X'{}'", hex(bytes)),
    }
}

pub(super) fn literals(
    connection: &Connection,
    sql: &str,
    columns: &[UndoColumn],
) -> Result<Vec<Vec<String>>> {
    let mut statement = connection.prepare(sql)?;
    let mut rows = statement.raw_query();
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        let values = (0..columns.len())
            .map(|index| row.get_ref(index).map(literal))
            .collect::<Result<Vec<_>>>()?;
        found.push(values);
    }
    Ok(found)
}
