use raica_domain::{
    Engine,
    sql::{qualified_name, quote_identifier, text_literal},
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

fn literal(engine: Engine, form: Form, value: &Option<String>) -> String {
    let Some(value) = value else {
        return "NULL".to_string();
    };
    let numeric = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_digit() || "+-.eE".contains(c));
    match (engine, form) {
        (Engine::Sqlite, _) => value.clone(),
        (Engine::Mysql, Form::Number | Form::Float | Form::Bits) if numeric => value.clone(),
        (Engine::Mysql, Form::Bytes) if value.chars().all(|c| c.is_ascii_hexdigit()) => {
            format!("X'{value}'")
        }
        _ => text_literal(engine, value),
    }
}

pub fn script(plan: &Plan, comparison: &Comparison, ticks: Ticks) -> Option<String> {
    if comparison.too_many() {
        return None;
    }
    let engine = plan.engine;
    let table = qualified_name(engine, &plan.table);
    let name = |index: usize| quote_identifier(engine, &plan.columns[index].name);
    let write = |index: usize, row: &Values| literal(engine, plan.columns[index].form, &row[index]);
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
    let mut statements: Vec<String> = [deletes, updates, inserts].concat();
    if statements.is_empty() {
        return Some(String::new());
    }
    let timed = plan
        .columns
        .iter()
        .zip(&written)
        .any(|(column, written)| *written && column.form == Form::Timestamp);
    if timed {
        statements.insert(0, "SET @raica_time_zone = @@time_zone".to_string());
        statements.insert(1, "SET time_zone = '+00:00'".to_string());
        statements.push("SET time_zone = @raica_time_zone".to_string());
    }
    if inserted_zero {
        statements.insert(0, "SET @raica_sql_mode = @@sql_mode".to_string());
        statements.insert(
            1,
            "SET sql_mode = CONCAT(@@sql_mode, ',NO_AUTO_VALUE_ON_ZERO')".to_string(),
        );
        statements.push("SET sql_mode = @raica_sql_mode".to_string());
    }
    Some(
        statements
            .iter()
            .map(|statement| format!("{statement};"))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}
