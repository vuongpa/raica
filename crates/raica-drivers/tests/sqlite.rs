mod support;

use std::{fs, path::PathBuf, sync::Arc, time::Duration};

use raica_domain::{
    Cell, ColumnKind, CommitMode, ConnectionId, ConnectionProfile, ConstraintKind, Engine, Error,
    ErrorAt, ObjectKind, Outcome, Refusal, RowChange, Session, TransactionState,
};
use support::*;

const SCHEMA: &str = "main";

struct Fixture {
    path: PathBuf,
    profile: ConnectionProfile,
    session: Arc<dyn Session>,
}

impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("raica-{}.db", ConnectionId::new().0));
        fs::File::create(&path).unwrap();
        let profile = ConnectionProfile {
            engine: Engine::Sqlite,
            database: path.display().to_string(),
            ..Default::default()
        };
        let session = connect(&profile, None).unwrap();
        let fixture = Self {
            path,
            profile,
            session,
        };
        for statement in [
            "create table parent (id integer primary key, name text)",
            "create table child (id integer primary key, parent_id integer references parent, label text not null default 'none')",
            "create index child_label_idx on child (label)",
            "create view parent_view as select id, name from parent",
        ] {
            assert_eq!(exec(&fixture.session, statement), Outcome::Affected(0));
        }
        fixture
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = block_on(self.session.rollback());
        let _ = fs::remove_file(&self.path);
    }
}

#[test]
fn catalog_lists_schema_tables_and_structure() {
    let fixture = Fixture::new();
    catalog(&fixture.session, SCHEMA);
}

#[test]
fn catalog_lists_triggers() {
    let fixture = Fixture::new();
    exec(
        &fixture.session,
        "create trigger parent_touch after update on parent begin select 1; end",
    );
    let found = objects(&fixture.session, SCHEMA);
    let listed: Vec<_> = found
        .iter()
        .map(|object| (object.kind, object.name.as_str(), object.detail.as_deref()))
        .collect();
    assert_eq!(
        listed,
        [(ObjectKind::Trigger, "parent_touch", Some("parent"))]
    );
    assert!(definition(&fixture.session, &found, "parent_touch").starts_with("CREATE TRIGGER"));
}

#[test]
fn attached_databases_are_schemas() {
    let fixture = Fixture::new();
    exec(&fixture.session, "attach ':memory:' as extra");
    exec(
        &fixture.session,
        "create table extra.t (id integer primary key)",
    );
    assert_eq!(
        block_on(fixture.session.schemas()).unwrap(),
        ["main", "extra"]
    );
    assert_eq!(block_on(fixture.session.tables("extra")).unwrap().len(), 1);
}

#[test]
fn reads_values_as_text() {
    let fixture = Fixture::new();
    let result = rows(
        &fixture.session,
        "select 1 as i, 1.0 as r, 'a' as t, x'0001' as b, null as n",
    );
    assert_eq!(
        result.rows[0],
        [
            Cell::text("1"),
            Cell::text("1.0"),
            Cell::text("a"),
            Cell::Binary(2),
            Cell::Null
        ]
    );
    assert_eq!(result.columns[0].kind, ColumnKind::Number);
    assert_eq!(result.columns[3].kind, ColumnKind::Binary);
}

#[test]
fn truncates_results() {
    let fixture = Fixture::new();
    truncation(&fixture.session, SCHEMA);
}

#[test]
fn pages_with_filter_and_sort() {
    let fixture = Fixture::new();
    paging(&fixture.session, SCHEMA);
}

#[test]
fn applies_changes_and_rolls_back_conflicts() {
    let fixture = Fixture::new();
    apply(&fixture.session, SCHEMA);
}

#[test]
fn enforces_read_only() {
    let fixture = Fixture::new();
    read_only(
        &fixture.profile,
        None,
        SCHEMA,
        &["pragma query_only = off", "drop table parent", "vacuum"],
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
        "with recursive n(i) as (select 1 union all select i + 1 from n) select count(*) from n",
        Duration::from_millis(300),
    );
}

#[test]
fn refuses_missing_files() {
    let profile = ConnectionProfile {
        engine: Engine::Sqlite,
        database: "/nonexistent/raica.db".into(),
        ..Default::default()
    };
    assert!(matches!(connect(&profile, None), Err(Error::Connection(_))));
}

#[test]
fn commits_and_rolls_back_by_hand() {
    let fixture = Fixture::new();
    manual_commit(&fixture.profile, None, &fixture.session, SCHEMA);
}

#[test]
fn grid_changes_join_the_open_transaction() {
    let fixture = Fixture::new();
    manual_apply(&fixture.profile, None, &fixture.session, SCHEMA);
}

#[test]
fn production_starts_in_safe_run() {
    let fixture = Fixture::new();
    production_defaults(&fixture.profile, None);
}

#[test]
fn counts_rows_on_demand() {
    let fixture = Fixture::new();
    counting(
        &fixture.session,
        SCHEMA,
        "(with recursive n(i) as (select 1 union all select i + 1 from n) select count(*) from n) > 0",
    );
}

#[test]
fn lists_constraints_and_referencing_tables() {
    let fixture = Fixture::new();
    references(&fixture.session, SCHEMA);
    exec(
        &fixture.session,
        "create table keyed (a int, b int, unique (a, b))",
    );
    let keyed = block_on(fixture.session.structure(&table(SCHEMA, "keyed"))).unwrap();
    assert_eq!(keyed.constraints.len(), 1);
    assert_eq!(keyed.constraints[0].kind, ConstraintKind::Unique);
    assert_eq!(keyed.constraints[0].columns, ["a", "b"]);
    assert!(block_on(fixture.session.databases()).unwrap().is_empty());
}

#[test]
fn a_statement_that_rolls_the_transaction_back_is_reported() {
    let fixture = Fixture::new();
    let session = &fixture.session;
    seed(session, SCHEMA, 1);
    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(session, "insert into parent values (2, 'two')");
    assert!(
        block_on(session.execute(None, "insert or rollback into parent values (1, 'dup')", 10))
            .is_err()
    );
    assert_eq!(
        session.state().transaction,
        TransactionState::Lost { writes: 1 }
    );
    let change = RowChange::Delete {
        key: vec![("id".to_string(), Cell::text("1"))],
    };
    assert_eq!(
        block_on(session.apply(&table(SCHEMA, "parent"), &[change])).unwrap_err(),
        Error::Refused(Refusal::TransactionLost(1))
    );
    block_on(session.rollback()).unwrap();
    assert_eq!(texts(&rows(session, "select id from parent"), 0), ["1"]);
}

#[test]
fn an_interrupted_write_reports_the_lost_transaction() {
    let fixture = Fixture::new();
    let session = &fixture.session;
    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(session, "insert into parent values (1, 'one')");
    cancel_without_followup(
        session,
        "insert into parent with recursive n(i) as (select 2 union all select i + 1 from n) select i, 'x' from n",
    );
    assert_eq!(
        session.state().transaction,
        TransactionState::Lost { writes: 1 }
    );
    block_on(session.rollback()).unwrap();
    assert!(rows(session, "select id from parent").rows.is_empty());
}

#[test]
fn exporting_every_row_reads_again_without_writing() {
    let fixture = Fixture::new();
    streaming(&fixture.session, SCHEMA);
    assert_eq!(
        stream(&fixture.session, "pragma user_version = 3").err(),
        Some(Error::Refused(Refusal::NotExportable))
    );
}

#[test]
fn exporting_counts_as_activity_in_a_pending_transaction() {
    let fixture = Fixture::new();
    block_on(fixture.session.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(
        &fixture.session,
        "insert into parent (name) values ('kept')",
    );
    let limit = Duration::from_secs(1);
    std::thread::sleep(limit);
    stream(&fixture.session, "select name from parent").unwrap();
    assert_eq!(block_on(fixture.session.expire_idle(limit)).unwrap(), None);
    assert_eq!(fixture.session.state().transaction.pending_writes(), 1);
}

#[test]
fn points_at_the_byte_sqlite_complains_about() {
    let fixture = Fixture::new();
    let statement = "select 'ệ',\n  nope";
    assert_eq!(
        failed_at(&fixture.session, statement),
        statement.find("nope").map(ErrorAt::Offset)
    );
}
