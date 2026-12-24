use mysql_async::{Conn, Error, Row, Value, prelude::Queryable};
use raica_domain::{
    Dialect, NoUndo, TableRef, UndoColumn, UndoTable, ValueForm,
    sql::{WriteTarget, qualified_name, quote_identifier},
};

use crate::undo::literal;

const READ_AS_TEXT: &[&str] = &[
    "bigint",
    "date",
    "datetime",
    "decimal",
    "double",
    "enum",
    "int",
    "json",
    "mediumint",
    "set",
    "smallint",
    "time",
    "tinyint",
    "year",
];
const READ_AS_BYTES: &[&str] = &[
    "binary",
    "bit",
    "blob",
    "char",
    "longblob",
    "longtext",
    "mediumblob",
    "mediumtext",
    "text",
    "tinyblob",
    "tinytext",
    "varbinary",
    "varchar",
];
const GRANTEE: &str = "CONCAT('''', REPLACE(CURRENT_USER(), '@', '''@'''), '''')";
const TRIGGER: &str = "SELECT TRIGGER_NAME FROM information_schema.TRIGGERS \
    WHERE EVENT_OBJECT_SCHEMA = ? AND EVENT_OBJECT_TABLE = ? ORDER BY 1 LIMIT 1";
const CASCADE: &str = "SELECT CONSTRAINT_NAME FROM information_schema.REFERENTIAL_CONSTRAINTS \
    WHERE ((CONSTRAINT_SCHEMA = ? AND TABLE_NAME = ?) \
    OR (UNIQUE_CONSTRAINT_SCHEMA = ? AND REFERENCED_TABLE_NAME = ?)) \
    AND (UPDATE_RULE NOT IN ('RESTRICT', 'NO ACTION') \
    OR DELETE_RULE NOT IN ('RESTRICT', 'NO ACTION')) ORDER BY 1 LIMIT 1";
const COLUMNS: &str = "SELECT c.COLUMN_NAME, c.DATA_TYPE, c.COLUMN_TYPE, c.CHARACTER_SET_NAME, \
    c.EXTRA, EXISTS (SELECT 1 FROM information_schema.STATISTICS s \
    WHERE s.TABLE_SCHEMA = c.TABLE_SCHEMA AND s.TABLE_NAME = c.TABLE_NAME \
    AND s.COLUMN_NAME = c.COLUMN_NAME AND s.INDEX_NAME = 'PRIMARY') \
    FROM information_schema.COLUMNS c WHERE c.TABLE_SCHEMA = ? AND c.TABLE_NAME = ? \
    ORDER BY c.ORDINAL_POSITION";

async fn sees_everything_that_fires(
    connection: &mut Conn,
    table: &TableRef,
) -> Result<bool, Error> {
    let triggers: Option<u64> = connection
        .exec_first(
            format!(
                "SELECT (SELECT COUNT(*) FROM information_schema.USER_PRIVILEGES \
                 WHERE GRANTEE = {GRANTEE} AND PRIVILEGE_TYPE = 'TRIGGER') \
                 + (SELECT COUNT(*) FROM information_schema.SCHEMA_PRIVILEGES \
                 WHERE GRANTEE = {GRANTEE} AND PRIVILEGE_TYPE = 'TRIGGER' AND ? LIKE TABLE_SCHEMA) \
                 + (SELECT COUNT(*) FROM information_schema.TABLE_PRIVILEGES \
                 WHERE GRANTEE = {GRANTEE} AND PRIVILEGE_TYPE = 'TRIGGER' \
                 AND TABLE_SCHEMA = ? AND TABLE_NAME = ?)"
            ),
            (&table.schema, &table.schema, &table.name),
        )
        .await?;
    let foreign_keys: Option<u64> = connection
        .query_first(format!(
            "SELECT COUNT(*) FROM information_schema.USER_PRIVILEGES \
             WHERE GRANTEE = {GRANTEE} AND PRIVILEGE_TYPE = 'SELECT'"
        ))
        .await?;
    Ok(triggers.unwrap_or_default() > 0 && foreign_keys.unwrap_or_default() > 0)
}

async fn found(
    connection: &mut Conn,
    target: &WriteTarget,
) -> Result<Option<(TableRef, String, String)>, Error> {
    let exact: Option<u8> = connection
        .query_first("SELECT @@lower_case_table_names = 0")
        .await?;
    let listed: Vec<(String, String, String, Option<String>)> = connection
        .exec(
            "SELECT TABLE_SCHEMA, TABLE_NAME, TABLE_TYPE, ENGINE FROM information_schema.TABLES \
             WHERE TABLE_SCHEMA = COALESCE(?, DATABASE()) AND TABLE_NAME = ?",
            (&target.schema, &target.name),
        )
        .await?;
    let mut matching = listed.into_iter().filter(|(schema, name, ..)| {
        exact != Some(1)
            || *name == target.name && target.schema.as_ref().is_none_or(|wanted| wanted == schema)
    });
    let first = matching.next();
    if matching.next().is_some() {
        return Ok(None);
    }
    Ok(first.map(|(schema, name, kind, engine)| {
        (TableRef { schema, name }, kind, engine.unwrap_or_default())
    }))
}

pub(super) async fn table(
    connection: &mut Conn,
    target: &WriteTarget,
) -> Result<Result<UndoTable, NoUndo>, Error> {
    let Some((table, kind, engine)) = found(connection, target).await? else {
        return Ok(Err(NoUndo::Missing));
    };
    if kind != "BASE TABLE" || !engine.eq_ignore_ascii_case("InnoDB") {
        return Ok(Err(NoUndo::NotATable));
    }
    let shown: Option<(String, String)> = connection
        .query_first(format!(
            "SHOW CREATE TABLE {}",
            qualified_name(Dialect::Mysql, &table)
        ))
        .await?;
    if shown.is_none_or(|(_, definition)| definition.starts_with("CREATE TEMPORARY")) {
        return Ok(Err(NoUndo::Temporary));
    }
    let partitions: Option<u64> = connection
        .exec_first(
            "SELECT COUNT(*) FROM information_schema.PARTITIONS \
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? AND PARTITION_NAME IS NOT NULL",
            (&table.schema, &table.name),
        )
        .await?;
    if partitions.unwrap_or_default() > 0 {
        return Ok(Err(NoUndo::Partitioned));
    }
    if !sees_everything_that_fires(connection, &table).await? {
        return Ok(Err(NoUndo::Hidden));
    }
    let trigger: Option<String> = connection
        .exec_first(TRIGGER, (&table.schema, &table.name))
        .await?;
    if let Some(trigger) = trigger {
        return Ok(Err(NoUndo::Trigger(trigger)));
    }
    let cascade: Option<String> = connection
        .exec_first(
            CASCADE,
            (&table.schema, &table.name, &table.schema, &table.name),
        )
        .await?;
    if let Some(cascade) = cascade {
        return Ok(Err(NoUndo::Cascade(cascade)));
    }
    let listed: Vec<(String, String, String, Option<String>, String, u8)> = connection
        .exec(COLUMNS, (&table.schema, &table.name))
        .await?;
    let mut columns = Vec::new();
    for (name, data_type, type_name, charset, extra, key) in listed {
        let extra = extra.to_ascii_uppercase();
        if ["VIRTUAL GENERATED", "STORED GENERATED", "PERSISTENT"]
            .iter()
            .any(|marker| extra.contains(marker))
        {
            return Ok(Err(NoUndo::Generated(name)));
        }
        let data_type = data_type.to_ascii_lowercase();
        let form = if data_type == "timestamp" {
            ValueForm::Instant
        } else if READ_AS_BYTES.contains(&data_type.as_str()) {
            ValueForm::Hex(match charset.as_deref() {
                Some(charset) if data_type != "bit" => format!("_{charset} "),
                _ => String::new(),
            })
        } else if READ_AS_TEXT.contains(&data_type.as_str()) {
            ValueForm::Text
        } else {
            return Ok(Err(NoUndo::ColumnType {
                column: name,
                type_name,
            }));
        };
        columns.push(UndoColumn {
            name,
            type_name,
            key: key == 1,
            form,
        });
    }
    if !columns.iter().any(|column| column.key) {
        return Ok(Err(NoUndo::NoPrimaryKey));
    }
    let variables: Vec<(String, String)> = connection
        .query(
            "SHOW GLOBAL VARIABLES WHERE Variable_name IN \
             ('server_uuid', 'server_id', 'hostname', 'port', 'datadir')",
        )
        .await?;
    let origin = variables
        .into_iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    Ok(Ok(UndoTable {
        table,
        columns,
        origin,
    }))
}

pub(super) async fn numbered_column(
    connection: &mut Conn,
    table: &TableRef,
) -> Result<Option<String>, Error> {
    connection
        .exec_first(
            "SELECT COLUMN_NAME FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = ? \
             AND TABLE_NAME = ? AND EXTRA LIKE '%auto_increment%'",
            (&table.schema, &table.name),
        )
        .await
}

pub(super) async fn literals(
    connection: &mut Conn,
    sql: &str,
    columns: &[UndoColumn],
) -> Result<Vec<Vec<String>>, Error> {
    let rows: Vec<Row> = connection.query(sql).await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            row.unwrap()
                .into_iter()
                .zip(columns)
                .map(|(value, column)| {
                    let text = match value {
                        Value::NULL => None,
                        Value::Bytes(bytes) => Some(String::from_utf8_lossy(&bytes).into_owned()),
                        other => Some(other.as_sql(true)),
                    };
                    literal(Dialect::Mysql, &column.form, text)
                })
                .collect()
        })
        .collect())
}

pub(super) async fn unfaithful_column(
    connection: &mut Conn,
    table: &UndoTable,
    condition: &str,
) -> Result<Option<String>, Error> {
    let name = qualified_name(Dialect::Mysql, &table.table);
    for column in table
        .columns
        .iter()
        .filter(|column| column.type_name.eq_ignore_ascii_case("json"))
    {
        let value = quote_identifier(Dialect::Mysql, &column.name);
        let rewritten = format!("CAST(CAST({value} AS CHAR) AS JSON)");
        let changed: Option<u8> = connection
            .query_first(format!(
                "SELECT 1 FROM {name} WHERE ({condition}) AND NOT ({value} <=> {rewritten} \
                 AND CAST({value} AS CHAR) <=> CAST({rewritten} AS CHAR)) LIMIT 1"
            ))
            .await?;
        if changed.is_some() {
            return Ok(Some(column.name.clone()));
        }
    }
    Ok(None)
}
