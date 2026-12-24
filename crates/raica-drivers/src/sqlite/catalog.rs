use raica_domain::{
    ColumnDetail, Constraint, ConstraintKind, Dialect, ForeignKey, IndexInfo, ObjectKind,
    Reference, SchemaObject, TableKind, TableRef, TableStructure, TableSummary,
    sql::quote_identifier,
};
use rusqlite::{Connection, Params, Result, Row};

fn collect<T>(
    connection: &Connection,
    sql: &str,
    params: impl Params,
    read: impl FnMut(&Row<'_>) -> Result<T>,
) -> Result<Vec<T>> {
    connection.prepare(sql)?.query_map(params, read)?.collect()
}

pub(super) fn schemas(connection: &Connection) -> Result<Vec<String>> {
    collect(
        connection,
        "SELECT name FROM pragma_database_list WHERE name <> 'temp' ORDER BY seq",
        [],
        |row| row.get(0),
    )
}

fn master(schema: &str) -> String {
    format!(
        "{}.sqlite_master",
        quote_identifier(Dialect::Sqlite, schema)
    )
}

pub(super) fn tables(connection: &Connection, schema: &str) -> Result<Vec<TableSummary>> {
    let sql = format!(
        "SELECT name, type FROM {} WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name",
        master(schema)
    );
    collect(connection, &sql, [], |row| {
        let kind: String = row.get(1)?;
        Ok(TableSummary {
            table: TableRef {
                schema: schema.to_string(),
                name: row.get(0)?,
            },
            kind: if kind == "view" {
                TableKind::View
            } else {
                TableKind::Table
            },
            estimated_rows: None,
        })
    })
}

pub(super) fn objects(connection: &Connection, schema: &str) -> Result<Vec<SchemaObject>> {
    let sql = format!(
        "SELECT name, tbl_name FROM {} WHERE type = 'trigger' ORDER BY name",
        master(schema)
    );
    collect(connection, &sql, [], |row| {
        Ok(SchemaObject {
            kind: ObjectKind::Trigger,
            schema: schema.to_string(),
            name: row.get(0)?,
            detail: row.get(1)?,
            oid: None,
        })
    })
}

pub(super) fn definition(connection: &Connection, object: &SchemaObject) -> Result<Option<String>> {
    let sql = format!(
        "SELECT sql FROM {} WHERE type = 'trigger' AND name = ?1",
        master(&object.schema)
    );
    let found = collect(connection, &sql, [&object.name], |row| row.get(0))?;
    Ok(found.into_iter().next())
}

pub(super) fn structure(connection: &Connection, table: &TableRef) -> Result<TableStructure> {
    let columns = columns(connection, table)?;
    let mut indexes = indexes(connection, table)?;
    let key: Vec<String> = columns
        .iter()
        .filter(|column| column.primary_key)
        .map(|column| column.name.clone())
        .collect();
    if !key.is_empty() && !indexes.iter().any(|index| index.primary) {
        indexes.insert(
            0,
            IndexInfo {
                name: "PRIMARY".into(),
                columns: key,
                unique: true,
                primary: true,
            },
        );
    }
    Ok(TableStructure {
        constraints: constraints(&indexes),
        references: references(connection, table, &columns)?,
        columns,
        indexes,
        foreign_keys: foreign_keys(connection, table)?,
        ddl: ddl(connection, table)?,
    })
}

fn columns(connection: &Connection, table: &TableRef) -> Result<Vec<ColumnDetail>> {
    collect(
        connection,
        "SELECT name, type, \"notnull\", dflt_value, pk FROM pragma_table_xinfo(?1, ?2) WHERE hidden <> 1",
        [&table.name, &table.schema],
        |row| {
            let primary_key = row.get::<_, i64>(4)? > 0;
            Ok(ColumnDetail {
                name: row.get(0)?,
                type_name: row.get(1)?,
                nullable: !row.get::<_, bool>(2)? && !primary_key,
                default: row.get(3)?,
                primary_key,
            })
        },
    )
}

fn constraints(indexes: &[IndexInfo]) -> Vec<Constraint> {
    indexes
        .iter()
        .filter_map(|index| {
            let kind = if index.primary {
                ConstraintKind::PrimaryKey
            } else if index.name.starts_with("sqlite_autoindex_") {
                ConstraintKind::Unique
            } else {
                return None;
            };
            Some(Constraint {
                name: index.name.clone(),
                kind,
                columns: index.columns.clone(),
                definition: None,
            })
        })
        .collect()
}

fn references(
    connection: &Connection,
    table: &TableRef,
    columns: &[ColumnDetail],
) -> Result<Vec<Reference>> {
    let sql = format!(
        "SELECT m.name, f.id, f.\"from\", f.\"to\" FROM {} m, pragma_foreign_key_list(m.name, ?2) f WHERE m.type = 'table' AND f.\"table\" = ?1 COLLATE NOCASE ORDER BY m.name, f.id, f.seq",
        master(&table.schema)
    );
    let parts = collect(connection, &sql, [&table.name, &table.schema], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })?;
    let mut references: Vec<(i64, Reference)> = Vec::new();
    for (source, id, from, to) in parts {
        if references
            .last()
            .is_none_or(|(last, reference)| *last != id || reference.table.name != source)
        {
            let key = ForeignKey {
                name: format!("fk_{source}_{id}"),
                columns: Vec::new(),
                referenced: table.clone(),
                referenced_columns: Vec::new(),
            };
            let source = TableRef {
                schema: table.schema.clone(),
                name: source,
            };
            references.push((id, Reference { table: source, key }));
        }
        if let Some((_, reference)) = references.last_mut() {
            reference.key.columns.push(from);
            reference.key.referenced_columns.extend(to);
        }
    }
    Ok(references
        .into_iter()
        .map(|(_, mut reference)| {
            if reference.key.referenced_columns.is_empty() {
                reference.key.referenced_columns = columns
                    .iter()
                    .filter(|column| column.primary_key)
                    .map(|column| column.name.clone())
                    .collect();
            }
            reference
        })
        .collect())
}

fn indexes(connection: &Connection, table: &TableRef) -> Result<Vec<IndexInfo>> {
    let listed = collect(
        connection,
        "SELECT name, \"unique\", origin FROM pragma_index_list(?1, ?2) ORDER BY origin <> 'pk', name",
        [&table.name, &table.schema],
        |row| {
            Ok(IndexInfo {
                name: row.get(0)?,
                unique: row.get(1)?,
                primary: row.get::<_, String>(2)? == "pk",
                columns: Vec::new(),
            })
        },
    )?;
    listed
        .into_iter()
        .map(|mut index| {
            index.columns = collect(
                connection,
                "SELECT coalesce(name, '<expression>') FROM pragma_index_info(?1, ?2) ORDER BY seqno",
                [&index.name, &table.schema],
                |row| row.get(0),
            )?;
            Ok(index)
        })
        .collect()
}

fn foreign_keys(connection: &Connection, table: &TableRef) -> Result<Vec<ForeignKey>> {
    let parts = collect(
        connection,
        "SELECT id, \"table\", \"from\", \"to\" FROM pragma_foreign_key_list(?1, ?2) ORDER BY id, seq",
        [&table.name, &table.schema],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        },
    )?;
    let mut keys: Vec<(i64, ForeignKey)> = Vec::new();
    for (id, target, from, to) in parts {
        if keys.last().is_none_or(|(last, _)| *last != id) {
            let referenced = TableRef {
                schema: table.schema.clone(),
                name: target,
            };
            keys.push((
                id,
                ForeignKey {
                    name: format!("fk_{}_{id}", table.name),
                    columns: Vec::new(),
                    referenced,
                    referenced_columns: Vec::new(),
                },
            ));
        }
        if let Some((_, key)) = keys.last_mut() {
            key.columns.push(from);
            key.referenced_columns.extend(to);
        }
    }
    keys.into_iter()
        .map(|(_, mut key)| {
            if key.referenced_columns.is_empty() {
                key.referenced_columns = columns(connection, &key.referenced)?
                    .into_iter()
                    .filter(|column| column.primary_key)
                    .map(|column| column.name)
                    .collect();
            }
            Ok(key)
        })
        .collect()
}

fn ddl(connection: &Connection, table: &TableRef) -> Result<Option<String>> {
    let sql = format!(
        "SELECT sql || ';' FROM {} WHERE sql IS NOT NULL AND ((name = ?1 AND type IN ('table', 'view')) OR (tbl_name = ?1 AND type IN ('index', 'trigger'))) ORDER BY type NOT IN ('table', 'view'), name",
        master(&table.schema)
    );
    let parts: Vec<String> = collect(connection, &sql, [&table.name], |row| row.get(0))?;
    Ok((!parts.is_empty()).then(|| parts.join("\n\n")))
}
