mod support;

use std::{sync::Arc, thread, time::Duration};

use raica_domain::{
    Cell, ColumnKind, CommitMode, ConnectionId, ConnectionProfile, ConstraintKind, Engine, Error,
    ErrorAt, ObjectKind, Outcome, Refusal, RowChange, Session, SslMode, TransactionState,
};
use support::*;

const PASSWORD: Option<&str> = Some("raica");

fn profile() -> ConnectionProfile {
    ConnectionProfile {
        engine: Engine::Mysql,
        host: "127.0.0.1".into(),
        port: Some(53306),
        user: "root".into(),
        database: "raica".into(),
        ..Default::default()
    }
}

struct Fixture {
    schema: String,
    session: Arc<dyn Session>,
}

impl Fixture {
    fn new() -> Self {
        let session = connect(&profile(), PASSWORD).unwrap();
        let schema = format!("it_{}", ConnectionId::new().0.simple());
        for statement in [
            format!("create database {schema}"),
            format!("create table {schema}.parent (id int primary key, name text)"),
            format!(
                "create table {schema}.child (id int primary key, parent_id int, label varchar(50) not null default 'none', key child_label_idx (label), foreign key (parent_id) references {schema}.parent (id))"
            ),
            format!("create view {schema}.parent_view as select id, name from {schema}.parent"),
        ] {
            exec(&session, &statement);
        }
        Self { schema, session }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = block_on(self.session.rollback());
        let cleaner = connect(&profile(), PASSWORD).unwrap();
        exec(&cleaner, &format!("drop database {}", self.schema));
    }
}

#[test]
fn catalog_lists_functions_procedures_and_triggers() {
    let fixture = Fixture::new();
    let schema = &fixture.schema;
    for statement in [
        format!("create function {schema}.one() returns int deterministic no sql return 1"),
        format!("create procedure {schema}.tidy() select 1"),
        format!(
            "create trigger {schema}.parent_touch before update on {schema}.parent for each row set new.name = new.name"
        ),
    ] {
        exec(&fixture.session, &statement);
    }

    let found = objects(&fixture.session, schema);
    let listed: Vec<_> = found
        .iter()
        .map(|object| (object.kind, object.name.as_str(), object.detail.as_deref()))
        .collect();
    assert_eq!(
        listed,
        [
            (ObjectKind::Function, "one", None),
            (ObjectKind::Trigger, "parent_touch", Some("parent")),
            (ObjectKind::Procedure, "tidy", None),
        ]
    );

    let text = |name: &str| definition(&fixture.session, &found, name);
    assert!(text("one").contains("FUNCTION `one`"));
    assert!(text("parent_touch").contains("set new.name = new.name"));
    assert!(text("tidy").contains("PROCEDURE `tidy`"));
}

#[test]
fn catalog_lists_schema_tables_and_structure() {
    let fixture = Fixture::new();
    catalog(&fixture.session, &fixture.schema);
}

#[test]
fn reads_many_types_as_server_text() {
    let fixture = Fixture::new();
    let schema = &fixture.schema;
    exec(
        &fixture.session,
        &format!(
            "create table {schema}.types (a bigint unsigned, b decimal(30,3), c enum('happy','sad'), d datetime, e json, f varbinary(8), g blob, h int, i text, j bit(8), k tinyint(1))"
        ),
    );
    exec(
        &fixture.session,
        &format!(
            "insert into {schema}.types values (18446744073709551615, 12345678901234567890.123, 'sad', '2026-01-02 03:04:05', '{{\"a\": 1}}', x'0102', x'010203', null, '', b'101', 1)"
        ),
    );
    let result = rows(&fixture.session, &format!("select * from {schema}.types"));
    assert_eq!(
        result.rows[0],
        [
            Cell::text("18446744073709551615"),
            Cell::text("12345678901234567890.123"),
            Cell::text("sad"),
            Cell::text("2026-01-02 03:04:05"),
            Cell::text("{\"a\": 1}"),
            Cell::Binary(2),
            Cell::Binary(3),
            Cell::Null,
            Cell::text(""),
            Cell::text("5"),
            Cell::text("1"),
        ]
    );
    use ColumnKind::*;
    let kinds: Vec<ColumnKind> = result.columns.iter().map(|column| column.kind).collect();
    assert_eq!(
        kinds,
        [
            Number, Number, Text, Temporal, Json, Binary, Binary, Number, Text, Number, Number
        ]
    );
    let bits = [RowChange::Insert {
        values: vec![("j".to_string(), Cell::text("1"))],
    }];
    let refused = block_on(fixture.session.apply(&table(schema, "types"), &bits)).unwrap_err();
    assert!(refused.to_string().contains("BIT"), "{refused}");
    let shown = rows(&fixture.session, "show variables like 'version'");
    assert_eq!(shown.rows.len(), 1);
    assert!(shown.rows[0][1].as_text().is_some(), "{shown:?}");
}

#[test]
fn truncates_results() {
    let fixture = Fixture::new();
    truncation(&fixture.session, &fixture.schema);
    let schema = &fixture.schema;
    let limited = block_on(fixture.session.execute(
        None,
        &format!("select id from {schema}.parent limit 40"),
        5,
    ))
    .unwrap();
    assert!(matches!(limited.outcome, Outcome::Rows(r) if r.rows.len() == 5 && r.truncated));
    assert_eq!(
        rows(&fixture.session, &format!("select id from {schema}.parent"))
            .rows
            .len(),
        50
    );
    let several = rows(
        &fixture.session,
        &format!(
            "update {schema}.parent set name = 'n'; select 1; update {schema}.parent set name = 'm'"
        ),
    );
    assert_eq!(texts(&several, 0), ["1"]);
    let updates = exec(
        &fixture.session,
        &format!(
            "update {schema}.parent set name = 'a' where id = 1; update {schema}.parent set name = 'b' where id <= 2"
        ),
    );
    assert_eq!(updates, Outcome::Affected(2));
}

#[test]
fn runs_procedures() {
    let fixture = Fixture::new();
    let schema = &fixture.schema;
    exec(
        &fixture.session,
        &format!("create procedure {schema}.two() begin select 1 as a; select 2 as b; end"),
    );
    let result = rows(&fixture.session, &format!("call {schema}.two()"));
    assert_eq!(texts(&result, 0), ["2"]);
    assert_eq!(texts(&rows(&fixture.session, "select 3"), 0), ["3"]);
}

#[test]
fn pages_with_filter_and_sort() {
    let fixture = Fixture::new();
    paging(&fixture.session, &fixture.schema);
}

#[test]
fn applies_changes_and_rolls_back_conflicts() {
    let fixture = Fixture::new();
    apply(&fixture.session, &fixture.schema);
}

#[test]
fn enforces_read_only() {
    let fixture = Fixture::new();
    let schema = &fixture.schema;
    exec(
        &fixture.session,
        &format!(
            "create function {schema}.sneak() returns int deterministic modifies sql data begin insert into {schema}.parent values (7, 's'); return 7; end"
        ),
    );
    let drop = format!("drop table {schema}.child");
    let function = format!("select {schema}.sneak()");
    let hidden = format!("/*!50000 delete from {schema}.parent */");
    read_only(
        &profile(),
        PASSWORD,
        schema,
        &[
            "set session transaction read write",
            "set @@session.transaction_read_only = 0",
            "start transaction read write",
            &drop,
            &function,
            &hidden,
        ],
    );
}

#[test]
fn passes_errors_through() {
    let fixture = Fixture::new();
    errors(&fixture.session);
}

#[test]
fn cancels_a_running_statement() {
    let fixture = Fixture::new();
    cancel(
        &fixture.session,
        "select sleep(20)",
        Duration::from_millis(400),
    );
    let schema = &fixture.schema;
    seed(&fixture.session, schema, 1);
    let holder = connect(&profile(), PASSWORD).unwrap();
    exec(&holder, "begin");
    exec(
        &holder,
        &format!("update {schema}.parent set name = 'held' where id = 1"),
    );
    let blocked = format!("update {schema}.parent set name = 'late' where id = 1");
    cancel(&fixture.session, &blocked, Duration::from_millis(400));
    exec(&holder, "rollback");
    let kept = rows(
        &fixture.session,
        &format!("select name from {schema}.parent"),
    );
    assert_eq!(texts(&kept, 0), ["name 001"]);
    cancel(
        &fixture.session,
        "select sleep(20)",
        Duration::from_millis(5),
    );
}

#[test]
fn reconnects_after_the_server_drops_the_connection() {
    let fixture = Fixture::new();
    let id = texts(&rows(&fixture.session, "select connection_id()"), 0).remove(0);
    let killer = connect(&profile(), PASSWORD).unwrap();
    exec(&killer, &format!("kill {id}"));
    thread::sleep(Duration::from_millis(300));
    let next = rows(&fixture.session, "select connection_id()");
    assert_ne!(texts(&next, 0), [id]);
}

#[test]
fn honours_ssl_modes_and_reports_connection_failures() {
    for ssl in SslMode::ALL.into_iter().filter(|ssl| !ssl.verifies()) {
        let session = connect(&ConnectionProfile { ssl, ..profile() }, PASSWORD)
            .unwrap_or_else(|error| panic!("{ssl:?}: {error}"));
        let cipher = rows(&session, "show session status like 'Ssl_cipher'");
        assert_eq!(
            cipher.rows[0][1] == Cell::text(""),
            ssl == SslMode::Disable,
            "{ssl:?} {cipher:?}"
        );
    }
    let wrong = connect(&profile(), Some("nope")).map(|_| ());
    assert!(
        matches!(&wrong, Err(Error::Connection(message)) if message.contains("Access denied")),
        "{wrong:?}"
    );
}

#[test]
fn commits_and_rolls_back_by_hand() {
    let fixture = Fixture::new();
    manual_commit(&profile(), PASSWORD, &fixture.session, &fixture.schema);
}

#[test]
fn grid_changes_join_the_open_transaction() {
    let fixture = Fixture::new();
    manual_apply(&profile(), PASSWORD, &fixture.session, &fixture.schema);
}

#[test]
fn a_lost_connection_with_pending_work_is_reported() {
    let fixture = Fixture::new();
    lost_work(
        &profile(),
        PASSWORD,
        &fixture.session,
        &fixture.schema,
        "select connection_id()",
        "kill connection_id()",
        |killer, id| {
            exec(killer, &format!("kill {id}"));
        },
    );
}

#[test]
fn production_starts_in_safe_run() {
    production_defaults(&profile(), PASSWORD);
}

#[test]
fn counts_rows_on_demand() {
    let fixture = Fixture::new();
    counting(&fixture.session, &fixture.schema, "sleep(20) = 0");
}

#[test]
fn refuses_to_commit_pending_work_as_a_side_effect() {
    let fixture = Fixture::new();
    let (schema, session) = (&fixture.schema, &fixture.session);
    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(
        session,
        &format!("insert into {schema}.parent values (1, 'a')"),
    );
    for statement in [
        format!("create table {schema}.other (id int)"),
        format!("truncate {schema}.child"),
        "begin".to_string(),
        "set autocommit = 1".to_string(),
        format!("load index into cache {schema}.parent"),
    ] {
        assert_eq!(
            block_on(session.execute(None, &statement, 10)).unwrap_err(),
            Error::Refused(Refusal::ImplicitCommit(1)),
            "{statement}"
        );
    }
    let observer = connect(&profile(), PASSWORD).unwrap();
    let count = format!("select id from {schema}.parent");
    assert!(rows(&observer, &count).rows.is_empty());
    block_on(session.commit()).unwrap();
    exec(session, &format!("create table {schema}.other (id int)"));
    assert_eq!(session.state().transaction, TransactionState::Idle);
}

#[test]
fn a_deadlock_rollback_is_reported() {
    let fixture = Fixture::new();
    let (schema, session) = (&fixture.schema, &fixture.session);
    seed(session, schema, 2);
    let rival = connect(&profile(), PASSWORD).unwrap();
    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
    block_on(rival.set_commit_mode(CommitMode::Manual)).unwrap();
    let update = |id: u32| format!("update {schema}.parent set name = 'x' where id = {id}");
    exec(session, &update(1));
    exec(&rival, &update(2));
    let waiting = session.clone();
    let second = update(2);
    let worker = thread::spawn(move || block_on(waiting.execute(None, &second, 10)).map(drop));
    thread::sleep(Duration::from_millis(400));
    let closing = block_on(rival.execute(None, &update(1), 10)).map(drop);
    let outcomes = [worker.join().unwrap(), closing];
    let victim = match &outcomes {
        [Err(_), Ok(())] => session,
        [Ok(()), Err(_)] => &rival,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        victim.state().transaction,
        TransactionState::Lost { writes: 1 }
    );
    block_on(session.rollback()).unwrap();
    block_on(rival.rollback()).unwrap();
}

#[test]
fn lists_databases_constraints_and_referencing_tables() {
    let fixture = Fixture::new();
    references(&fixture.session, &fixture.schema);
    let schema = &fixture.schema;
    assert!(
        block_on(fixture.session.databases())
            .unwrap()
            .contains(schema)
    );
    exec(
        &fixture.session,
        &format!("create table {schema}.keyed (a int unique, b int check (b > 0))"),
    );
    let keyed = block_on(fixture.session.structure(&table(schema, "keyed"))).unwrap();
    let unique = &keyed.constraints[..];
    assert_eq!(unique.len(), 2, "{unique:?}");
    assert!(unique.iter().any(|c| c.kind == ConstraintKind::Unique));
    assert!(unique.iter().any(|c| c.kind == ConstraintKind::Check
        && c.definition.as_deref().is_some_and(|d| d.contains('>'))));
}

#[test]
fn a_chosen_schema_is_the_default_for_unqualified_names() {
    let fixture = Fixture::new();
    block_on(fixture.session.use_schema(&fixture.schema)).unwrap();
    assert_eq!(
        texts(&rows(&fixture.session, "select database()"), 0),
        std::slice::from_ref(&fixture.schema)
    );
}

#[test]
fn every_statement_runs_in_the_database_its_tab_shows() {
    let first = Fixture::new();
    let second = Fixture::new();
    let session = &first.session;
    let run = |database: Option<&str>, statement: &str| {
        block_on(session.execute(database, statement, 100)).unwrap()
    };
    for schema in [&first.schema, &second.schema] {
        run(
            None,
            &format!("insert into {schema}.parent values (1, 'kept')"),
        );
    }
    let left = |schema: &str| {
        texts(
            &rows(session, &format!("select name from {schema}.parent")),
            0,
        )
    };
    run(Some(&first.schema), "select * from parent");
    let moved = run(Some(&first.schema), &format!("use {}", second.schema));
    assert_eq!(moved.switched.as_ref(), Some(&second.schema));
    run(Some(&first.schema), "delete from parent");
    assert_eq!(left(&first.schema), Vec::<String>::new());
    assert_eq!(left(&second.schema), ["kept"]);
    assert_eq!(
        texts(&rows(session, "select database()"), 0),
        ["raica".to_string()]
    );
}

#[test]
fn exporting_every_row_reads_again_without_writing() {
    let fixture = Fixture::new();
    streaming(&fixture.session, &fixture.schema);
    let schema = &fixture.schema;
    exec(
        &fixture.session,
        &format!(
            "create function {schema}.sneaky() returns int reads sql data begin insert into {schema}.parent values (99999, 'x'); return 1; end"
        ),
    );
    let error = stream(&fixture.session, &format!("select {schema}.sneaky()"))
        .err()
        .unwrap();
    assert!(error.to_string().contains("READ ONLY"), "{error}");
    let count = format!("select id from {schema}.parent where id = 99999");
    assert!(rows(&fixture.session, &count).rows.is_empty());
    let shown = stream(&fixture.session, "show variables like 'version'").unwrap();
    assert_eq!(shown.rows.len(), 1);
}

#[test]
fn reports_the_line_of_a_syntax_error() {
    let fixture = Fixture::new();
    assert_eq!(
        failed_at(&fixture.session, "select 1,\n  2\nfrom from dual"),
        Some(ErrorAt::Line(2))
    );
}
