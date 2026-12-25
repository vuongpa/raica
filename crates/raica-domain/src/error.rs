use thiserror::Error;

use crate::{Engine, Feature, NoUndo, SshFault};

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("{0}")]
    Connection(String),
    #[error("{0}")]
    Query(String),
    #[error("{message}")]
    QueryAt { message: String, at: ErrorAt },
    #[error("Statement cancelled")]
    Cancelled,
    #[error("Rolled back")]
    RolledBack,
    #[error("This connection is read-only")]
    ReadOnly,
    #[error("{0}")]
    Conflict(Refusal),
    #[error("{0}")]
    Refused(Refusal),
    #[error("{0}")]
    Storage(String),
}

impl Error {
    pub fn lost_connection(&self) -> bool {
        matches!(
            self,
            Error::Connection(_)
                | Error::Refused(
                    Refusal::Disconnected
                        | Refusal::ConnectTimeout(_)
                        | Refusal::Certificate { .. }
                        | Refusal::CertificateFile { .. }
                        | Refusal::MissingRootCertificate
                        | Refusal::SshTunnel { .. }
                        | Refusal::SshTarget { .. }
                )
        )
    }
}

fn feature_name(feature: Feature) -> &'static str {
    match feature {
        Feature::Writes => "changing data",
        Feature::Editing => "editing rows",
        Feature::Undo => "undo",
        Feature::Import => "importing files",
        Feature::Sessions => "listing sessions",
        Feature::AiTools => "AI tools",
    }
}

fn run_once(command: &Option<String>) -> String {
    command
        .as_ref()
        .map(|command| format!("\nRun this once in a terminal: {command}"))
        .unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorAt {
    Offset(usize),
    Line(usize),
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum Refusal {
    #[error("Choose a SQLite file first")]
    MissingSqliteFile,
    #[error("This tab has no database yet, choose one in the toolbar or run USE first")]
    NoDatabaseChosen,
    #[error("The connection no longer exists")]
    UnknownConnection,
    #[error("{} is not supported yet", .0.label())]
    UnsupportedEngine(Engine),
    #[error("{} does not support {} yet", .0.label(), feature_name(*.1))]
    Unsupported(Engine, Feature),
    #[error("Driver failure: {0}")]
    Driver(String),
    #[error("Connecting timed out after {0} seconds")]
    ConnectTimeout(u64),
    #[error("The connection was lost")]
    Disconnected,
    #[error("Column {0} is BIT and cannot be edited from the grid yet, use a SQL statement")]
    BitColumn(String),
    #[error("Column {0} holds binary data and cannot be edited from the grid yet")]
    BinaryColumn(String),
    #[error(
        "The value shown for key column {0} cannot name one row, edit this row with a SQL statement"
    )]
    InexactKey(String),
    #[error(
        "A session setting changes how keys are read. Set it back, reload the table and try again"
    )]
    SessionSettings,
    #[error("One change hit {0} rows instead of exactly 1, everything was rolled back")]
    AmbiguousChange(u64),
    #[error(
        "The table skipped a new row, through a conflict rule or a trigger, everything was rolled back"
    )]
    SkippedInsert,
    #[error(
        "Column {0} holds text that could not be decoded and would not be written back as it is"
    )]
    UndecodedText(String),
    #[error("The WHERE filter must be a single read-only condition")]
    UnsafeFilter,
    #[error("COMMIT or ROLLBACK the open transaction first")]
    OpenTransaction,
    #[error("The transaction failed, only ROLLBACK is possible")]
    FailedTransaction,
    #[error(
        "The transaction with {0} pending statement(s) is no longer open, check the data and press Rollback"
    )]
    TransactionLost(u32),
    #[error("The outcome of COMMIT is unknown, check whether the changes were saved")]
    CommitUnknown,
    #[error("This statement would commit {0} pending statement(s), COMMIT or ROLLBACK first")]
    ImplicitCommit(u32),
    #[error("{0} stays off: with it on, changes that are waiting can be committed on their own")]
    SettingKeptOff(String),
    #[error("sql_mode=ORACLE stays off: Raica cannot read statements in that mode")]
    OracleMode,
    #[error("This server is {name}. Choose {name} as the database type", name = .0.label())]
    WrongServer(Engine),
    #[error("Column {0} holds binary data and cannot be written as SQL")]
    BinaryExport(String),
    #[error("A script named {0} already exists")]
    DuplicateScriptName(String),
    #[error("The script name is empty")]
    EmptyScriptName,
    #[error("The script no longer exists")]
    UnknownScript,
    #[error("{0} was written by a newer Raica, it is left untouched")]
    NewerFile(String),
    #[error("The certificate of {host} was rejected: {fault}")]
    Certificate {
        host: String,
        fault: CertificateFault,
    },
    #[error("Could not use the certificate file {path}: {reason}")]
    CertificateFile { path: String, reason: String },
    #[error("verify-ca needs a CA certificate file")]
    MissingRootCertificate,
    #[error("The system keyring is not available: {0}")]
    KeyringUnreachable(String),
    #[error("SSH tunnel failed: {detail}{}", run_once(command))]
    SshTunnel {
        detail: String,
        command: Option<String>,
    },
    #[error("SSH works, but the SSH machine cannot reach {target}: {detail}")]
    SshTarget { target: String, detail: String },
    #[error("{0}")]
    SshSettings(SshFault),
    #[error("The statement passed the {0} s limit and was stopped")]
    ReadTooSlow(u64),
    #[error("COPY over STDIN/STDOUT is not supported, run a SELECT and export CSV")]
    ClientCopy,
    #[error("Only a query that just reads can be run again to export every row")]
    NotExportable,
    #[error("This write has to go through Safe run")]
    NeedsSafeRun,
    #[error("An import is still running, wait for it or stop it before committing")]
    ImportRunning,
    #[error(
        "Safe run opens its own transaction, remove BEGIN, COMMIT and ROLLBACK or switch to Manual commit"
    )]
    OwnTransaction,
    #[error("Run statements that cannot be rolled back separately from other writes")]
    MixedRollback,
    #[error("Table {0} does not support transactions, a write to it cannot be undone")]
    NotTransactional(String),
    #[error("The connection was lost before COMMIT, nothing was committed")]
    LostBeforeCommit,
    #[error("A statement ended the transaction by itself, check what was saved")]
    TransactionEnded,
    #[error("Undo is not possible: {0}")]
    Undo(NoUndo),
    #[error("Line {line}: {fault}")]
    CsvLine { line: u64, fault: CsvFault },
    #[error("Line {line}: {message}")]
    ImportRow { line: u64, message: String },
    #[error("The file is not the one that was previewed, choose it again")]
    CsvChanged,
    #[error("Choose a file")]
    NotAFile,
    #[error(
        "Raica cannot tell for sure that :{0} is outside quotes and comments. Write a quote inside a string as '' and keep \\ away from the closing quote."
    )]
    AmbiguousParameter(String),
    #[error("The value of :{0} holds a NUL character, which PostgreSQL text cannot store")]
    NulParameter(String),
    #[error("The session has ended or has moved on to another statement, refresh and look again")]
    SessionChanged,
    #[error("This is the session Raica uses to show the list")]
    OwnSession,
}

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum CsvFault {
    #[error("a quoted value is never closed")]
    UnterminatedQuote,
    #[error("text follows a closing quote")]
    TextAfterQuote,
    #[error("the text is not UTF-8")]
    NotUtf8,
    #[error("the row is larger than 16 MiB")]
    TooLong,
    #[error("a value holds a NUL character, which PostgreSQL cannot store")]
    NulCharacter,
    #[error("{found} values where {expected} are expected")]
    FieldCount { expected: usize, found: usize },
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum CertificateFault {
    #[error("it was not signed by a trusted certificate authority")]
    UnknownIssuer,
    #[error("it was issued for a different host name")]
    NameMismatch,
    #[error("it has expired")]
    Expired,
    #[error("it is not valid yet")]
    NotYetValid,
    #[error("it has been revoked")]
    Revoked,
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;
