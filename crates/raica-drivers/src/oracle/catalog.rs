use std::collections::{HashMap, HashSet};

use oracle::{Connection, Row, sql_type::ToSql};
use raica_domain::{
    ColumnDetail, Constraint, ConstraintKind, Dialect, ForeignKey, IndexInfo, ObjectKind,
    Reference, SchemaObject, TableKind, TableRef, TableStructure, TableSummary,
    sql::{qualified_name, quote_identifier},
};

const SCHEMAS: &str = "
SELECT name FROM (
  SELECT USER AS name FROM dual
  UNION
  SELECT owner AS name FROM all_tables
  UNION
  SELECT owner AS name FROM all_views
  UNION
  SELECT owner AS name FROM all_mviews
)
ORDER BY CASE WHEN name = USER THEN 0 ELSE 1 END, name";

const TABLES: &str = "
SELECT table_name, 'TABLE', TO_CHAR(num_rows) FROM all_tables WHERE owner = :1
UNION ALL
SELECT view_name, 'VIEW', NULL FROM all_views WHERE owner = :1
UNION ALL
SELECT mview_name, 'MATERIALIZED VIEW', NULL FROM all_mviews WHERE owner = :1
ORDER BY 1";

const COLUMNS: &str = "
SELECT column_name,
  CASE
    WHEN data_type = 'NUMBER' AND data_precision IS NOT NULL AND data_scale IS NOT NULL
      THEN 'NUMBER(' || data_precision || ',' || data_scale || ')'
    WHEN data_type = 'NUMBER' AND data_precision IS NOT NULL
      THEN 'NUMBER(' || data_precision || ')'
    WHEN data_type IN ('VARCHAR2', 'NVARCHAR2', 'CHAR', 'NCHAR')
      THEN data_type || '(' || char_length || ')'
    WHEN data_type = 'RAW'
      THEN 'RAW(' || data_length || ')'
    ELSE data_type
  END,
  nullable,
  data_default
FROM all_tab_columns
WHERE owner = :1 AND table_name = :2
ORDER BY column_id";

const CONSTRAINTS: &str = "
SELECT c.constraint_name, c.constraint_type, c.index_name, cc.column_name
FROM all_constraints c
LEFT JOIN all_cons_columns cc
  ON cc.owner = c.owner AND cc.constraint_name = c.constraint_name
WHERE c.owner = :1 AND c.table_name = :2 AND c.constraint_type IN ('P', 'U', 'C')
ORDER BY CASE c.constraint_type WHEN 'P' THEN 0 WHEN 'U' THEN 1 ELSE 2 END,
  c.constraint_name, cc.position";

const CHECK_CONDITIONS: &str = "
SELECT constraint_name, search_condition
FROM all_constraints
WHERE owner = :1 AND table_name = :2 AND constraint_type = 'C'";

const INDEXES: &str = "
SELECT i.index_name, i.uniqueness, ic.column_name
FROM all_indexes i
JOIN all_ind_columns ic
  ON ic.index_owner = i.owner AND ic.index_name = i.index_name
WHERE i.table_owner = :1 AND i.table_name = :2
ORDER BY i.index_name, ic.column_position";

const FOREIGN_KEYS: &str = "
SELECT c.constraint_name, cc.column_name, rc.owner, rc.table_name, rcc.column_name
FROM all_constraints c
JOIN all_cons_columns cc
  ON cc.owner = c.owner AND cc.constraint_name = c.constraint_name
JOIN all_constraints rc
  ON rc.owner = c.r_owner AND rc.constraint_name = c.r_constraint_name
JOIN all_cons_columns rcc
  ON rcc.owner = rc.owner AND rcc.constraint_name = rc.constraint_name
  AND rcc.position = cc.position
WHERE c.owner = :1 AND c.table_name = :2 AND c.constraint_type = 'R'
ORDER BY c.constraint_name, cc.position";

const REFERENCES: &str = "
SELECT c.owner, c.table_name, c.constraint_name, cc.column_name, rcc.column_name
FROM all_constraints c
JOIN all_cons_columns cc
  ON cc.owner = c.owner AND cc.constraint_name = c.constraint_name
JOIN all_constraints rc
  ON rc.owner = c.r_owner AND rc.constraint_name = c.r_constraint_name
JOIN all_cons_columns rcc
  ON rcc.owner = rc.owner AND rcc.constraint_name = rc.constraint_name
  AND rcc.position = cc.position
WHERE c.constraint_type = 'R' AND rc.owner = :1 AND rc.table_name = :2
ORDER BY c.owner, c.table_name, c.constraint_name, cc.position";

const VIEW_TEXT: &str = "
SELECT text FROM all_views WHERE owner = :1 AND view_name = :2";

const MVIEW_TEXT: &str = "
SELECT query FROM all_mviews WHERE owner = :1 AND mview_name = :2";

const OBJECTS: &str = "
SELECT object_type, object_name, TO_CHAR(object_id)
FROM all_objects
WHERE owner = :1
  AND object_type IN ('FUNCTION', 'PROCEDURE', 'SEQUENCE', 'TRIGGER', 'TYPE')
ORDER BY object_name, object_type";

const SOURCE: &str = "
SELECT text FROM all_source
WHERE owner = :1 AND name = :2 AND type = :3 AND line <= 2000
ORDER BY line";

const SEQUENCE: &str = "
SELECT TO_CHAR(min_value), TO_CHAR(max_value), TO_CHAR(increment_by),
  cycle_flag, TO_CHAR(cache_size), TO_CHAR(last_number)
FROM all_sequences
WHERE sequence_owner = :1 AND sequence_name = :2";

fn query(conn: &Connection, sql: &str, params: &[&dyn ToSql]) -> oracle::Result<Vec<Row>> {
    conn.query(sql, params)?
        .collect::<oracle::Result<Vec<Row>>>()
}

pub(super) fn schemas(conn: &Connection) -> oracle::Result<Vec<String>> {
    query(conn, SCHEMAS, &[])?
        .iter()
        .map(|row| row.get(0))
        .collect()
}

pub(super) fn tables(conn: &Connection, schema: &str) -> oracle::Result<Vec<TableSummary>> {
    query(conn, TABLES, &[&schema])?
        .iter()
        .map(|row| {
            let name: String = row.get(0)?;
            let seen: String = row.get(1)?;
            let kind = match seen.as_str() {
                "VIEW" => TableKind::View,
                "MATERIALIZED VIEW" => TableKind::MaterializedView,
                _ => TableKind::Table,
            };
            let estimate: Option<u64> = row
                .get::<usize, Option<String>>(2)?
                .and_then(|value| value.trim().parse().ok());
            Ok(TableSummary {
                table: TableRef {
                    schema: schema.to_string(),
                    name,
                },
                kind,
                estimated_rows: estimate.filter(|_| kind != TableKind::View),
            })
        })
        .collect()
}

struct Declared {
    name: String,
    kind: ConstraintKind,
    columns: Vec<String>,
    definition: String,
    index_name: Option<String>,
}

fn columns(conn: &Connection, table: &TableRef) -> oracle::Result<Vec<ColumnDetail>> {
    query(conn, COLUMNS, &[&table.schema, &table.name])?
        .iter()
        .map(|row| {
            let name: String = row.get(0)?;
            let type_name: String = row.get(1)?;
            let nullable: String = row.get(2)?;
            let default: Option<String> = row.get(3)?;
            Ok(ColumnDetail {
                name,
                type_name,
                nullable: !nullable.eq_ignore_ascii_case("N"),
                default: default
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty()),
                primary_key: false,
            })
        })
        .collect()
}

fn check_conditions(
    conn: &Connection,
    table: &TableRef,
) -> oracle::Result<HashMap<String, String>> {
    let mut found = HashMap::new();
    for row in query(conn, CHECK_CONDITIONS, &[&table.schema, &table.name])? {
        let name: String = row.get(0)?;
        let condition: Option<String> = row.get(1)?;
        if let Some(condition) = condition {
            let is_null_check = name.to_ascii_uppercase().starts_with("SYS_C")
                && condition
                    .trim_end()
                    .to_ascii_uppercase()
                    .ends_with(" IS NOT NULL");
            if !is_null_check {
                found.insert(name, condition);
            }
        }
    }
    Ok(found)
}

fn constraints(
    conn: &Connection,
    table: &TableRef,
    checks: &HashMap<String, String>,
) -> oracle::Result<Vec<Declared>> {
    let mut declared: Vec<Declared> = Vec::new();
    let mut current: Option<String> = None;
    for row in query(conn, CONSTRAINTS, &[&table.schema, &table.name])? {
        let name: String = row.get(0)?;
        let kind_code: String = row.get(1)?;
        let index_name: Option<String> = row.get(2)?;
        let column: Option<String> = row.get(3)?;
        if current.as_deref() != Some(name.as_str()) {
            let kind = match kind_code.as_str() {
                "P" => ConstraintKind::PrimaryKey,
                "U" => ConstraintKind::Unique,
                _ => ConstraintKind::Check,
            };
            let definition = match kind {
                ConstraintKind::Check => checks
                    .get(&name)
                    .map(|condition| format!("CHECK ({condition})"))
                    .unwrap_or_default(),
                _ => String::new(),
            };
            declared.push(Declared {
                name: name.clone(),
                kind,
                columns: Vec::new(),
                definition,
                index_name: index_name.filter(|name| !name.is_empty()),
            });
            current = Some(name);
        }
        if let Some(column) = column.filter(|column| !column.is_empty())
            && let Some(entry) = declared.last_mut()
            && !entry.columns.contains(&column)
        {
            entry.columns.push(column);
        }
    }
    for entry in &mut declared {
        let columns = entry
            .columns
            .iter()
            .map(|column| quote_identifier(Dialect::Oracle, column))
            .collect::<Vec<_>>()
            .join(", ");
        entry.definition = match entry.kind {
            ConstraintKind::PrimaryKey => format!("PRIMARY KEY ({columns})"),
            ConstraintKind::Unique => format!("UNIQUE ({columns})"),
            _ => entry.definition.clone(),
        };
    }
    declared.retain(|entry| entry.kind != ConstraintKind::Check || !entry.definition.is_empty());
    Ok(declared)
}

fn indexes(
    conn: &Connection,
    table: &TableRef,
    primary: &HashSet<String>,
) -> oracle::Result<Vec<IndexInfo>> {
    let mut found: Vec<IndexInfo> = Vec::new();
    let mut current = String::new();
    for row in query(conn, INDEXES, &[&table.schema, &table.name])? {
        let name: String = row.get(0)?;
        let uniqueness: String = row.get(1)?;
        let column: Option<String> = row.get(2)?;
        if current != name {
            found.push(IndexInfo {
                name: name.clone(),
                columns: Vec::new(),
                unique: uniqueness.eq_ignore_ascii_case("UNIQUE"),
                primary: primary.contains(&name),
            });
            current = name;
        }
        if let Some(column) = column.filter(|column| !column.is_empty())
            && let Some(entry) = found.last_mut()
            && !entry.columns.contains(&column)
        {
            entry.columns.push(column);
        }
    }
    Ok(found)
}

fn foreign_keys(conn: &Connection, table: &TableRef) -> oracle::Result<Vec<ForeignKey>> {
    let mut found: Vec<ForeignKey> = Vec::new();
    let mut current = String::new();
    for row in query(conn, FOREIGN_KEYS, &[&table.schema, &table.name])? {
        let name: String = row.get(0)?;
        let column: String = row.get(1)?;
        let referenced_schema: String = row.get(2)?;
        let referenced_name: String = row.get(3)?;
        let referenced_column: String = row.get(4)?;
        if current != name {
            found.push(ForeignKey {
                name: name.clone(),
                columns: Vec::new(),
                referenced: TableRef {
                    schema: referenced_schema,
                    name: referenced_name,
                },
                referenced_columns: Vec::new(),
            });
            current = name;
        }
        if let Some(entry) = found.last_mut() {
            if !entry.columns.contains(&column) {
                entry.columns.push(column);
            }
            if !entry.referenced_columns.contains(&referenced_column) {
                entry.referenced_columns.push(referenced_column);
            }
        }
    }
    Ok(found)
}

fn references(conn: &Connection, table: &TableRef) -> oracle::Result<Vec<Reference>> {
    let mut found: Vec<Reference> = Vec::new();
    let mut current = (String::new(), String::new(), String::new());
    for row in query(conn, REFERENCES, &[&table.schema, &table.name])? {
        let child_schema: String = row.get(0)?;
        let child_name: String = row.get(1)?;
        let key_name: String = row.get(2)?;
        let child_column: String = row.get(3)?;
        let parent_column: String = row.get(4)?;
        let identity = (child_schema.clone(), child_name.clone(), key_name.clone());
        if current != identity {
            found.push(Reference {
                table: TableRef {
                    schema: child_schema,
                    name: child_name,
                },
                key: ForeignKey {
                    name: key_name,
                    columns: Vec::new(),
                    referenced: table.clone(),
                    referenced_columns: Vec::new(),
                },
            });
            current = identity;
        }
        if let Some(entry) = found.last_mut() {
            if !entry.key.columns.contains(&child_column) {
                entry.key.columns.push(child_column);
            }
            if !entry.key.referenced_columns.contains(&parent_column) {
                entry.key.referenced_columns.push(parent_column);
            }
        }
    }
    Ok(found)
}

fn view_text(conn: &Connection, table: &TableRef) -> oracle::Result<Option<(bool, String)>> {
    if let Some(row) = query(conn, VIEW_TEXT, &[&table.schema, &table.name])?.first() {
        let text: Option<String> = row.get(0)?;
        if let Some(text) = text {
            return Ok(Some((false, text)));
        }
    }
    if let Some(row) = query(conn, MVIEW_TEXT, &[&table.schema, &table.name])?.first() {
        let text: Option<String> = row.get(0)?;
        if let Some(text) = text {
            return Ok(Some((true, text)));
        }
    }
    Ok(None)
}

fn table_ddl(table: &TableRef, columns: &[ColumnDetail], constraints: &[Declared]) -> String {
    let mut lines: Vec<String> = columns
        .iter()
        .map(|column| {
            let mut line = format!(
                "  {} {}",
                quote_identifier(Dialect::Oracle, &column.name),
                column.type_name
            );
            if let Some(default) = &column.default {
                line.push_str(&format!(" DEFAULT {default}"));
            }
            if !column.nullable {
                line.push_str(" NOT NULL");
            }
            line
        })
        .collect();
    for constraint in constraints {
        lines.push(format!(
            "  CONSTRAINT {} {}",
            quote_identifier(Dialect::Oracle, &constraint.name),
            constraint.definition
        ));
    }
    format!(
        "CREATE TABLE {} (\n{}\n);",
        qualified_name(Dialect::Oracle, table),
        lines.join(",\n")
    )
}

pub(super) fn structure(
    conn: &Connection,
    table: &TableRef,
) -> oracle::Result<Option<TableStructure>> {
    let mut columns = columns(conn, table)?;
    let view = view_text(conn, table)?;
    if columns.is_empty() && view.is_none() {
        return Ok(None);
    }
    let checks = check_conditions(conn, table)?;
    let declared = constraints(conn, table, &checks)?;
    let primary_columns: HashSet<String> = declared
        .iter()
        .filter(|entry| entry.kind == ConstraintKind::PrimaryKey)
        .flat_map(|entry| entry.columns.iter().cloned())
        .collect();
    for column in &mut columns {
        column.primary_key = primary_columns.contains(&column.name);
    }
    let primary_indexes: HashSet<String> = declared
        .iter()
        .filter(|entry| entry.kind == ConstraintKind::PrimaryKey)
        .filter_map(|entry| entry.index_name.clone())
        .collect();
    let indexes = indexes(conn, table, &primary_indexes)?;
    let foreign_keys = foreign_keys(conn, table)?;
    let references = references(conn, table)?;
    let ddl = match view {
        Some((materialized, text)) => format!(
            "CREATE {}VIEW {} AS\n{text}",
            if materialized { "MATERIALIZED " } else { "" },
            qualified_name(Dialect::Oracle, table)
        ),
        None => table_ddl(table, &columns, &declared),
    };
    let constraints = declared
        .iter()
        .map(|entry| Constraint {
            name: entry.name.clone(),
            kind: entry.kind,
            columns: entry.columns.clone(),
            definition: Some(entry.definition.clone()),
        })
        .collect();
    Ok(Some(TableStructure {
        columns,
        constraints,
        indexes,
        foreign_keys,
        references,
        ddl: Some(ddl),
    }))
}

pub(super) fn objects(conn: &Connection, schema: &str) -> oracle::Result<Vec<SchemaObject>> {
    query(conn, OBJECTS, &[&schema])?
        .iter()
        .map(|row| {
            let object_type: String = row.get(0)?;
            let kind = match object_type.as_str() {
                "FUNCTION" => ObjectKind::Function,
                "PROCEDURE" => ObjectKind::Procedure,
                "SEQUENCE" => ObjectKind::Sequence,
                "TRIGGER" => ObjectKind::Trigger,
                _ => ObjectKind::Type,
            };
            let name: String = row.get(1)?;
            let oid: Option<u32> = row
                .get::<usize, Option<String>>(2)?
                .and_then(|value| value.trim().parse().ok());
            Ok(SchemaObject {
                kind,
                schema: schema.to_string(),
                name,
                detail: None,
                oid,
            })
        })
        .collect()
}

fn source(conn: &Connection, object: &SchemaObject) -> oracle::Result<Option<String>> {
    let kind = match object.kind {
        ObjectKind::Function => "FUNCTION",
        ObjectKind::Procedure => "PROCEDURE",
        ObjectKind::Trigger => "TRIGGER",
        ObjectKind::Type => "TYPE",
        ObjectKind::Sequence => return Ok(None),
    };
    let texts: Vec<String> = query(conn, SOURCE, &[&object.schema, &object.name, &kind])?
        .iter()
        .map(|row| row.get(0))
        .collect::<oracle::Result<Vec<String>>>()?;
    let text = texts.concat();
    Ok((!text.trim().is_empty()).then_some(text))
}

fn sequence(conn: &Connection, object: &SchemaObject) -> oracle::Result<Option<String>> {
    let rows = query(conn, SEQUENCE, &[&object.schema, &object.name])?;
    let Some(row) = rows.first() else {
        return Ok(None);
    };
    let min: Option<String> = row.get(0)?;
    let max: Option<String> = row.get(1)?;
    let increment: Option<String> = row.get(2)?;
    let cycle: Option<String> = row.get(3)?;
    let cache: Option<String> = row.get(4)?;
    let start: Option<String> = row.get(5)?;
    let name = TableRef {
        schema: object.schema.clone(),
        name: object.name.clone(),
    };
    let cycle = match cycle.as_deref() {
        Some("Y") => " CYCLE",
        _ => " NOCYCLE",
    };
    let cache = match cache.as_deref() {
        Some("0") => " NOCACHE".to_string(),
        Some(size) => format!(" CACHE {size}"),
        None => String::new(),
    };
    Ok(Some(format!(
        "CREATE SEQUENCE {}{} START WITH {} INCREMENT BY {} MINVALUE {} MAXVALUE {}{cycle}",
        qualified_name(Dialect::Oracle, &name),
        cache,
        start.unwrap_or_default(),
        increment.unwrap_or_default(),
        min.unwrap_or_default(),
        max.unwrap_or_default(),
    )))
}

pub(super) fn definition(
    conn: &Connection,
    object: &SchemaObject,
) -> oracle::Result<Option<String>> {
    match object.kind {
        ObjectKind::Sequence => sequence(conn, object),
        _ => source(conn, object),
    }
}
