use std::error::Error as _;

use raica_domain::{Error, ErrorAt, Refusal};
use tokio_postgres::error::{ErrorPosition, SqlState};

fn describe(error: &tokio_postgres::Error) -> String {
    if let Some(database) = error.as_db_error() {
        let mut message = database.message().to_string();
        if let Some(detail) = database.detail() {
            message.push_str(&format!("\nDETAIL: {detail}"));
        }
        if let Some(hint) = database.hint() {
            message.push_str(&format!("\nHINT: {hint}"));
        }
        return message;
    }
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(&format!(": {cause}"));
        source = cause.source();
    }
    message
}

pub(super) fn connection(error: tokio_postgres::Error) -> Error {
    Error::Connection(describe(&error))
}

pub(super) fn query(error: tokio_postgres::Error, read_only: bool) -> Error {
    if read_only && error.code() == Some(&SqlState::READ_ONLY_SQL_TRANSACTION) {
        Error::ReadOnly
    } else if error.code() == Some(&SqlState::T_R_STATEMENT_COMPLETION_UNKNOWN) {
        Error::Refused(Refusal::CommitUnknown)
    } else if error.is_closed() {
        connection(error)
    } else {
        Error::Query(describe(&error))
    }
}

pub(super) fn located(
    failure: Error,
    position: Option<&ErrorPosition>,
    sent: &str,
    base: usize,
) -> Error {
    match (failure, position) {
        (Error::Query(message), Some(ErrorPosition::Original(position))) => {
            let offset = sent
                .char_indices()
                .nth((*position as usize).saturating_sub(1))
                .map_or(sent.len(), |(offset, _)| offset);
            Error::QueryAt {
                message,
                at: ErrorAt::Offset(base + offset),
            }
        }
        (failure, _) => failure,
    }
}
