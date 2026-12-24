use std::fmt;

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::{ConnectionId, RowEffect, TableRef};

pub const UNDO_ROW_LIMIT: usize = 1000;
pub const UNDO_BYTE_LIMIT: usize = 8 * 1024 * 1024;
pub const UNDO_DAYS: i64 = 7;
pub const NULL_LITERAL: &str = "NULL";

const SHOWN_CHARACTERS: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reversed {
    Update,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ValueForm {
    Text,
    Hex(String),
    Instant,
    Literal,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoColumn {
    pub name: String,
    pub type_name: String,
    pub key: bool,
    pub form: ValueForm,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoTable {
    pub table: TableRef,
    pub columns: Vec<UndoColumn>,
    pub origin: Vec<String>,
}

impl UndoTable {
    pub fn key_of(&self, row: &[String]) -> Vec<String> {
        self.columns
            .iter()
            .zip(row)
            .filter(|(column, _)| column.key)
            .map(|(_, value)| value.clone())
            .collect()
    }

    pub fn label_of(&self, row: &[String]) -> String {
        self.columns
            .iter()
            .zip(row)
            .filter(|(column, _)| column.key)
            .map(|(column, value)| format!("{}={}", column.name, shown(column, value)))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoRow {
    pub before: Option<Vec<String>>,
    pub after: Option<Vec<String>>,
}

impl UndoRow {
    pub fn either(&self) -> &[String] {
        self.before
            .as_deref()
            .or(self.after.as_deref())
            .unwrap_or_default()
    }

    pub fn effect(&self) -> RowEffect {
        match (&self.before, &self.after) {
            (None, _) => RowEffect::Inserted,
            (Some(_), None) => RowEffect::Deleted,
            (Some(_), Some(_)) => RowEffect::Updated,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capture {
    pub reversed: Reversed,
    pub target: UndoTable,
    pub rows: Vec<UndoRow>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownValue {
    pub column: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownRow {
    pub effect: RowEffect,
    pub key: String,
    pub values: Vec<ShownValue>,
}

impl Capture {
    pub fn sample(&self, limit: usize) -> Vec<ShownRow> {
        self.rows
            .iter()
            .take(limit)
            .map(|row| ShownRow {
                effect: row.effect(),
                key: self.target.label_of(row.either()),
                values: self
                    .target
                    .columns
                    .iter()
                    .enumerate()
                    .filter_map(|(index, column)| {
                        let at = |row: &Option<Vec<String>>| row.as_ref()?.get(index).cloned();
                        let (before, after) = (at(&row.before), at(&row.after));
                        let worth = !column.key && before != after;
                        worth.then(|| ShownValue {
                            column: column.name.clone(),
                            before: before.map(|before| shown(column, &before)),
                            after: after.map(|after| shown(column, &after)),
                        })
                    })
                    .collect(),
            })
            .collect()
    }
}

fn decoded(hex: &str) -> Option<String> {
    let bytes = (0..hex.len() / 2)
        .map(|at| u8::from_str_radix(hex.get(at * 2..at * 2 + 2)?, 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    String::from_utf8(bytes).ok()
}

pub fn shown(column: &UndoColumn, literal: &str) -> String {
    let readable = match &column.form {
        ValueForm::Hex(introducer) if introducer.starts_with("_utf8") => literal
            .split_once("X'")
            .and_then(|(_, hex)| decoded(hex.strip_suffix('\'')?))
            .map(|text| format!("'{text}'")),
        _ => None,
    };
    let text = readable.unwrap_or_else(|| literal.to_string());
    let text = text.replace(['\n', '\r'], " ");
    match text.char_indices().nth(SHOWN_CHARACTERS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum NoUndo {
    #[error("rows imported from a file cannot be undone")]
    Import,
    #[error("this engine has no undo yet")]
    Unsupported,
    #[error("only a single statement can be undone")]
    Script,
    #[error("only a plain UPDATE or DELETE on one table can be undone")]
    Statement,
    #[error("the statement contains a subquery")]
    Subquery,
    #[error("Raica cannot vouch for what {0}() returns a second time")]
    Function(String),
    #[error("the target is not an ordinary table")]
    NotATable,
    #[error("the table is partitioned")]
    Partitioned,
    #[error("the table takes part in inheritance")]
    Inherited,
    #[error("the table is temporary")]
    Temporary,
    #[error("the table has row level security or rules")]
    Rewritten,
    #[error("the table has no primary key")]
    NoPrimaryKey,
    #[error("the statement changes the primary key column {0}")]
    KeyChanged(String),
    #[error("a row has NULL in its primary key")]
    NullKey,
    #[error("the server does not report the key of a new row")]
    NewKey,
    #[error("the table has the trigger {0}")]
    Trigger(String),
    #[error("the foreign key {0} cascades or rewrites rows")]
    Cascade(String),
    #[error("the table replaces rows on a conflict")]
    Replacing,
    #[error("column {0} is generated")]
    Generated(String),
    #[error("column {0} is an identity column")]
    Identity(String),
    #[error("column {column} has type {type_name}, which may not be written back exactly")]
    ColumnType { column: String, type_name: String },
    #[error("column {0} holds JSON values that would lose their type when written back")]
    TypedJson(String),
    #[error("your account cannot list every trigger and foreign key of this table")]
    Hidden,
    #[error("more than {0} rows are affected")]
    TooManyRows(u64),
    #[error("the old rows are too large to keep")]
    TooLarge,
    #[error("no row matches")]
    NoRows,
    #[error("the statement changes no value")]
    Unchanged,
    #[error("the rows read beforehand are not the rows the statement changed")]
    Mismatch,
    #[error("the statement also wrote somewhere else")]
    SideEffects,
    #[error("the server does not report which tables were written")]
    Uncounted,
    #[error("the table is not found here")]
    Missing,
    #[error("the old rows could not be read: {0}")]
    Unreadable(String),
    #[error("this is not the server or database the statement ran on")]
    OtherServer,
    #[error("the table was changed since the statement ran")]
    TableChanged,
    #[error("row {0} would not read back as it was")]
    ReadBack(String),
    #[error("a session setting changes how text is sent to the server")]
    SessionSettings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    Changed,
    Gone,
    Present,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub key: String,
    pub why: Skip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct UndoId(pub Uuid);

impl UndoId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn parse(text: &str) -> Option<Self> {
        Uuid::parse_str(text).ok().map(Self)
    }
}

impl Default for UndoId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for UndoId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoRecord {
    pub id: UndoId,
    pub connection: ConnectionId,
    pub database: String,
    pub statement: String,
    pub saved_at: DateTime<Utc>,
    pub capture: Capture,
}

impl UndoRecord {
    pub fn without(mut self, restored: &Capture) -> Option<Self> {
        self.capture.rows.retain(|row| !restored.rows.contains(row));
        (!self.capture.rows.is_empty()).then_some(self)
    }
}

pub fn undo_expired(saved_at: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    now.signed_duration_since(saved_at) >= TimeDelta::days(UNDO_DAYS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str, key: bool, form: ValueForm) -> UndoColumn {
        UndoColumn {
            name: name.into(),
            type_name: "text".into(),
            key,
            form,
        }
    }

    #[test]
    fn a_sample_shows_the_key_and_only_what_changed() {
        let capture = Capture {
            reversed: Reversed::Update,
            target: UndoTable {
                table: TableRef {
                    schema: "s".into(),
                    name: "t".into(),
                },
                columns: vec![
                    column("id", true, ValueForm::Text),
                    column("name", false, ValueForm::Hex("_utf8mb4".into())),
                    column("note", false, ValueForm::Text),
                ],
                origin: Vec::new(),
            },
            rows: vec![
                UndoRow {
                    before: Some(vec![
                        "'1'".into(),
                        "_utf8mb4 X'6FC3A9'".into(),
                        "NULL".into(),
                    ]),
                    after: Some(vec!["'1'".into(), "_utf8mb4 X'78'".into(), "NULL".into()]),
                },
                UndoRow {
                    before: None,
                    after: Some(vec!["'2'".into(), "_utf8mb4 X'79'".into(), "NULL".into()]),
                },
            ],
        };
        assert_eq!(
            capture.sample(3),
            [
                ShownRow {
                    effect: RowEffect::Updated,
                    key: "id='1'".into(),
                    values: vec![ShownValue {
                        column: "name".into(),
                        before: Some("'oé'".into()),
                        after: Some("'x'".into()),
                    }],
                },
                ShownRow {
                    effect: RowEffect::Inserted,
                    key: "id='2'".into(),
                    values: vec![
                        ShownValue {
                            column: "name".into(),
                            before: None,
                            after: Some("'y'".into()),
                        },
                        ShownValue {
                            column: "note".into(),
                            before: None,
                            after: Some("NULL".into()),
                        },
                    ],
                },
            ]
        );
    }
}
