use std::{sync::Arc, time::Duration};

use crate::Error;

pub const KEPT_MESSAGES: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Info,
    Notice,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerMessage {
    pub severity: Severity,
    pub code: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerMessages {
    pub kept: Vec<ServerMessage>,
    pub dropped: u64,
}

impl ServerMessages {
    pub fn push(&mut self, message: ServerMessage) {
        if self.kept.len() < KEPT_MESSAGES {
            self.kept.push(message);
        } else {
            self.dropped += 1;
        }
    }

    pub fn append(&mut self, later: ServerMessages) {
        for message in later.kept {
            self.push(message);
        }
        self.dropped += later.dropped;
    }

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty() && self.dropped == 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cell {
    Null,
    Text(Arc<str>),
    Binary(usize),
}

impl Cell {
    pub fn text(value: impl Into<Arc<str>>) -> Self {
        Cell::Text(value.into())
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Cell::Text(value) => Some(value),
            Cell::Null | Cell::Binary(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnKind {
    Number,
    Text,
    Bool,
    Temporal,
    Json,
    Binary,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    pub type_name: String,
    pub kind: ColumnKind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResultSet {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Cell>>,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Rows(ResultSet),
    Affected(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Execution {
    pub outcome: Outcome,
    pub elapsed: Duration,
    pub switched: Option<String>,
    pub messages: ServerMessages,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub error: Error,
    pub messages: ServerMessages,
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self {
            error,
            messages: ServerMessages::default(),
        }
    }
}
