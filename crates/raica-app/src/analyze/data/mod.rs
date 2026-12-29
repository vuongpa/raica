mod merge;
mod run;
mod script;

use raica_domain::{
    Dialect, Result, Session, TableRef,
    sql::{qualified_name, quote_identifier, text_literal},
};

use crate::analyze::{
    read::{grid, value},
    schema::mark,
};

pub use merge::{Comparison, LIMIT, Problem, RowDifference, Values};
pub use run::{Run, compare};
pub use script::{Ticks, script};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Text,
    Number,
    Float,
    Bits,
    Bytes,
    Timestamp,
    Literal,
    Unsupported,
}

#[derive(Clone, Debug)]
pub struct Facts {
    pub name: String,
    pub type_name: String,
    pub form: Form,
    pub generated: bool,
    pub identity_always: bool,
    pub auto_increment: bool,
    pub key_position: Option<i64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    NoPrimaryKey,
    KeysDiffer,
    KeyNotComparable(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Skip {
    OnlyInSource,
    OnlyInTarget,
    TypesDiffer(String, String),
    Generated,
    Identity,
    Unsupported(String),
}

#[derive(Clone, Debug)]
pub struct Written {
    pub name: String,
    pub form: Form,
    pub auto_increment: bool,
}

#[derive(Debug)]
pub struct Plan {
    pub dialect: Dialect,
    pub table: TableRef,
    pub columns: Vec<Written>,
    pub key: Vec<usize>,
    pub overrides_identity: bool,
    pub skipped: Vec<(String, Skip)>,
    pub source_query: String,
    pub target_query: String,
}

pub async fn prepare(
    source: &dyn Session,
    source_table: &TableRef,
    target: &dyn Session,
    target_table: &TableRef,
) -> Result<std::result::Result<Plan, Refused>> {
    let mut found = Vec::new();
    for (session, table) in [(source, source_table), (target, target_table)] {
        for setting in settings(session.engine().dialect()) {
            session.execute(None, setting, 0).await?;
        }
        found.push(facts(session, table).await?);
    }
    Ok(plan(
        source.engine().dialect(),
        source_table,
        &found[0],
        target_table,
        &found[1],
    ))
}

fn settings(dialect: Dialect) -> &'static [&'static str] {
    match dialect {
        Dialect::Postgres => &[
            "SET TimeZone = 'UTC'",
            "SET datestyle = 'ISO, YMD'",
            "SET intervalstyle = 'postgres'",
            "SET extra_float_digits = 3",
        ],
        Dialect::Mysql => &[
            "SET time_zone = '+00:00'",
            "SET SESSION sql_select_limit = 18446744073709551615",
        ],
        Dialect::Sqlite | Dialect::Oracle | Dialect::Mongo | Dialect::Redis => &[],
    }
}

fn plan(
    dialect: Dialect,
    source: &TableRef,
    source_columns: &[Facts],
    target: &TableRef,
    target_columns: &[Facts],
) -> std::result::Result<Plan, Refused> {
    let same = |left: &str, right: &str| match dialect {
        Dialect::Postgres => left == right,
        Dialect::Mysql | Dialect::Sqlite | Dialect::Oracle | Dialect::Mongo | Dialect::Redis => {
            left.eq_ignore_ascii_case(right)
        }
    };
    let keyed = |columns: &[Facts]| {
        let mut key: Vec<&Facts> = columns
            .iter()
            .filter(|column| column.key_position.is_some())
            .collect();
        key.sort_by_key(|column| column.key_position);
        key.into_iter()
            .map(|column| column.name.clone())
            .collect::<Vec<_>>()
    };
    let source_key = keyed(source_columns);
    let target_key = keyed(target_columns);
    if source_key.is_empty() || target_key.is_empty() {
        return Err(Refused::NoPrimaryKey);
    }
    let covered = target_key
        .iter()
        .all(|name| source_key.iter().any(|other| same(name, other)));
    if source_key.len() != target_key.len() || !covered {
        return Err(Refused::KeysDiffer);
    }
    let mut skipped = Vec::new();
    let mut pairs: Vec<(&Facts, &Facts)> = Vec::new();
    for column in target_columns {
        let Some(other) = source_columns
            .iter()
            .find(|other| same(&other.name, &column.name))
        else {
            skipped.push((column.name.clone(), Skip::OnlyInTarget));
            continue;
        };
        let skip = if column.generated || other.generated {
            Some(Skip::Generated)
        } else if !column.type_name.eq_ignore_ascii_case(&other.type_name) {
            Some(Skip::TypesDiffer(
                other.type_name.clone(),
                column.type_name.clone(),
            ))
        } else if column.form == Form::Unsupported {
            Some(Skip::Unsupported(column.type_name.clone()))
        } else if column.identity_always && column.key_position.is_none() {
            Some(Skip::Identity)
        } else {
            None
        };
        match skip {
            Some(skip) => skipped.push((column.name.clone(), skip)),
            None => pairs.push((other, column)),
        }
    }
    for column in source_columns {
        if !target_columns
            .iter()
            .any(|other| same(&other.name, &column.name))
        {
            skipped.push((column.name.clone(), Skip::OnlyInSource));
        }
    }
    let floats_compare_exactly = match dialect {
        Dialect::Postgres | Dialect::Sqlite | Dialect::Oracle | Dialect::Mongo | Dialect::Redis => {
            true
        }
        Dialect::Mysql => false,
    };
    let mut key = Vec::new();
    for name in &target_key {
        let position = pairs
            .iter()
            .position(|(_, column)| column.name == *name)
            .filter(|index| floats_compare_exactly || pairs[*index].1.form != Form::Float);
        match position {
            Some(index) => key.push(index),
            None => return Err(Refused::KeyNotComparable(name.clone())),
        }
    }
    let query = |table: &TableRef, names: Vec<&str>| {
        let selected: Vec<String> = names
            .iter()
            .zip(&pairs)
            .map(|(name, (_, column))| expression(dialect, column.form, name))
            .collect();
        let order: Vec<String> = key
            .iter()
            .map(|index| ordering(dialect, &selected[*index]))
            .collect();
        format!(
            "SELECT {} FROM {} ORDER BY {}",
            selected.join(", "),
            qualified_name(dialect, table),
            order.join(", ")
        )
    };
    Ok(Plan {
        dialect,
        table: target.clone(),
        source_query: query(
            source,
            pairs.iter().map(|(other, _)| other.name.as_str()).collect(),
        ),
        target_query: query(
            target,
            pairs
                .iter()
                .map(|(_, column)| column.name.as_str())
                .collect(),
        ),
        overrides_identity: pairs.iter().any(|(_, column)| column.identity_always),
        columns: pairs
            .iter()
            .map(|(_, column)| Written {
                name: column.name.clone(),
                form: column.form,
                auto_increment: column.auto_increment,
            })
            .collect(),
        key,
        skipped,
    })
}

fn expression(dialect: Dialect, form: Form, name: &str) -> String {
    let column = quote_identifier(dialect, name);
    match (dialect, form) {
        (Dialect::Postgres, _) => format!("{column}::text"),
        (Dialect::Mysql, Form::Bytes) => format!("HEX({column})"),
        (Dialect::Mysql, Form::Bits) => format!("CAST({column} + 0 AS CHAR)"),
        (Dialect::Mysql, Form::Float) => format!("CAST({column} + 0E0 AS CHAR)"),
        (Dialect::Mysql, _) => format!("CAST({column} AS CHAR)"),
        (Dialect::Sqlite, _) => format!(
            "CASE typeof({column}) \
             WHEN 'real' THEN CASE WHEN {column} = 9e999 THEN '9e999' \
             WHEN {column} = -9e999 THEN '-9e999' ELSE printf('%!.17g', {column}) END \
             WHEN 'text' THEN CASE WHEN instr(CAST({column} AS BLOB), x'00') > 0 \
             OR instr({column}, char(65533)) > 0 \
             THEN 'CAST(x''' || hex({column}) || ''' AS TEXT)' ELSE quote({column}) END \
             ELSE quote({column}) END"
        ),
        (Dialect::Oracle, _) => format!("TO_CHAR({column})"),
        (Dialect::Mongo | Dialect::Redis, _) => column.to_string(),
    }
}

fn ordering(dialect: Dialect, expression: &str) -> String {
    match dialect {
        Dialect::Postgres => format!("({expression}) COLLATE \"C\""),
        Dialect::Mysql => format!("CAST({expression} AS BINARY)"),
        Dialect::Sqlite => format!("({expression}) COLLATE BINARY"),
        Dialect::Oracle => format!("NLSSORT({expression}, 'NLS_SORT=BINARY')"),
        Dialect::Mongo | Dialect::Redis => expression.to_string(),
    }
}

async fn facts(session: &dyn Session, table: &TableRef) -> Result<Vec<Facts>> {
    match session.engine().dialect() {
        Dialect::Postgres => postgres_facts(session, table).await,
        Dialect::Mysql => mysql_facts(session, table).await,
        Dialect::Sqlite => sqlite_facts(session, table).await,
        Dialect::Oracle | Dialect::Mongo | Dialect::Redis => Ok(Vec::new()),
    }
}

async fn postgres_facts(session: &dyn Session, table: &TableRef) -> Result<Vec<Facts>> {
    session
        .execute(None, "SET search_path TO pg_catalog", 0)
        .await?;
    let relation = text_literal(Dialect::Postgres, &qualified_name(Dialect::Postgres, table));
    let rows = grid(
        session,
        &format!(
            "SELECT a.attname, format_type(a.atttypid, a.atttypmod), t.typname, \
             a.attgenerated::text, a.attidentity::text, \
             array_position(i.indkey::int2[], a.attnum) \
             FROM pg_attribute a \
             JOIN pg_type t ON t.oid = a.atttypid \
             LEFT JOIN pg_index i ON i.indrelid = a.attrelid AND i.indisprimary \
             WHERE a.attrelid = {relation}::regclass AND a.attnum > 0 AND NOT a.attisdropped \
             ORDER BY a.attnum"
        ),
    )
    .await?;
    Ok(rows
        .iter()
        .map(|row| {
            let kind = value(row, 2);
            let kind = kind.trim_start_matches('_');
            Facts {
                name: value(row, 0),
                type_name: mark(&value(row, 1), Dialect::Postgres, &table.schema),
                form: if kind == "money" || kind.starts_with("reg") {
                    Form::Unsupported
                } else {
                    Form::Text
                },
                generated: !value(row, 3).trim().is_empty(),
                identity_always: value(row, 4) == "a",
                auto_increment: false,
                key_position: value(row, 5).parse().ok(),
            }
        })
        .collect())
}

async fn mysql_facts(session: &dyn Session, table: &TableRef) -> Result<Vec<Facts>> {
    let schema = text_literal(Dialect::Mysql, &table.schema);
    let name = text_literal(Dialect::Mysql, &table.name);
    let rows = grid(
        session,
        &format!(
            "SELECT c.column_name, c.column_type, c.data_type, c.extra, s.seq_in_index \
             FROM information_schema.columns c \
             LEFT JOIN information_schema.statistics s \
             ON s.table_schema = c.table_schema AND s.table_name = c.table_name \
             AND s.column_name = c.column_name AND s.index_name = 'PRIMARY' \
             WHERE c.table_schema = {schema} AND c.table_name = {name} \
             ORDER BY c.ordinal_position"
        ),
    )
    .await?;
    Ok(rows
        .iter()
        .map(|row| {
            let extra = value(row, 3).to_ascii_uppercase();
            Facts {
                name: value(row, 0),
                type_name: value(row, 1),
                form: mysql_form(&value(row, 2).to_ascii_lowercase()),
                generated: extra.contains("VIRTUAL GENERATED")
                    || extra.contains("STORED GENERATED"),
                identity_always: false,
                auto_increment: extra.contains("AUTO_INCREMENT"),
                key_position: value(row, 4).parse().ok(),
            }
        })
        .collect())
}

fn mysql_form(data_type: &str) -> Form {
    match data_type {
        "tinyint" | "smallint" | "mediumint" | "int" | "bigint" | "decimal" | "year" => {
            Form::Number
        }
        "float" | "double" => Form::Float,
        "bit" => Form::Bits,
        "timestamp" => Form::Timestamp,
        "binary" | "varbinary" | "tinyblob" | "blob" | "mediumblob" | "longblob" | "geometry"
        | "point" | "linestring" | "polygon" | "multipoint" | "multilinestring"
        | "multipolygon" | "geomcollection" | "geometrycollection" | "vector" => Form::Bytes,
        _ => Form::Text,
    }
}

async fn sqlite_facts(session: &dyn Session, table: &TableRef) -> Result<Vec<Facts>> {
    let name = text_literal(Dialect::Sqlite, &table.name);
    let rows = grid(
        session,
        &format!(
            "SELECT name, type, hidden, pk FROM pragma_table_xinfo({name}) \
             WHERE hidden <> 1 ORDER BY cid"
        ),
    )
    .await?;
    Ok(rows
        .iter()
        .map(|row| Facts {
            name: value(row, 0),
            type_name: value(row, 1),
            form: Form::Literal,
            generated: value(row, 2) != "0",
            identity_always: false,
            auto_increment: false,
            key_position: value(row, 3).parse().ok().filter(|position| *position > 0),
        })
        .collect())
}
