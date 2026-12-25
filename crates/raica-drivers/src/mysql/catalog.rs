use mysql_async::{Conn, Error, Row, prelude::Queryable};
use raica_domain::{
    ColumnDetail, Constraint, ConstraintKind, Dialect, ForeignKey, IndexInfo, ObjectKind,
    Reference, SchemaObject, TableKind, TableRef, TableStructure, TableSummary,
    sql::qualified_name,
};

const SCHEMAS: &str = "
SELECT schema_name FROM information_schema.schemata
WHERE CAST(schema_name AS BINARY) NOT IN
    ('information_schema', 'performance_schema', 'mysql', 'sys',
    'INFORMATION_SCHEMA', 'METRICS_SCHEMA', 'PERFORMANCE_SCHEMA')
ORDER BY NOT (schema_name <=> DATABASE()), schema_name";

const TABLES: &str = "
SELECT table_name, table_type, table_rows FROM information_schema.tables
WHERE table_schema = ? AND table_type <> 'SEQUENCE' ORDER BY table_name";

const OBJECTS: &str = "
SELECT routine_type, routine_name, NULL FROM information_schema.routines WHERE routine_schema = ?
UNION ALL
SELECT 'TRIGGER', trigger_name, event_object_table FROM information_schema.triggers WHERE trigger_schema = ?
UNION ALL
SELECT 'SEQUENCE', table_name, NULL FROM information_schema.tables
WHERE table_schema = ? AND table_type = 'SEQUENCE'
ORDER BY 2";

const COLUMNS: &str = "
SELECT column_name, column_type, is_nullable, column_default, extra
FROM information_schema.columns
WHERE table_schema = ? AND table_name = ? ORDER BY ordinal_position";

const INDEXES: &str = "
SELECT index_name, non_unique, COALESCE(column_name, '<expression>')
FROM information_schema.statistics
WHERE table_schema = ? AND table_name = ?
ORDER BY index_name <> 'PRIMARY', index_name, seq_in_index";

const FOREIGN_KEYS: &str = "
SELECT constraint_name, column_name, referenced_table_schema, referenced_table_name, referenced_column_name
FROM information_schema.key_column_usage
WHERE table_schema = ? AND table_name = ? AND referenced_table_name IS NOT NULL
ORDER BY constraint_name, ordinal_position";

const CONSTRAINTS: &str = "
SELECT tc.constraint_name, tc.constraint_type, k.column_name
FROM information_schema.table_constraints tc
LEFT JOIN information_schema.key_column_usage k
  ON k.table_schema = tc.table_schema AND k.table_name = tc.table_name
  AND k.constraint_name = tc.constraint_name AND k.referenced_table_name IS NULL
WHERE tc.table_schema = ? AND tc.table_name = ?
  AND tc.constraint_type IN ('PRIMARY KEY', 'UNIQUE', 'CHECK')
ORDER BY tc.constraint_type <> 'PRIMARY KEY', tc.constraint_name, k.ordinal_position";

const CHECK_CLAUSES: &str = "
SELECT constraint_name, check_clause FROM information_schema.check_constraints
WHERE constraint_schema = ?";

const REFERENCES: &str = "
SELECT table_schema, table_name, constraint_name, column_name, referenced_column_name
FROM information_schema.key_column_usage
WHERE referenced_table_schema = ? AND referenced_table_name = ?
ORDER BY table_schema, table_name, constraint_name, ordinal_position";

const UNKNOWN_TABLE: u16 = 1109;

const BIT_COLUMNS: &str = "
SELECT column_name FROM information_schema.columns
WHERE table_schema = ? AND table_name = ? AND data_type = 'bit'";

pub(super) async fn bit_columns(
    connection: &mut Conn,
    table: &TableRef,
) -> Result<Vec<String>, Error> {
    connection
        .exec(BIT_COLUMNS, (table.schema.as_str(), table.name.as_str()))
        .await
}

const TIMESTAMP_COLUMNS: &str = "
SELECT column_name FROM information_schema.columns
WHERE table_schema = ? AND table_name = ? AND data_type = 'timestamp'";

pub(super) async fn timestamp_columns(
    connection: &mut Conn,
    table: &TableRef,
) -> Result<Vec<String>, Error> {
    connection
        .exec(
            TIMESTAMP_COLUMNS,
            (table.schema.as_str(), table.name.as_str()),
        )
        .await
}

pub(super) async fn schemas(connection: &mut Conn) -> Result<Vec<String>, Error> {
    connection.query(SCHEMAS).await
}

pub(super) async fn tables(
    connection: &mut Conn,
    schema: &str,
) -> Result<Vec<TableSummary>, Error> {
    connection
        .exec_map(
            TABLES,
            (schema,),
            |(name, table_type, rows): (String, String, Option<u64>)| {
                let kind = if table_type == "VIEW" {
                    TableKind::View
                } else {
                    TableKind::Table
                };
                TableSummary {
                    table: TableRef {
                        schema: schema.to_string(),
                        name,
                    },
                    kind,
                    estimated_rows: rows,
                }
            },
        )
        .await
}

pub(super) async fn objects(
    connection: &mut Conn,
    schema: &str,
) -> Result<Vec<SchemaObject>, Error> {
    connection
        .exec_map(
            OBJECTS,
            (schema, schema, schema),
            |(kind, name, detail): (String, String, Option<String>)| SchemaObject {
                kind: match kind.as_str() {
                    "PROCEDURE" => ObjectKind::Procedure,
                    "TRIGGER" => ObjectKind::Trigger,
                    "SEQUENCE" => ObjectKind::Sequence,
                    _ => ObjectKind::Function,
                },
                schema: schema.to_string(),
                name,
                detail,
                oid: None,
            },
        )
        .await
}

pub(super) async fn definition(
    connection: &mut Conn,
    object: &SchemaObject,
) -> Result<Option<String>, Error> {
    let (keyword, column) = match object.kind {
        ObjectKind::Function => ("FUNCTION", 2),
        ObjectKind::Procedure => ("PROCEDURE", 2),
        ObjectKind::Trigger => ("TRIGGER", 2),
        ObjectKind::Sequence => ("SEQUENCE", 1),
        ObjectKind::Type => return Ok(None),
    };
    let target = TableRef {
        schema: object.schema.clone(),
        name: object.name.clone(),
    };
    let create: Option<Row> = connection
        .query_first(format!(
            "SHOW CREATE {keyword} {}",
            qualified_name(Dialect::Mysql, &target)
        ))
        .await?;
    Ok(create.and_then(|row| row.get::<Option<String>, _>(column).flatten()))
}

pub(super) async fn structure(
    connection: &mut Conn,
    table: &TableRef,
) -> Result<Option<TableStructure>, Error> {
    let target = (table.schema.as_str(), table.name.as_str());
    let mut columns = columns(connection, target).await?;
    if columns.is_empty() {
        return Ok(None);
    }
    let indexes = indexes(connection, target).await?;
    for column in &mut columns {
        column.primary_key = indexes
            .iter()
            .any(|index| index.primary && index.columns.contains(&column.name));
    }
    let foreign_keys = foreign_keys(connection, target).await?;
    let constraints = constraints(connection, target).await?;
    let references = references(connection, table).await?;
    let create: Option<Row> = connection
        .query_first(format!(
            "SHOW CREATE TABLE {}",
            qualified_name(Dialect::Mysql, table)
        ))
        .await?;
    Ok(Some(TableStructure {
        columns,
        indexes,
        foreign_keys,
        constraints,
        references,
        ddl: create.and_then(|row| row.get(1)),
    }))
}

async fn columns(connection: &mut Conn, target: (&str, &str)) -> Result<Vec<ColumnDetail>, Error> {
    connection
        .exec_map(
            COLUMNS,
            target,
            |(name, type_name, nullable, default, extra): (
                String,
                String,
                String,
                Option<String>,
                String,
            )| ColumnDetail {
                name,
                type_name,
                nullable: nullable == "YES",
                default: default.or_else(|| (!extra.is_empty()).then(|| extra.clone())),
                primary_key: false,
            },
        )
        .await
}

async fn indexes(connection: &mut Conn, target: (&str, &str)) -> Result<Vec<IndexInfo>, Error> {
    let parts: Vec<(String, u8, String)> = connection.exec(INDEXES, target).await?;
    let mut indexes: Vec<IndexInfo> = Vec::new();
    for (name, non_unique, column) in parts {
        match indexes.last_mut().filter(|index| index.name == name) {
            Some(index) => index.columns.push(column),
            None => indexes.push(IndexInfo {
                primary: name == "PRIMARY",
                unique: non_unique == 0,
                columns: vec![column],
                name,
            }),
        }
    }
    Ok(indexes)
}

async fn foreign_keys(
    connection: &mut Conn,
    target: (&str, &str),
) -> Result<Vec<ForeignKey>, Error> {
    let parts: Vec<(String, String, String, String, String)> =
        connection.exec(FOREIGN_KEYS, target).await?;
    let mut keys: Vec<ForeignKey> = Vec::new();
    for (name, column, schema, table, referenced_column) in parts {
        match keys.last_mut().filter(|key| key.name == name) {
            Some(key) => {
                key.columns.push(column);
                key.referenced_columns.push(referenced_column);
            }
            None => keys.push(ForeignKey {
                name,
                columns: vec![column],
                referenced: TableRef {
                    schema,
                    name: table,
                },
                referenced_columns: vec![referenced_column],
            }),
        }
    }
    Ok(keys)
}

async fn check_clauses(
    connection: &mut Conn,
    schema: &str,
) -> Result<Vec<(String, String)>, Error> {
    match connection.exec(CHECK_CLAUSES, (schema,)).await {
        Err(Error::Server(server)) if server.code == UNKNOWN_TABLE => Ok(Vec::new()),
        clauses => clauses,
    }
}

async fn constraints(
    connection: &mut Conn,
    target: (&str, &str),
) -> Result<Vec<Constraint>, Error> {
    let parts: Vec<(String, String, Option<String>)> = connection.exec(CONSTRAINTS, target).await?;
    let clauses = check_clauses(connection, target.0).await?;
    let mut constraints: Vec<Constraint> = Vec::new();
    for (name, constraint_type, column) in parts {
        let kind = match constraint_type.as_str() {
            "PRIMARY KEY" => ConstraintKind::PrimaryKey,
            "UNIQUE" => ConstraintKind::Unique,
            _ => ConstraintKind::Check,
        };
        match constraints
            .last_mut()
            .filter(|last| last.name == name && last.kind == kind)
        {
            Some(last) => last.columns.extend(column),
            None => constraints.push(Constraint {
                definition: clauses
                    .iter()
                    .find(|(checked, _)| kind == ConstraintKind::Check && *checked == name)
                    .map(|(_, clause)| format!("CHECK ({clause})")),
                columns: column.into_iter().collect(),
                kind,
                name,
            }),
        }
    }
    Ok(constraints)
}

async fn references(connection: &mut Conn, table: &TableRef) -> Result<Vec<Reference>, Error> {
    let parts: Vec<(String, String, String, String, String)> = connection
        .exec(REFERENCES, (table.schema.as_str(), table.name.as_str()))
        .await?;
    let mut references: Vec<Reference> = Vec::new();
    for (schema, name, constraint, column, referenced_column) in parts {
        let source = TableRef { schema, name };
        match references
            .last_mut()
            .filter(|last| last.table == source && last.key.name == constraint)
        {
            Some(last) => {
                last.key.columns.push(column);
                last.key.referenced_columns.push(referenced_column);
            }
            None => references.push(Reference {
                table: source,
                key: ForeignKey {
                    name: constraint,
                    columns: vec![column],
                    referenced: table.clone(),
                    referenced_columns: vec![referenced_column],
                },
            }),
        }
    }
    Ok(references)
}
