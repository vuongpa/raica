mod support;

use std::{
    net::TcpListener,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use raica_domain::{
    Cell, ColumnKind, CommitMode, ConnectionId, ConnectionProfile, ConstraintKind, Engine, Error,
    ErrorAt, ObjectKind, Outcome, PageRequest, Refusal, RowChange, Session, SslMode, TableKind,
    TransactionState,
};
use support::*;

const PASSWORD: Option<&str> = Some("raica");

fn profile() -> ConnectionProfile {
    ConnectionProfile {
        engine: Engine::Postgres,
        host: "127.0.0.1".into(),
        port: Some(55433),
        user: "postgres".into(),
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
            format!("create schema {schema}"),
            format!("create table {schema}.parent (id int primary key, name text)"),
            format!(
                "create table {schema}.child (id int primary key, parent_id int references {schema}.parent (id), label text not null default 'none')"
            ),
            format!("create index child_label_idx on {schema}.child (label)"),
            format!("create view {schema}.parent_view as select id, name from {schema}.parent"),
        ] {
            assert_eq!(exec(&session, &statement), Outcome::Affected(0));
        }
        Self { schema, session }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = block_on(self.session.rollback());
        let cleaner = connect(&profile(), PASSWORD).unwrap();
        exec(&cleaner, &format!("drop schema {} cascade", self.schema));
    }
}

#[test]
fn catalog_lists_functions_sequences_triggers_and_types() {
    let fixture = Fixture::new();
    let schema = &fixture.schema;
    for statement in [
        format!("create function {schema}.pick(a int) returns int language sql as 'select a'"),
        format!("create function {schema}.pick(a text) returns text language sql as 'select a'"),
        format!("create procedure {schema}.tidy() language sql as 'select 1'"),
        format!("create sequence {schema}.counter start 5 increment 2"),
        format!(
            "create function {schema}.touch() returns trigger language plpgsql as 'begin return new; end'"
        ),
        format!(
            "create trigger parent_touch before update on {schema}.parent for each row execute function {schema}.touch()"
        ),
        format!("create type {schema}.mood as enum ('calm', 'it''s')"),
        format!("create domain {schema}.positive as int not null default 1 check (value > 0)"),
        format!("create type {schema}.pair as (a int, b text)"),
        format!("create type {schema}.span as range (subtype = int4)"),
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
            (ObjectKind::Sequence, "counter", None),
            (ObjectKind::Type, "mood", Some("enum")),
            (ObjectKind::Type, "pair", Some("composite")),
            (ObjectKind::Trigger, "parent_touch", Some("parent")),
            (ObjectKind::Function, "pick", Some("a integer")),
            (ObjectKind::Function, "pick", Some("a text")),
            (ObjectKind::Type, "positive", Some("domain")),
            (ObjectKind::Type, "span", Some("range")),
            (ObjectKind::Procedure, "tidy", Some("")),
            (ObjectKind::Function, "touch", Some("")),
        ]
    );

    let text = |name: &str| definition(&fixture.session, &found, name);
    assert!(text("counter").contains("INCREMENT BY 2"));
    assert!(text("counter").contains("START WITH 5"));
    assert!(text("mood").ends_with("AS ENUM ('calm', 'it''s')"));
    assert!(text("pair").ends_with("AS (a integer, b text)"));
    assert!(text("parent_touch").starts_with("CREATE TRIGGER parent_touch"));
    assert!(text("pick").contains("select a"));
    assert!(text("positive").contains("NOT NULL DEFAULT 1 CONSTRAINT"));
    assert!(text("span").ends_with("AS RANGE (SUBTYPE = integer)"));
    assert!(text("tidy").contains("PROCEDURE"));
}

#[test]
fn catalog_lists_schema_tables_and_structure() {
    let fixture = Fixture::new();
    catalog(&fixture.session, &fixture.schema);
    let schema = &fixture.schema;
    exec(
        &fixture.session,
        &format!("create materialized view {schema}.zz as select 1 as one"),
    );
    exec(
        &fixture.session,
        &format!(
            "create table {schema}.zzz (a int generated always as identity, b int, c int, d int generated always as (b + 1) stored, primary key (c, b) include (a))"
        ),
    );
    let tables = block_on(fixture.session.tables(schema)).unwrap();
    assert!(tables.iter().any(|t| t.kind == TableKind::MaterializedView));
    let structure = block_on(fixture.session.structure(&table(schema, "zzz"))).unwrap();
    assert_eq!(structure.primary_key(), ["b", "c"]);
    assert_eq!(structure.indexes[0].columns, ["c", "b"]);
    assert!(
        structure
            .ddl
            .unwrap()
            .contains("GENERATED ALWAYS AS IDENTITY")
    );
}

#[test]
fn reads_many_types_as_server_text() {
    let fixture = Fixture::new();
    let schema = &fixture.schema;
    exec(
        &fixture.session,
        &format!("create type {schema}.mood as enum ('happy', 'sad')"),
    );
    let result = rows(
        &fixture.session,
        &format!(
            "select true, 12345678901234567890.123::numeric, '{{1,2}}'::int[], '{{\"a\": 1}}'::jsonb, 'sad'::{schema}.mood, '2026-01-02 03:04:05+00'::timestamptz, '\\x0102'::bytea, null::int, ''::text, gen_random_uuid()"
        ),
    );
    let row = &result.rows[0];
    assert_eq!(row[0], Cell::text("t"));
    assert_eq!(row[1], Cell::text("12345678901234567890.123"));
    assert_eq!(row[2], Cell::text("{1,2}"));
    assert_eq!(row[3], Cell::text("{\"a\": 1}"));
    assert_eq!(row[4], Cell::text("sad"));
    assert!(row[5].as_text().unwrap().starts_with("2026-01-0"));
    assert_eq!(row[6], Cell::Binary(2));
    assert_eq!(row[7], Cell::Null);
    assert_eq!(row[8], Cell::text(""));
    let kinds: Vec<ColumnKind> = result.columns.iter().map(|column| column.kind).collect();
    use ColumnKind::*;
    assert_eq!(
        kinds,
        [
            Bool, Number, Other, Json, Other, Temporal, Binary, Number, Text, Text
        ]
    );
    assert_eq!(result.columns[4].type_name, "mood");
    let shown = rows(&fixture.session, "show server_version");
    assert_eq!(shown.rows.len(), 1);
    let returned = rows(
        &fixture.session,
        &format!("insert into {schema}.parent values (1, 'a') returning *"),
    );
    assert_eq!(returned.rows, [[Cell::text("1"), Cell::text("a")]]);
    assert_eq!(returned.columns[0].type_name, "int4");
}

#[test]
fn truncates_results() {
    let fixture = Fixture::new();
    truncation(&fixture.session, &fixture.schema);
    let huge = block_on(
        fixture
            .session
            .execute(None, "select generate_series(1, 2000000000)", 5),
    )
    .unwrap();
    assert!(huge.elapsed < Duration::from_secs(5));
    exec(&fixture.session, "begin");
    exec(&fixture.session, "set local application_name = 'inside'");
    let nested = block_on(
        fixture
            .session
            .execute(None, "select generate_series(1, 100)", 5),
    )
    .unwrap();
    assert!(matches!(nested.outcome, Outcome::Rows(r) if r.rows.len() == 5 && r.truncated));
    let name = rows(&fixture.session, "show application_name");
    assert_eq!(texts(&name, 0), ["inside"]);
    exec(&fixture.session, "rollback");
    let many = block_on(fixture.session.execute(
        None,
        "select 1; select generate_series(1, 100000)",
        3,
    ))
    .unwrap();
    assert!(matches!(many.outcome, Outcome::Rows(r) if r.rows.len() == 3 && r.truncated));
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
            "create function {schema}.sneak() returns int language sql as 'insert into {schema}.parent values (7, ''s'') returning id'"
        ),
    );
    let drop = format!("drop table {schema}.parent cascade");
    let function = format!("select {schema}.sneak()");
    read_only(
        &profile(),
        PASSWORD,
        schema,
        &[
            "set default_transaction_read_only = off",
            "begin read write",
            "reset all",
            "select set_config('default_transaction_read_only', 'off', false)",
            r#"select "set_config"('default_transaction_read_only', 'off', false)"#,
            r#"select pg_catalog."set_config"('default_transaction_read_only', 'off', false)"#,
            &drop,
            &function,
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
        "select pg_sleep(20)",
        Duration::from_millis(400),
    );
    cancel(
        &fixture.session,
        "select pg_sleep(20)",
        Duration::from_millis(5),
    );
}

#[test]
fn reconnects_after_the_server_drops_the_connection() {
    let fixture = Fixture::new();
    let pid = rows(&fixture.session, "select pg_backend_pid()");
    let pid = texts(&pid, 0).remove(0);
    let killer = connect(&profile(), PASSWORD).unwrap();
    rows(&killer, &format!("select pg_terminate_backend({pid})"));
    thread::sleep(Duration::from_millis(300));
    let next = rows(&fixture.session, "select pg_backend_pid()");
    assert_ne!(texts(&next, 0), [pid]);
}

#[test]
fn honours_ssl_modes_and_reports_connection_failures() {
    for ssl in SslMode::ALL.into_iter().filter(|ssl| !ssl.verifies()) {
        let result = connect(&ConnectionProfile { ssl, ..profile() }, PASSWORD);
        match result {
            Ok(session) => assert_eq!(texts(&rows(&session, "select 1"), 0), ["1"]),
            Err(error) => assert_eq!(ssl, SslMode::Require, "{error}"),
        }
    }
    let wrong = connect(&profile(), Some("nope")).map(|_| ());
    assert!(
        matches!(&wrong, Err(Error::Connection(message)) if message.contains("password")),
        "{wrong:?}"
    );
    let closed = ConnectionProfile {
        port: Some(1),
        ..profile()
    };
    assert!(matches!(
        connect(&closed, PASSWORD).map(|_| ()),
        Err(Error::Connection(_))
    ));
}

#[test]
fn times_out_when_the_server_never_answers() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let silent = ConnectionProfile {
        port: Some(listener.local_addr().unwrap().port()),
        ..profile()
    };
    let started = Instant::now();
    let result = connect(&silent, PASSWORD).map(|_| ());
    assert!(
        matches!(result, Err(Error::Refused(Refusal::ConnectTimeout(_)))),
        "{result:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(12));
}

#[test]
fn refuses_client_side_copy_and_stays_connected() {
    let fixture = Fixture::new();
    let schema = &fixture.schema;
    for statement in [
        format!("copy {schema}.parent from stdin"),
        format!("copy {schema}.parent to stdout"),
    ] {
        assert!(block_on(fixture.session.execute(None, &statement, 10)).is_err());
        assert_eq!(texts(&rows(&fixture.session, "select 1"), 0), ["1"]);
    }
    let plan = rows(&fixture.session, "explain select 1");
    assert_eq!(plan.columns[0].name, "QUERY PLAN");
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
        "select pg_backend_pid()",
        "select pg_terminate_backend(pg_backend_pid())",
        |killer, pid| {
            rows(killer, &format!("select pg_terminate_backend({pid})"));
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
    counting(
        &fixture.session,
        &fixture.schema,
        "pg_sleep(20) is not null",
    );
}

#[test]
fn a_failed_statement_keeps_the_transaction_honest() {
    let fixture = Fixture::new();
    let (schema, session) = (&fixture.schema, &fixture.session);
    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();

    assert!(block_on(session.execute(None, "selec 1", 10)).is_err());
    assert_eq!(session.state().transaction, TransactionState::Idle);
    assert!(block_on(session.execute(None, "vacuum", 10)).is_err());
    assert_eq!(session.state().transaction, TransactionState::Idle);

    exec(
        session,
        &format!("insert into {schema}.parent values (1, 'a')"),
    );
    let bad_filter = PageRequest {
        table: table(schema, "parent"),
        filter: Some("no_such_column = 1".into()),
        sort: Vec::new(),
        offset: 0,
        limit: 5,
    };
    assert!(block_on(session.fetch_page(&bad_filter)).is_err());
    assert!(block_on(session.count_rows(&bad_filter)).is_err());
    assert!(block_on(session.structure(&table(schema, "missing"))).is_err());
    assert_eq!(
        session.state().transaction,
        TransactionState::Open { writes: 1 }
    );

    assert!(block_on(session.execute(None, "select * from nope", 10)).is_err());
    assert_eq!(
        session.state().transaction,
        TransactionState::Failed { writes: 1 }
    );
    let failed = Error::Refused(Refusal::FailedTransaction);
    assert_eq!(block_on(session.commit()).unwrap_err(), failed);
    let change = RowChange::Delete {
        key: vec![("id".to_string(), Cell::text("1"))],
    };
    assert_eq!(
        block_on(session.apply(&table(schema, "parent"), &[change])).unwrap_err(),
        failed
    );
    block_on(session.rollback()).unwrap();
    assert_eq!(session.state().transaction, TransactionState::Idle);
    assert!(
        rows(session, &format!("select id from {schema}.parent"))
            .rows
            .is_empty()
    );
}

#[test]
fn cancelling_what_is_waiting_leaves_the_running_statement_alone() {
    let fixture = Fixture::new();
    let (schema, session) = (&fixture.schema, &fixture.session);
    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(
        session,
        &format!("insert into {schema}.parent values (1, 'a')"),
    );
    let start = |statement: &str| {
        let session = session.clone();
        let statement = statement.to_string();
        let worker = thread::spawn(move || block_on(session.execute(None, &statement, 10)));
        thread::sleep(Duration::from_millis(400));
        worker
    };
    let running = start("select pg_sleep(3)");
    let waiting = start("select 1");
    block_on(session.cancel()).unwrap();
    assert_eq!(waiting.join().unwrap().unwrap_err(), Error::Cancelled);
    assert!(running.join().unwrap().is_ok());
    assert_eq!(
        session.state().transaction,
        TransactionState::Open { writes: 1 }
    );
    block_on(session.rollback()).unwrap();
}

#[test]
fn cancelling_inside_a_transaction_leaves_it_failed() {
    let fixture = Fixture::new();
    let (schema, session) = (&fixture.schema, &fixture.session);
    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(
        session,
        &format!("insert into {schema}.parent values (1, 'a')"),
    );
    cancel_without_followup(session, "select pg_sleep(20)");
    assert_eq!(
        session.state().transaction,
        TransactionState::Failed { writes: 1 }
    );
    block_on(session.rollback()).unwrap();
}

#[test]
fn isolation_can_still_be_chosen_after_begin() {
    let fixture = Fixture::new();
    let session = &fixture.session;
    exec(session, "begin");
    exec(session, "set transaction isolation level serializable");
    assert_eq!(
        texts(&rows(session, "show transaction_isolation"), 0),
        ["serializable"]
    );
    exec(session, "rollback");
}

#[test]
fn a_chosen_schema_survives_reconnecting_and_rolling_back() {
    let fixture = Fixture::new();
    let (schema, session) = (&fixture.schema, &fixture.session);
    block_on(session.use_schema(schema)).unwrap();
    let current = || texts(&rows(session, "select current_schema()"), 0).remove(0);
    assert_eq!(current(), *schema);
    let pid = texts(&rows(session, "select pg_backend_pid()"), 0).remove(0);
    let killer = connect(&profile(), PASSWORD).unwrap();
    rows(&killer, &format!("select pg_terminate_backend({pid})"));
    thread::sleep(Duration::from_millis(300));
    assert_eq!(current(), *schema);
    exec(session, "begin");
    block_on(session.use_schema("public")).unwrap();
    block_on(session.rollback()).unwrap();
    assert_eq!(current(), "public");
}

#[test]
fn lists_databases_only_when_asked_to_show_all() {
    let session = connect(&profile(), PASSWORD).unwrap();
    assert_eq!(block_on(session.databases()).unwrap(), ["raica"]);
    let all = connect(
        &ConnectionProfile {
            show_all_databases: true,
            ..profile()
        },
        PASSWORD,
    )
    .unwrap();
    let databases = block_on(all.databases()).unwrap();
    assert_eq!(databases[0], "raica");
    assert!(databases.contains(&"postgres".to_string()));
    let other = connect(&profile().for_database("postgres"), PASSWORD).unwrap();
    assert_eq!(
        texts(&rows(&other, "select current_database()"), 0),
        ["postgres"]
    );
}

#[test]
fn lists_constraints_and_referencing_tables() {
    let fixture = Fixture::new();
    references(&fixture.session, &fixture.schema);
    let schema = &fixture.schema;
    exec(
        &fixture.session,
        &format!("create table {schema}.keyed (a int unique, b int check (b > 0))"),
    );
    let keyed = block_on(fixture.session.structure(&table(schema, "keyed"))).unwrap();
    let kinds: Vec<ConstraintKind> = keyed.constraints.iter().map(|c| c.kind).collect();
    assert_eq!(kinds.len(), 2);
    assert!(kinds.contains(&ConstraintKind::Unique));
    assert!(kinds.contains(&ConstraintKind::Check));
    assert!(keyed.ddl.unwrap().contains("CHECK"));
}

#[test]
fn a_connection_lost_during_commit_is_reported_as_unknown() {
    let fixture = Fixture::new();
    let (schema, session) = (&fixture.schema, &fixture.session);
    for statement in [
        format!("create table {schema}.doomed (id int primary key)"),
        format!(
            "create function {schema}.die() returns trigger language plpgsql as $$ begin perform pg_terminate_backend(pg_backend_pid()); perform pg_sleep(1); return new; end $$"
        ),
        format!(
            "create constraint trigger die after insert on {schema}.doomed deferrable initially deferred for each row execute function {schema}.die()"
        ),
    ] {
        exec(session, &statement);
    }
    let doomed = table(schema, "doomed");
    let insert = [RowChange::Insert {
        values: vec![("id".to_string(), Cell::text("1"))],
    }];
    let unknown = Error::Refused(Refusal::CommitUnknown);
    assert_eq!(
        block_on(session.apply(&doomed, &insert)).unwrap_err(),
        unknown
    );
    assert_eq!(session.state().transaction, TransactionState::Idle);

    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(session, &format!("insert into {schema}.doomed values (2)"));
    assert_eq!(block_on(session.commit()).unwrap_err(), unknown);
    assert_eq!(
        session.state().transaction,
        TransactionState::Unknown { writes: 1 }
    );
    assert_eq!(
        block_on(session.execute(None, "select 1", 1)).unwrap_err(),
        unknown
    );
    block_on(session.rollback()).unwrap();
    assert_eq!(session.state().transaction, TransactionState::Idle);
    assert!(
        rows(session, &format!("select id from {schema}.doomed"))
            .rows
            .is_empty()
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
            "create function {schema}.sneaky() returns int language sql as 'insert into {schema}.parent values (99999, ''x'') returning id'"
        ),
    );
    let hidden = format!("select {schema}.sneaky()");
    let count = format!("select id from {schema}.parent where id = 99999");
    let error = stream(&fixture.session, &hidden).err().unwrap();
    assert!(error.to_string().contains("read-only"), "{error}");
    block_on(fixture.session.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(
        &fixture.session,
        &format!("delete from {schema}.parent where id = 1"),
    );
    let error = stream(&fixture.session, &hidden).err().unwrap();
    assert!(error.to_string().contains("read-only"), "{error}");
    exec(
        &fixture.session,
        &format!("delete from {schema}.parent where id = 2"),
    );
    block_on(fixture.session.commit()).unwrap();
    assert!(rows(&fixture.session, &count).rows.is_empty());
    let shown = stream(&fixture.session, "show server_version").unwrap();
    assert_eq!(shown.rows.len(), 1);
}

#[test]
fn points_at_the_byte_the_server_complains_about() {
    let fixture = Fixture::new();
    for (statement, word) in [
        ("select 1,\n  nope from pg_class", "nope"),
        ("/* ệ */ select 'ệ' as a, nope", "nope"),
        ("update pg_class set nope = 1", "nope"),
        ("create tabel x()", "tabel"),
    ] {
        assert_eq!(
            failed_at(&fixture.session, statement),
            statement.find(word).map(ErrorAt::Offset),
            "{statement}"
        );
    }
}
