use raica_domain::{
    Engine, NoUndo, TableRef, UndoColumn, UndoTable, ValueForm,
    sql::{WriteTarget, qualified_name, quote_identifier},
};
use tokio_postgres::{Client, Error, SimpleQueryMessage, types::ToSql};

use crate::undo::literal;

pub(super) const EXACT: &str = "SAVEPOINT raica_exact; \
    SET LOCAL DateStyle = 'ISO, YMD'; \
    SET LOCAL IntervalStyle = 'postgres'; \
    SET LOCAL TimeZone = 'UTC'; \
    SET LOCAL bytea_output = 'hex'; \
    SET LOCAL extra_float_digits = 1";
pub(super) const INEXACT: &str = "ROLLBACK TO SAVEPOINT raica_exact; RELEASE SAVEPOINT raica_exact";

const WRITTEN_BACK_EXACTLY: &[&str] = &[
    "bit",
    "bool",
    "bpchar",
    "bytea",
    "char",
    "cidr",
    "date",
    "float4",
    "float8",
    "inet",
    "int2",
    "int4",
    "int8",
    "interval",
    "json",
    "jsonb",
    "macaddr",
    "macaddr8",
    "name",
    "numeric",
    "oid",
    "text",
    "time",
    "timestamp",
    "timestamptz",
    "timetz",
    "uuid",
    "varbit",
    "varchar",
];

const RELATION: &str = "SELECT c.oid::int8, n.nspname::text, c.relname::text, c.relkind::text, \
    c.relpersistence::text, c.relispartition, \
    EXISTS (SELECT 1 FROM pg_inherits i WHERE i.inhrelid = c.oid OR i.inhparent = c.oid), \
    c.relrowsecurity OR EXISTS (SELECT 1 FROM pg_rewrite r WHERE r.ev_class = c.oid), \
    (SELECT t.tgname::text FROM pg_trigger t \
     WHERE t.tgrelid = c.oid AND NOT t.tgisinternal ORDER BY 1 LIMIT 1), \
    (SELECT k.conname::text FROM pg_constraint k \
     WHERE k.contype = 'f' AND (k.conrelid = c.oid OR k.confrelid = c.oid) \
     AND (k.confupdtype IN ('c', 'n', 'd') OR k.confdeltype IN ('c', 'n', 'd')) \
     ORDER BY 1 LIMIT 1) \
    FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
    WHERE c.oid = to_regclass($1)";

const COLUMNS: &str = "SELECT a.attname::text, format_type(a.atttypid, a.atttypmod), \
    a.attgenerated::text, a.attidentity::text, e.typname::text, e.typtype::text, \
    e.typnamespace = 'pg_catalog'::regnamespace, \
    COALESCE(a.attnum = ANY(i.indkey), false) \
    FROM pg_attribute a \
    JOIN pg_type t ON t.oid = a.atttypid \
    JOIN pg_type b ON b.oid = CASE WHEN t.typtype = 'd' THEN t.typbasetype ELSE t.oid END \
    JOIN pg_type e ON e.oid = \
    CASE WHEN b.typcategory = 'A' AND b.typelem <> 0 THEN b.typelem ELSE b.oid END \
    LEFT JOIN pg_index i ON i.indrelid = a.attrelid AND i.indisprimary \
    WHERE a.attrelid = $1::int8::oid AND a.attnum > 0 AND NOT a.attisdropped \
    ORDER BY a.attnum";

const SERVER: &str = "SELECT (SELECT system_identifier::text FROM pg_control_system()), \
    COALESCE(inet_server_addr()::text, ''), COALESCE(inet_server_port()::text, ''), \
    (SELECT oid::int8::text FROM pg_database WHERE datname = current_database())";

fn name_of(target: &WriteTarget) -> String {
    let name = quote_identifier(Engine::Postgres, &target.name);
    match &target.schema {
        Some(schema) => format!("{}.{name}", quote_identifier(Engine::Postgres, schema)),
        None => name,
    }
}

pub(super) async fn table(
    client: &Client,
    target: &WriteTarget,
) -> Result<Result<UndoTable, NoUndo>, Error> {
    let name = name_of(target);
    let Some(relation) = client.query_opt(RELATION, &[&name]).await? else {
        return Ok(Err(NoUndo::Missing));
    };
    let oid: i64 = relation.get(0);
    let kind: String = relation.get(3);
    let persistence: String = relation.get(4);
    let refused = if kind == "p" || relation.get(5) {
        Some(NoUndo::Partitioned)
    } else if kind != "r" {
        Some(NoUndo::NotATable)
    } else if persistence == "t" {
        Some(NoUndo::Temporary)
    } else if relation.get(6) {
        Some(NoUndo::Inherited)
    } else if relation.get(7) {
        Some(NoUndo::Rewritten)
    } else if let Some(trigger) = relation.get::<_, Option<String>>(8) {
        Some(NoUndo::Trigger(trigger))
    } else {
        relation.get::<_, Option<String>>(9).map(NoUndo::Cascade)
    };
    if let Some(refused) = refused {
        return Ok(Err(refused));
    }
    let mut columns = Vec::new();
    let parameters: [&(dyn ToSql + Sync); 1] = [&oid];
    for row in client.query(COLUMNS, &parameters).await? {
        let name: String = row.get(0);
        let type_name: String = row.get(1);
        let generated: String = row.get(2);
        let identity: String = row.get(3);
        let element: String = row.get(4);
        let element_kind: String = row.get(5);
        let built_in: bool = row.get(6);
        if !generated.is_empty() {
            return Ok(Err(NoUndo::Generated(name)));
        }
        if !identity.is_empty() {
            return Ok(Err(NoUndo::Identity(name)));
        }
        let exact =
            element_kind == "e" || built_in && WRITTEN_BACK_EXACTLY.contains(&element.as_str());
        if !exact {
            return Ok(Err(NoUndo::ColumnType {
                column: name,
                type_name,
            }));
        }
        columns.push(UndoColumn {
            name,
            type_name,
            key: row.get(7),
            form: ValueForm::Text,
        });
    }
    if !columns.iter().any(|column| column.key) {
        return Ok(Err(NoUndo::NoPrimaryKey));
    }
    let server = client.query_one(SERVER, &[]).await?;
    let mut origin: Vec<String> = (0..4).map(|index| server.get(index)).collect();
    origin.push(oid.to_string());
    Ok(Ok(UndoTable {
        table: TableRef {
            schema: relation.get(1),
            name: relation.get(2),
        },
        columns,
        origin,
    }))
}

pub(super) async fn texts(client: &Client, sql: &str) -> Result<Vec<Vec<Option<String>>>, Error> {
    Ok(client
        .simple_query(sql)
        .await?
        .iter()
        .filter_map(|message| match message {
            SimpleQueryMessage::Row(row) => Some(
                (0..row.len())
                    .map(|index| row.get(index).map(str::to_string))
                    .collect(),
            ),
            _ => None,
        })
        .collect())
}

pub(super) fn literals(row: Vec<Option<String>>, columns: &[UndoColumn]) -> Vec<String> {
    row.into_iter()
        .zip(columns)
        .map(|(value, column)| literal(Engine::Postgres, &column.form, value))
        .collect()
}

pub(super) fn located(table: &TableRef, rows: Vec<Vec<Option<String>>>) -> String {
    let places = rows
        .into_iter()
        .filter_map(|row| row.into_iter().next().flatten())
        .map(|place| format!("\"{place}\""))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{} WHERE ctid = ANY('{{{places}}}'::tid[])",
        qualified_name(Engine::Postgres, table)
    )
}
