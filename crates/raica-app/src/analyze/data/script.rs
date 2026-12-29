use raica_domain::{
    Dialect,
    sql::{
        MYSQL_CHARACTER_SET, MYSQL_SQL_MODE, MYSQL_TIME_ZONE, POSTGRES_ENCODING, qualified_name,
        quote_identifier, text_literal,
    },
};

use super::{Comparison, Form, Plan, RowDifference, Values};

#[derive(Clone, Copy, Debug)]
pub struct Ticks {
    pub insert: bool,
    pub update: bool,
    pub delete: bool,
}

impl Default for Ticks {
    fn default() -> Self {
        Ticks {
            insert: true,
            update: true,
            delete: false,
        }
    }
}

fn literal(dialect: Dialect, form: Form, value: &Option<String>) -> String {
    let Some(value) = value else {
        return "NULL".to_string();
    };
    let numeric = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_digit() || "+-.eE".contains(c));
    match (dialect, form) {
        (Dialect::Sqlite, _) => value.clone(),
        (Dialect::Mysql, Form::Number | Form::Float | Form::Bits) if numeric => value.clone(),
        (Dialect::Mysql, Form::Bytes) if value.chars().all(|c| c.is_ascii_hexdigit()) => {
            format!("X'{value}'")
        }
        (Dialect::Oracle, Form::Number | Form::Float | Form::Bits) if numeric => value.clone(),
        (Dialect::Oracle, Form::Bytes) if value.chars().all(|c| c.is_ascii_hexdigit()) => {
            format!("HEXTORAW('{value}')")
        }
        (
            Dialect::Postgres | Dialect::Mysql | Dialect::Oracle | Dialect::Mongo | Dialect::Redis,
            _,
        ) => text_literal(dialect, value),
    }
}

pub fn script(plan: &Plan, comparison: &Comparison, ticks: Ticks) -> Option<String> {
    if comparison.too_many() {
        return None;
    }
    let dialect = plan.dialect;
    let table = qualified_name(dialect, &plan.table);
    let name = |index: usize| quote_identifier(dialect, &plan.columns[index].name);
    let write =
        |index: usize, row: &Values| literal(dialect, plan.columns[index].form, &row[index]);
    let assign = |index: usize, row: &Values| format!("{} = {}", name(index), write(index, row));
    let place = |row: &Values| {
        let terms: Vec<String> = plan.key.iter().map(|index| assign(*index, row)).collect();
        terms.join(" AND ")
    };
    let mut deletes = Vec::new();
    let mut updates = Vec::new();
    let mut inserts = Vec::new();
    let mut inserted_zero = false;
    let mut written = vec![false; plan.columns.len()];
    for difference in &comparison.rows {
        match difference {
            RowDifference::Extra(row) if ticks.delete => {
                deletes.push(format!("DELETE FROM {table} WHERE {}", place(row)));
            }
            RowDifference::Changed { source, target } if ticks.update => {
                let changed: Vec<usize> = (0..plan.columns.len())
                    .filter(|index| source[*index] != target[*index])
                    .collect();
                let set: Vec<String> = changed.iter().map(|index| assign(*index, source)).collect();
                changed.iter().for_each(|index| written[*index] = true);
                updates.push(format!(
                    "UPDATE {table} SET {} WHERE {}",
                    set.join(", "),
                    place(target)
                ));
            }
            RowDifference::Missing(row) if ticks.insert => {
                let columns: Vec<String> = (0..plan.columns.len()).map(name).collect();
                let values: Vec<String> = (0..plan.columns.len())
                    .map(|index| write(index, row))
                    .collect();
                written.fill(true);
                inserted_zero |=
                    plan.columns.iter().zip(row).any(|(column, value)| {
                        column.auto_increment && value.as_deref() == Some("0")
                    });
                let overriding = match plan.overrides_identity {
                    true => " OVERRIDING SYSTEM VALUE",
                    false => "",
                };
                inserts.push(format!(
                    "INSERT INTO {table} ({}){overriding} VALUES ({})",
                    columns.join(", "),
                    values.join(", ")
                ));
            }
            _ => {}
        }
    }
    let statements: Vec<String> = [deletes, updates, inserts].concat();
    if statements.is_empty() {
        return Some(String::new());
    }
    let timed = plan.columns.iter().enumerate().any(|(index, column)| {
        column.form == Form::Timestamp && (written[index] || plan.key.contains(&index))
    });
    Some(
        kept_as_meant(dialect, statements, timed, inserted_zero)
            .iter()
            .map(|statement| format!("{statement};"))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

fn kept_as_meant(
    dialect: Dialect,
    mut statements: Vec<String>,
    timed: bool,
    inserted_zero: bool,
) -> Vec<String> {
    let beyond_ascii = !statements.iter().all(|statement| statement.is_ascii());
    let escaped = statements.iter().any(|statement| statement.contains('\\'));
    let mut around = |before: &[&str], after: &str| {
        statements.splice(0..0, before.iter().map(|line| line.to_string()));
        statements.push(after.to_string());
    };
    match dialect {
        Dialect::Mysql => {
            if timed {
                around(
                    &[MYSQL_TIME_ZONE.save, "SET time_zone = '+00:00'"],
                    MYSQL_TIME_ZONE.restore,
                );
            }
            if escaped || inserted_zero {
                let wanted = match inserted_zero {
                    true => {
                        "SET sql_mode = CONCAT_WS(',', NULLIF(REPLACE(@@sql_mode, \
                         'NO_BACKSLASH_ESCAPES', ''), ''), 'NO_AUTO_VALUE_ON_ZERO')"
                    }
                    false => "SET sql_mode = REPLACE(@@sql_mode, 'NO_BACKSLASH_ESCAPES', '')",
                };
                around(&[MYSQL_SQL_MODE.save, wanted], MYSQL_SQL_MODE.restore);
            }
            if beyond_ascii {
                around(
                    &[MYSQL_CHARACTER_SET.save, "SET NAMES utf8mb4"],
                    MYSQL_CHARACTER_SET.restore,
                );
            }
        }
        Dialect::Postgres if beyond_ascii => {
            around(
                &[POSTGRES_ENCODING.save, "SET client_encoding = 'UTF8'"],
                POSTGRES_ENCODING.restore,
            );
        }
        Dialect::Postgres | Dialect::Sqlite | Dialect::Oracle | Dialect::Mongo | Dialect::Redis => {
        }
    }
    statements
}
