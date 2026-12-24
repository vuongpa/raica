use std::pin::pin;

use futures_util::TryStreamExt;
use raica_domain::{Cell, Column, ColumnKind, Outcome, ResultSet};
use tokio_postgres::{
    Client, Error, SimpleColumn, SimpleQueryMessage, SimpleQueryRow, Statement, types::Type,
};

use crate::read_only::Answer;

#[derive(Default)]
pub(super) struct Described(Vec<Column>);

impl Described {
    pub fn of(statement: &Statement) -> Self {
        Self(
            statement
                .columns()
                .iter()
                .map(|column| Column {
                    name: column.name().to_string(),
                    type_name: column.type_().name().to_string(),
                    kind: kind(column.type_()),
                })
                .collect(),
        )
    }

    fn columns(&self, sent: &[SimpleColumn]) -> Vec<Column> {
        sent.iter()
            .enumerate()
            .map(|(index, column)| {
                self.0
                    .get(index)
                    .filter(|described| described.name == column.name())
                    .cloned()
                    .unwrap_or_else(|| Column {
                        name: column.name().to_string(),
                        type_name: String::new(),
                        kind: ColumnKind::Other,
                    })
            })
            .collect()
    }
}

fn kind(data_type: &Type) -> ColumnKind {
    match data_type.name() {
        "bool" => ColumnKind::Bool,
        "int2" | "int4" | "int8" | "float4" | "float8" | "numeric" | "oid" | "money" => {
            ColumnKind::Number
        }
        "date" | "time" | "timetz" | "timestamp" | "timestamptz" | "interval" => {
            ColumnKind::Temporal
        }
        "json" | "jsonb" => ColumnKind::Json,
        "bytea" => ColumnKind::Binary,
        "text" | "varchar" | "bpchar" | "name" | "char" | "uuid" => ColumnKind::Text,
        _ => ColumnKind::Other,
    }
}

fn cells(row: &SimpleQueryRow, columns: &[Column]) -> Result<Vec<Cell>, Error> {
    columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            Ok(match row.try_get(index)? {
                None => Cell::Null,
                Some(value) => match value.strip_prefix("\\x") {
                    Some(hex) if column.kind == ColumnKind::Binary => Cell::Binary(hex.len() / 2),
                    _ => Cell::text(value),
                },
            })
        })
        .collect()
}

pub(super) async fn answer(
    client: &Client,
    script: &str,
    described: Described,
    answer: &mut Answer,
) -> Result<Option<usize>, Error> {
    let mut messages = pin!(client.simple_query_raw(script).await?);
    let mut columns = None;
    let mut received = 0;
    while let Some(message) = messages.try_next().await? {
        match message {
            SimpleQueryMessage::RowDescription(sent) => {
                let sent = described.columns(&sent);
                answer.describe(sent.clone());
                columns = Some(sent);
            }
            SimpleQueryMessage::Row(row) => {
                received += 1;
                if let Some(columns) = &columns {
                    answer.take(cells(&row, columns)?);
                }
            }
            _ => {}
        }
    }
    Ok(columns.map(|_| received))
}

pub(super) async fn read(
    client: &Client,
    script: &str,
    described: Described,
    max_rows: usize,
) -> Result<Outcome, Error> {
    let mut messages = pin!(client.simple_query_raw(script).await?);
    let mut result: Option<ResultSet> = None;
    let mut affected = 0;
    while let Some(message) = messages.try_next().await? {
        match message {
            SimpleQueryMessage::RowDescription(sent) => {
                result = Some(ResultSet {
                    columns: described.columns(&sent),
                    ..Default::default()
                });
            }
            SimpleQueryMessage::Row(row) => {
                if let Some(result) = result.as_mut() {
                    if result.rows.len() < max_rows {
                        let cells = cells(&row, &result.columns)?;
                        result.rows.push(cells);
                    } else {
                        result.truncated = true;
                    }
                }
            }
            SimpleQueryMessage::CommandComplete(count) => affected = count,
            _ => {}
        }
    }
    Ok(match result {
        Some(result) => Outcome::Rows(result),
        None => Outcome::Affected(affected),
    })
}
