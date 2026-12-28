mod support;

use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use raica_domain::{
    Cell, CommitMode, ConnectionId, ConnectionProfile, Engine, Environment, Error, Impact, Outcome,
    Refusal, RowChange, RowEffect, SafeRun, Session, TransactionState, Uncounted, Verdict, Work,
    sql::Dialect,
};
use support::*;

const ENGINES: [Engine; 3] = [Engine::Postgres, Engine::Mysql, Engine::Sqlite];

const HOLD: Duration = Duration::from_secs(20);

struct Bench {
    engine: Engine,
    password: Option<&'static str>,
    profile: ConnectionProfile,
    schema: String,
    plain: Arc<dyn Session>,
    prod: Arc<dyn Session>,
    file: Option<PathBuf>,
}

impl Bench {
    fn new(engine: Engine) -> Self {
        let id = ConnectionId::new().0.simple().to_string();
        let server = |port, user: &str| ConnectionProfile {
            engine,
            host: "127.0.0.1".into(),
            port: Some(port),
            user: user.into(),
            database: "raica".into(),
            ..Default::default()
        };
        let (profile, password, schema, file) = match engine.dialect() {
            Dialect::Postgres => (
                server(55433, "postgres"),
                Some("raica"),
                format!("sr_{id}"),
                None,
            ),
            Dialect::Mysql => (
                server(53306, "root"),
                Some("raica"),
                format!("sr_{id}"),
                None,
            ),
            Dialect::Sqlite => {
                let path = std::env::temp_dir().join(format!("raica-{id}.db"));
                fs::File::create(&path).unwrap();
                let profile = ConnectionProfile {
                    engine,
                    database: path.display().to_string(),
                    ..Default::default()
                };
                (profile, None, "main".to_string(), Some(path))
            }
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
        };
        let plain = connect(&profile, password).unwrap();
        match engine.dialect() {
            Dialect::Postgres => {
                exec(&plain, &format!("create schema {schema}"));
            }
            Dialect::Mysql => {
                exec(&plain, &format!("create database {schema}"));
            }
            Dialect::Sqlite => {}
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
        }
        let prod = connect(
            &ConnectionProfile {
                environment: Environment::Prod,
                ..profile.clone()
            },
            password,
        )
        .unwrap();
        let bench = Self {
            engine,
            password,
            profile,
            schema,
            plain,
            prod,
            file,
        };
        for statement in [
            "create table {s}.parent (id int primary key, name varchar(100))",
            "create table {s}.child (id int primary key, parent_id int, foreign key (parent_id) references {p}parent (id) on delete cascade)",
            "insert into {s}.parent values (1, 'one'), (2, 'two'), (3, 'three')",
            "insert into {s}.child values (10, 1), (11, 1), (12, 2)",
        ] {
            exec(&bench.plain, &bench.sql(statement));
        }
        bench
    }

    fn sql(&self, template: &str) -> String {
        let qualified = match self.engine.dialect() {
            Dialect::Sqlite => String::new(),
            _ => format!("{}.", self.schema),
        };
        template
            .replace("{s}", &self.schema)
            .replace("{p}", &qualified)
    }

    fn connect(&self) -> Arc<dyn Session> {
        connect(&self.profile, self.password).unwrap()
    }

    fn start(&self, statements: &[&str]) -> Result<Arc<dyn SafeRun>, Error> {
        self.start_for(statements, HOLD)
    }

    fn start_for(&self, statements: &[&str], hold: Duration) -> Result<Arc<dyn SafeRun>, Error> {
        let script = statements.iter().map(|one| self.sql(one)).collect();
        block_on(self.prod.safe_run(None, Work::Script(script), 100, hold))
    }

    fn names(&self) -> Vec<String> {
        let result = rows(
            &self.plain,
            &self.sql("select name from {s}.parent order by id"),
        );
        texts(&result, 0)
    }

    fn children(&self) -> usize {
        rows(&self.plain, &self.sql("select id from {s}.child"))
            .rows
            .len()
    }

    fn label(&self, name: &str) -> String {
        match self.engine.dialect() {
            Dialect::Sqlite => name.to_string(),
            _ => format!("{}.{name}", self.schema),
        }
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = block_on(self.prod.rollback());
        match self.engine.dialect() {
            Dialect::Postgres => {
                exec(
                    &self.connect(),
                    &format!("drop schema {} cascade", self.schema),
                );
            }
            Dialect::Mysql => {
                exec(&self.connect(), &format!("drop database {}", self.schema));
            }
            Dialect::Sqlite => {}
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
        }
        if let Some(path) = &self.file {
            let _ = fs::remove_file(path);
        }
    }
}

fn verdict(run: &Arc<dyn SafeRun>) -> Verdict {
    block_on(run.verdict()).unwrap()
}

fn settle(run: Arc<dyn SafeRun>, commit: bool) -> Verdict {
    run.decide(commit);
    verdict(&run)
}

fn total(impacts: &[Impact], effect: RowEffect) -> u64 {
    impacts
        .iter()
        .filter(|impact| impact.effect == effect)
        .map(|impact| impact.rows)
        .sum()
}

fn refused(result: Result<Arc<dyn SafeRun>, Error>) -> Error {
    match result {
        Ok(_) => panic!("the safe run was accepted"),
        Err(error) => error,
    }
}

fn gatekeeping(bench: &Bench) {
    assert_eq!(bench.prod.state().commit_mode, CommitMode::Safe);
    let needs = Error::Refused(Refusal::NeedsSafeRun);
    for write in [
        "update {s}.parent set name = 'x'",
        "delete from {s}.child",
        "select 1; insert into {s}.parent values (9, 'x')",
    ] {
        let statement = bench.sql(write);
        let error = block_on(bench.prod.execute(None, &statement, 10)).unwrap_err();
        assert_eq!(error, needs, "{write}");
        let error = block_on(bench.prod.execute_irreversible(None, &statement, 10)).unwrap_err();
        assert_eq!(error, needs, "{write}");
    }
    let change = RowChange::Delete {
        key: vec![("id".into(), Cell::text("1"))],
    };
    let parent = table(&bench.schema, "parent");
    let error = block_on(bench.prod.apply(&parent, std::slice::from_ref(&change))).unwrap_err();
    assert_eq!(error, needs);
    let error = block_on(bench.prod.apply_irreversible(&parent, &[change])).unwrap_err();
    assert_eq!(error, needs);
    let own = Error::Refused(Refusal::OwnTransaction);
    for control in ["begin", "commit", "savepoint a"] {
        let error = block_on(bench.prod.execute(None, control, 10)).unwrap_err();
        assert_eq!(error, own, "{control}");
    }
    assert_eq!(
        refused(bench.start(&["begin", "delete from {s}.child"])),
        own
    );
    assert_eq!(bench.names(), ["one", "two", "three"]);
    assert_eq!(bench.children(), 3);
    let read = bench.sql("select name from {s}.parent");
    assert!(block_on(bench.prod.execute(None, &read, 10)).is_ok());
}

fn rollback_and_timeout_leave_nothing(bench: &Bench) {
    let write = [
        "update {s}.parent set name = 'changed' where id < 3",
        "delete from {s}.child where id = 12",
        "insert into {s}.parent values (4, 'four')",
        "select name from {s}.parent order by id",
    ];
    let run = bench.start(&write).unwrap();
    let report = run.report();
    assert_eq!(total(&report.impacts, RowEffect::Updated), 2);
    assert_eq!(total(&report.impacts, RowEffect::Deleted), 1);
    assert_eq!(total(&report.impacts, RowEffect::Inserted), 1);
    assert!(
        report
            .impacts
            .iter()
            .any(|impact| impact.table == bench.label("parent")),
        "{:?}",
        report.impacts
    );
    assert_eq!(report.executions.len(), 4);
    match &report.executions[3].outcome {
        Outcome::Rows(seen) => assert_eq!(texts(seen, 0), ["changed", "changed", "three", "four"]),
        other => panic!("{other:?}"),
    }
    assert_eq!(settle(run, false), Verdict::RolledBack);
    assert_eq!(bench.names(), ["one", "two", "three"]);
    assert_eq!(bench.children(), 3);

    let run = bench.start_for(&write, Duration::from_secs(1)).unwrap();
    let started = Instant::now();
    assert_eq!(verdict(&run), Verdict::Expired);
    assert!(started.elapsed() < Duration::from_secs(10));
    run.decide(true);
    assert_eq!(bench.names(), ["one", "two", "three"]);
    assert_eq!(bench.children(), 3);

    drop(bench.start(&write).unwrap());
    let read = bench.sql("select name from {s}.parent where id = 1");
    assert_eq!(texts(&rows(&bench.prod, &read), 0), ["one"]);
    assert_eq!(bench.prod.state().transaction, TransactionState::Idle);
}

fn commit_applies(bench: &Bench) {
    let run = bench
        .start(&["update {s}.parent set name = 'kept' where id = 1"])
        .unwrap();
    assert_eq!(settle(run.clone(), true), Verdict::Committed);
    assert!(block_on(run.verdict()).is_err());
    assert_eq!(bench.names(), ["kept", "two", "three"]);
    let again = bench
        .start(&["update {s}.parent set name = 'one' where id = 1"])
        .unwrap();
    assert_eq!(total(&again.report().impacts, RowEffect::Updated), 1);
    assert_eq!(settle(again, true), Verdict::Committed);
}

fn a_failing_script_leaves_nothing(bench: &Bench) {
    let error = refused(bench.start(&[
        "update {s}.parent set name = 'half'",
        "insert into {s}.parent values (1, 'duplicate')",
    ]));
    assert!(matches!(error, Error::Query(_)), "{error:?}");
    assert_eq!(bench.names(), ["one", "two", "three"]);
    let run = bench
        .start(&["delete from {s}.child where id = 10"])
        .unwrap();
    assert_eq!(settle(run, false), Verdict::RolledBack);
}

fn grid_changes(bench: &Bench) {
    let parent = table(&bench.schema, "parent");
    let key = |id: &str| vec![("id".to_string(), Cell::text(id))];
    let changes = vec![
        RowChange::Update {
            key: key("1"),
            values: vec![("name".into(), Cell::text("edited"))],
        },
        RowChange::Delete { key: key("3") },
    ];
    let work = || Work::Changes {
        table: parent.clone(),
        changes: changes.clone(),
    };
    let run = block_on(bench.prod.safe_run(None, work(), 100, HOLD)).unwrap();
    assert_eq!(total(&run.report().impacts, RowEffect::Updated), 1);
    assert_eq!(total(&run.report().impacts, RowEffect::Deleted), 1);
    assert_eq!(run.report().executions[0].outcome, Outcome::Affected(2));
    assert_eq!(settle(run, false), Verdict::RolledBack);
    assert_eq!(bench.names(), ["one", "two", "three"]);

    let missing = Work::Changes {
        table: parent.clone(),
        changes: vec![changes[0].clone(), RowChange::Delete { key: key("99") }],
    };
    let error = refused(block_on(bench.prod.safe_run(None, missing, 100, HOLD)));
    assert!(matches!(error, Error::Conflict(_)), "{error:?}");
    assert_eq!(bench.names(), ["one", "two", "three"]);

    let run = block_on(bench.prod.safe_run(None, work(), 100, HOLD)).unwrap();
    assert_eq!(settle(run, true), Verdict::Committed);
    assert_eq!(bench.names(), ["edited", "two"]);
}

fn read_only_refuses(bench: &Bench) {
    block_on(bench.prod.set_read_only(true)).unwrap();
    let error = refused(bench.start(&["delete from {s}.child"]));
    assert_eq!(error, Error::ReadOnly);
    block_on(bench.prod.set_read_only(false)).unwrap();
}

fn cancelling(bench: &Bench, slow: &str) {
    let session = bench.prod.clone();
    let script = vec![bench.sql("delete from {s}.child"), bench.sql(slow)];
    let started = Instant::now();
    let worker = thread::spawn(move || {
        block_on(session.safe_run(None, Work::Script(script), 10, HOLD)).map(drop)
    });
    thread::sleep(Duration::from_millis(600));
    block_on(bench.prod.cancel()).unwrap();
    assert_eq!(worker.join().unwrap().unwrap_err(), Error::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(8));
    assert_eq!(bench.children(), 3);
}

fn manual_idle(bench: &Bench) {
    let session = &bench.prod;
    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
    let hour = Duration::from_secs(3600);
    assert_eq!(block_on(session.expire_idle(Duration::ZERO)).unwrap(), None);
    exec(
        session,
        &bench.sql("update {s}.parent set name = 'idle' where id < 3"),
    );
    exec(session, &bench.sql("delete from {s}.child where id = 12"));
    assert_eq!(session.state().rows, 3);
    let opened = session.state().opened.unwrap();
    assert_eq!(block_on(session.expire_idle(hour)).unwrap(), None);
    thread::sleep(Duration::from_millis(300));
    exec(session, &bench.sql("select 1"));
    assert_eq!(session.state().opened, Some(opened));
    let limit = Duration::from_millis(200);
    assert_eq!(block_on(session.expire_idle(limit)).unwrap(), None);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(block_on(session.expire_idle(limit)).unwrap(), Some(3));
    assert_eq!(session.state().transaction, TransactionState::Idle);
    assert_eq!(session.state().rows, 0);
    assert_eq!(bench.names(), ["one", "two", "three"]);
    assert_eq!(bench.children(), 3);
    block_on(session.set_commit_mode(CommitMode::Safe)).unwrap();
}

fn everything(bench: &Bench, slow: &str) {
    gatekeeping(bench);
    rollback_and_timeout_leave_nothing(bench);
    commit_applies(bench);
    a_failing_script_leaves_nothing(bench);
    read_only_refuses(bench);
    cancelling(bench, slow);
    manual_idle(bench);
    grid_changes(bench);
}

fn waiting_sessions(bench: &Bench) {
    let run = bench
        .start(&["update {s}.parent set name = 'held' where id = 1"])
        .unwrap();
    assert_eq!(run.waiting(), Vec::<String>::new());
    let other = bench.connect();
    let statement = bench.sql("update {s}.parent set name = 'other' where id = 1");
    let blocked = thread::spawn(move || block_on(other.execute(None, &statement, 10)));
    let deadline = Instant::now() + Duration::from_secs(4);
    while run.waiting().is_empty() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(100));
    }
    let waiting = run.waiting();
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    assert!(waiting[0].contains("'other'"), "{waiting:?}");
    assert_eq!(settle(run, false), Verdict::RolledBack);
    blocked.join().unwrap().unwrap();
    assert_eq!(bench.names(), ["other", "two", "three"]);
}

fn lock_timeout(bench: &Bench) {
    let holder = bench.connect();
    block_on(holder.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(
        &holder,
        &bench.sql("update {s}.parent set name = 'locked' where id = 1"),
    );
    let started = Instant::now();
    let error = refused(bench.start(&["update {s}.parent set name = 'late' where id = 1"]));
    assert!(matches!(error, Error::Query(_)), "{error:?}");
    let waited = started.elapsed();
    assert!(
        waited > Duration::from_secs(4) && waited < Duration::from_secs(12),
        "{waited:?}"
    );
    block_on(holder.rollback()).unwrap();
}

fn lost_before_commit(bench: &Bench, identify: &str, kill: &str) {
    let script = vec![identify.to_string(), bench.sql("delete from {s}.child")];
    let run = block_on(bench.prod.safe_run(None, Work::Script(script), 10, HOLD)).unwrap();
    let id = match &run.report().executions[0].outcome {
        Outcome::Rows(rows) => texts(rows, 0).remove(0),
        other => panic!("{other:?}"),
    };
    exec(&bench.plain, &kill.replace("{id}", &id));
    thread::sleep(Duration::from_millis(500));
    run.decide(true);
    assert_eq!(
        block_on(run.verdict()).unwrap_err(),
        Error::Refused(Refusal::LostBeforeCommit)
    );
    assert_eq!(bench.children(), 3);
    let read = bench.sql("select id from {s}.child");
    assert_eq!(rows(&bench.prod, &read).rows.len(), 3);
}

#[test]
fn a_safe_run_commit_cut_off_is_reported_as_unknown() {
    let bench = Bench::new(Engine::Postgres);
    for statement in [
        "create table {s}.doomed (id int primary key)",
        "create function {s}.die() returns trigger language plpgsql as $$ begin perform pg_terminate_backend(pg_backend_pid()); perform pg_sleep(1); return new; end $$",
        "create constraint trigger die after insert on {s}.doomed deferrable initially deferred for each row execute function {s}.die()",
    ] {
        exec(&bench.plain, &bench.sql(statement));
    }
    let run = bench.start(&["insert into {s}.doomed values (1)"]).unwrap();
    run.decide(true);
    assert_eq!(
        block_on(run.verdict()).unwrap_err(),
        Error::Refused(Refusal::CommitUnknown)
    );
    assert_eq!(bench.prod.state().transaction, TransactionState::Idle);
    let read = bench.sql("select id from {s}.doomed");
    assert!(rows(&bench.prod, &read).rows.is_empty());
}

#[test]
fn switching_mode_or_read_only_commits_nothing_the_user_did_not() {
    let bench = Bench::new(Engine::Postgres);
    exec(
        &bench.plain,
        &bench.sql("create function {s}.tidy() returns int language sql as 'delete from {s}.child; select 1'"),
    );
    let call = bench.sql("select {s}.tidy()");
    block_on(bench.prod.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(&bench.prod, &call);
    block_on(bench.prod.set_commit_mode(CommitMode::Safe)).unwrap();
    assert_eq!(bench.prod.state().transaction, TransactionState::Idle);
    assert_eq!(bench.children(), 3);

    block_on(bench.prod.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(&bench.prod, &call);
    block_on(bench.prod.set_read_only(true)).unwrap();
    assert_eq!(bench.prod.state().transaction, TransactionState::Idle);
    assert_eq!(bench.children(), 3);
}

#[test]
fn postgres_reads_quotes_the_way_the_guard_does_whatever_the_server_default() {
    let bench = Bench::new(Engine::Postgres);
    let role = &bench.schema;
    for statement in [
        "create role {s} login superuser password 'raica'",
        "alter role {s} set standard_conforming_strings = off",
    ] {
        exec(&bench.plain, &bench.sql(statement));
    }
    let prod = connect(
        &ConnectionProfile {
            user: role.clone(),
            environment: Environment::Prod,
            ..bench.profile.clone()
        },
        bench.password,
    )
    .unwrap();
    let statement = bench.sql("select 'a\\' ; '; delete from {s}.child; --'");
    let _ = block_on(prod.execute(None, &statement, 10));
    let left = bench.children();
    drop(prod);
    exec(&bench.plain, &bench.sql("drop role {s}"));
    assert_eq!(left, 3);
}

fn run_unguarded(session: &Arc<dyn Session>, statement: &str) {
    if block_on(session.execute(None, statement, 10)).is_ok() {
        return;
    }
    let work = Work::Script(vec![statement.to_string()]);
    let run = block_on(session.safe_run(None, work, 10, HOLD));
    match run {
        Ok(run) => {
            settle(run, true);
        }
        Err(_) => {
            block_on(session.execute_irreversible(None, statement, 10))
                .unwrap_or_else(|error| panic!("{statement}: {error}"));
        }
    }
}

fn leaks(bench: &Bench, profile: &ConnectionProfile, forms: &[(&[&str], &str)]) -> Vec<String> {
    let mut leaked = Vec::new();
    for (setup, hidden) in forms {
        let prod = connect(
            &ConnectionProfile {
                environment: Environment::Prod,
                ..profile.clone()
            },
            bench.password,
        )
        .unwrap();
        for statement in *setup {
            run_unguarded(&prod, &bench.sql(statement));
        }
        let _ = block_on(prod.execute(None, &bench.sql(hidden), 10));
        drop(prod);
        if bench.children() != 3 {
            leaked.push(format!("{setup:?} {hidden}"));
            exec(&bench.plain, &bench.sql("delete from {s}.child"));
            exec(
                &bench.plain,
                &bench.sql("insert into {s}.child values (10, 1), (11, 1), (12, 2)"),
            );
        }
    }
    leaked
}

#[test]
fn mysql_quoting_modes_the_user_chose_do_not_hide_a_write() {
    let bench = Bench::new(Engine::Mysql);
    let plain = r"select 'a\'; delete from {s}.child; -- '";
    let alias = r#"select 1 as "a\"; delete from {s}.child; -- ""#;
    let split = r"select 'a\''; select '; delete from {s}.child; -- '";
    let wide = "select 'ế\\'; delete from {s}.child; -- '";
    let mixed = r"select 'ế\', 'a\''; delete from {s}.child; -- '";
    let inline = r"set sql_mode = 'NO_BACKSLASH_ESCAPES'; select 'a\'; delete from {s}.child; -- '";
    let forms: [(&[&str], &str); 11] = [
        (&["set names gbk"], mixed),
        (&["set sql_mode = 'NO_BACKSLASH_ESCAPES'"], plain),
        (
            &["set session sql_mode = concat(@@sql_mode, ',NO_BACKSLASH_ESCAPES')"],
            plain,
        ),
        (&["set @@sql_mode = 'NO_BACKSLASH_ESCAPES'"], plain),
        (
            &["set @@session.sql_mode = 'STRICT_TRANS_TABLES,NO_BACKSLASH_ESCAPES'"],
            plain,
        ),
        (&["set sql_mode = 'ANSI'"], alias),
        (&["set @m = 'ANSI_QUOTES'", "set sql_mode = @m"], alias),
        (&["set sql_mode = 'NO_BACKSLASH_ESCAPES'"], split),
        (&["set names gbk"], wide),
        (&["set character_set_client = gbk"], wide),
        (&[], inline),
    ];
    let leaked = leaks(&bench, &bench.profile, &forms);
    assert!(leaked.is_empty(), "{leaked:#?}");
}

#[test]
fn mysql_safe_run_counts_or_refuses_what_a_quoting_mode_reveals() {
    let bench = Bench::new(Engine::Mysql);
    exec(&bench.prod, "set sql_mode = 'NO_BACKSLASH_ESCAPES'");
    let hidden = r"select 'a\'; delete from {s}.child; -- '";
    assert_eq!(
        refused(bench.start(&[hidden])),
        Error::Refused(Refusal::MixedRollback)
    );
    assert_eq!(bench.children(), 3);

    let run = bench
        .start(&[r"with x as (select 'a\') delete from {s}.child -- '"])
        .unwrap();
    let impacts = run.report().impacts.clone();
    assert_eq!(settle(run, false), Verdict::RolledBack);
    assert!(
        impacts
            .iter()
            .any(|impact| impact.table == bench.label("child") && impact.rows == 3),
        "{impacts:?}"
    );
}

#[test]
fn postgres_quoting_modes_the_user_chose_do_not_hide_a_write() {
    let bench = Bench::new(Engine::Postgres);
    let role = &bench.schema;
    for statement in [
        "create role {s} login superuser password 'raica'",
        "alter role {s} set standard_conforming_strings = off",
    ] {
        exec(&bench.plain, &bench.sql(statement));
    }
    let defaulted = ConnectionProfile {
        user: role.clone(),
        ..bench.profile.clone()
    };
    let plain = r"select 'a\' ; '; delete from {s}.child; --'";
    let cte = r"select 1; with one as (select 'a\', ' as y), two as (delete from {s}.child returning 1) select 1 --' as z) select 1";
    let prefixed = "select 1; select E'ế\\'; delete from {s}.child; --'";
    let inline =
        r"set standard_conforming_strings = off; select 'a\' ; '; delete from {s}.child; --'";
    let off: &[&str] = &["set standard_conforming_strings = off"];
    let forms: [(&[&str], &str); 9] = [
        (off, plain),
        (off, cte),
        (&["set session standard_conforming_strings to 'off'"], plain),
        (
            &["select set_config('standard_conforming_strings', 'off', false)"],
            plain,
        ),
        (
            &[
                "do $$ begin perform set_config('standard_conforming_strings', 'off', false); end $$",
            ],
            plain,
        ),
        (&["set client_encoding = 'GBK'"], prefixed),
        (
            &[
                "set standard_conforming_strings = off",
                "set client_encoding = 'GBK'",
            ],
            prefixed,
        ),
        (&["set client_encoding = 'BIG5'"], prefixed),
        (&[], inline),
    ];
    let mut leaked = leaks(&bench, &bench.profile, &forms);
    let restored: [(&[&str], &str); 3] = [
        (&["reset standard_conforming_strings"], plain),
        (&["set standard_conforming_strings to default"], plain),
        (&["reset all"], plain),
    ];
    leaked.extend(leaks(&bench, &defaulted, &restored));
    exec(&bench.plain, &bench.sql("drop role {s}"));
    assert!(leaked.is_empty(), "{leaked:#?}");
}

#[test]
fn postgres_tries_writes_before_committing_them() {
    let bench = Bench::new(Engine::Postgres);
    everything(&bench, "select pg_sleep(20)");
}

#[test]
fn postgres_code_after_a_carriage_return_is_guarded() {
    let bench = Bench::new(Engine::Postgres);
    for hidden in [
        "-- note\rdelete from {s}.child",
        "with one as (select 1) --\r, two as (delete from {s}.child returning 1)\nselect * from one",
    ] {
        let statement = bench.sql(hidden);
        let error = block_on(bench.prod.execute(None, &statement, 10)).unwrap_err();
        assert_eq!(error, Error::Refused(Refusal::NeedsSafeRun), "{hidden:?}");
    }
    assert_eq!(bench.children(), 3);
}

#[test]
fn mysql_code_a_server_may_skip_does_not_hide_a_write() {
    let bench = Bench::new(Engine::Mysql);
    for hidden in [
        "/*!99999 select */ delete from {s}.child",
        "/*!99999 rollback */ delete from {s}.child",
        "/*M! select */ delete from {s}.child",
    ] {
        let statement = bench.sql(hidden);
        let error = block_on(bench.prod.execute(None, &statement, 10)).unwrap_err();
        assert_eq!(error, Error::Refused(Refusal::NeedsSafeRun), "{hidden:?}");
    }
    assert_eq!(bench.children(), 3);
}

#[test]
fn mysql_code_the_server_skips_is_not_unwrapped_and_run() {
    let bench = Bench::new(Engine::Mysql);
    let run = bench
        .start(&["select 1;\n/*!99999 delete from {s}.child */;\nselect 2"])
        .unwrap();
    assert_eq!(settle(run, true), Verdict::Committed);
    assert_eq!(bench.children(), 3);
}

#[test]
fn mysql_tries_writes_before_committing_them() {
    let bench = Bench::new(Engine::Mysql);
    everything(&bench, "select sleep(20)");
}

#[test]
fn sqlite_tries_writes_before_committing_them() {
    let bench = Bench::new(Engine::Sqlite);
    everything(
        &bench,
        "with recursive n(i) as (select 1 union all select i + 1 from n) select count(*) from n",
    );
}

#[test]
fn cascaded_rows_are_counted_or_listed_on_every_engine() {
    for engine in ENGINES {
        let bench = Bench::new(engine);
        let run = bench
            .start(&["delete from {s}.parent where id = 1"])
            .unwrap();
        let report = run.report();
        let child_rows: u64 = report
            .impacts
            .iter()
            .filter(|impact| impact.table.ends_with("child"))
            .map(|impact| impact.rows)
            .sum();
        if engine == Engine::Mysql {
            assert_eq!(child_rows, 0);
            assert_eq!(total(&report.impacts, RowEffect::Deleted), 1);
            assert_eq!(
                report.uncounted,
                [Uncounted::ForeignKey {
                    table: bench.label("child"),
                    parent: bench.label("parent"),
                    rule: "ON DELETE CASCADE".into(),
                }]
            );
        } else {
            assert_eq!(child_rows, 2, "{engine:?} {:?}", report.impacts);
            assert!(report.uncounted.is_empty());
        }
        assert_eq!(settle(run, false), Verdict::RolledBack);
        assert_eq!(bench.children(), 3);
    }
}

#[test]
fn trigger_writes_are_counted_or_listed_on_every_engine() {
    for engine in ENGINES {
        let bench = Bench::new(engine);
        exec(
            &bench.plain,
            &bench.sql("create table {s}.audit (note varchar(20))"),
        );
        let create: &[&str] = match engine.dialect() {
            Dialect::Postgres => &[
                "create function {s}.noted() returns trigger language plpgsql as $$ begin insert into {s}.audit values ('x'); return new; end $$",
                "create trigger noting after update on {s}.parent for each row execute function {s}.noted()",
            ],
            Dialect::Mysql => &[
                "create trigger {s}.noting after update on {s}.parent for each row insert into {s}.audit values ('x')",
            ],
            Dialect::Sqlite => &[
                "create trigger noting after update on parent begin insert into audit values ('x'); end",
            ],
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
        };
        for statement in create {
            exec(&bench.plain, &bench.sql(statement));
        }
        let run = bench.start(&["update {s}.parent set name = 'n'"]).unwrap();
        let report = run.report();
        if engine == Engine::Mysql {
            assert_eq!(
                report.uncounted,
                [Uncounted::Trigger {
                    name: "noting".into(),
                    table: bench.label("parent"),
                }]
            );
        } else {
            assert_eq!(total(&report.impacts, RowEffect::Inserted), 3, "{engine:?}");
        }
        assert_eq!(settle(run, false), Verdict::RolledBack);
        let audit = bench.sql("select * from {s}.audit");
        assert_eq!(rows(&bench.plain, &audit).rows.len(), 0);
    }
}

#[test]
fn blocked_sessions_are_listed_while_a_safe_run_waits() {
    for engine in [Engine::Postgres, Engine::Mysql] {
        waiting_sessions(&Bench::new(engine));
    }
}

#[test]
fn a_lock_held_by_someone_else_gives_up_after_five_seconds() {
    for engine in ENGINES {
        lock_timeout(&Bench::new(engine));
    }
}

#[test]
fn a_connection_lost_during_the_wait_commits_nothing() {
    lost_before_commit(
        &Bench::new(Engine::Postgres),
        "select pg_backend_pid()",
        "select pg_terminate_backend({id})",
    );
    lost_before_commit(
        &Bench::new(Engine::Mysql),
        "select connection_id()",
        "kill {id}",
    );
}

#[test]
fn postgres_limits_apply_only_inside_the_safe_run() {
    let bench = Bench::new(Engine::Postgres);
    let limits = "select current_setting('lock_timeout') || ',' || current_setting('statement_timeout') || ',' || current_setting('idle_in_transaction_session_timeout')";
    let run = bench
        .start(&["delete from {s}.child where id = 12", limits])
        .unwrap();
    match &run.report().executions[1].outcome {
        Outcome::Rows(seen) => assert_eq!(texts(seen, 0), ["5s,1min,45s"]),
        other => panic!("{other:?}"),
    }
    assert_eq!(settle(run, false), Verdict::RolledBack);
    assert_eq!(texts(&rows(&bench.prod, limits), 0), ["0,0,0"]);
}

#[test]
fn mysql_limits_are_restored_after_the_safe_run() {
    let bench = Bench::new(Engine::Mysql);
    let limits =
        "select concat_ws(',', @@innodb_lock_wait_timeout, @@lock_wait_timeout, @@wait_timeout)";
    let before = texts(&rows(&bench.prod, limits), 0);
    let run = bench
        .start(&["delete from {s}.child where id = 12", limits])
        .unwrap();
    match &run.report().executions[1].outcome {
        Outcome::Rows(seen) => assert_eq!(texts(seen, 0), ["5,5,45"]),
        other => panic!("{other:?}"),
    }
    assert_eq!(settle(run, false), Verdict::RolledBack);
    assert_eq!(texts(&rows(&bench.prod, limits), 0), before);
}

#[test]
fn mysql_tables_without_transactions_are_named_before_writing() {
    let bench = Bench::new(Engine::Mysql);
    exec(
        &bench.plain,
        &bench.sql("create table {s}.log (id int primary key) engine = myisam"),
    );
    let insert = bench.sql("insert into {s}.log values (1)");
    let error = refused(bench.start(&["insert into {s}.log values (1)"]));
    assert_eq!(
        error,
        Error::Refused(Refusal::NotTransactional("log".into()))
    );
    let count = bench.sql("select id from {s}.log");
    assert_eq!(rows(&bench.plain, &count).rows.len(), 0);
    block_on(bench.prod.execute_irreversible(None, &insert, 10)).unwrap();
    assert_eq!(rows(&bench.plain, &count).rows.len(), 1);
    let change = RowChange::Delete {
        key: vec![("id".into(), Cell::text("1"))],
    };
    block_on(
        bench
            .prod
            .apply_irreversible(&table(&bench.schema, "log"), &[change]),
    )
    .unwrap();
    assert_eq!(rows(&bench.plain, &count).rows.len(), 0);

    exec(
        &bench.plain,
        &bench.sql("create trigger {s}.logging after delete on {s}.child for each row insert into {s}.log values (old.id)"),
    );
    let run = bench
        .start(&["delete from {s}.child where id = 12"])
        .unwrap();
    assert_eq!(settle(run, false), Verdict::PartlyRolledBack);
    assert_eq!(bench.children(), 3);
    assert_eq!(rows(&bench.plain, &count).rows.len(), 1);
}

#[test]
fn statements_that_cannot_be_rolled_back_run_only_when_confirmed() {
    for (engine, statement) in [
        (Engine::Postgres, "vacuum {s}.child"),
        (Engine::Mysql, "truncate table {s}.child"),
        (Engine::Sqlite, "vacuum"),
    ] {
        let bench = Bench::new(engine);
        let statement = bench.sql(statement);
        let error = block_on(bench.prod.execute(None, &statement, 10)).unwrap_err();
        assert_eq!(error, Error::Refused(Refusal::NeedsSafeRun), "{statement}");
        let error = refused(block_on(bench.prod.safe_run(
            None,
            Work::Script(vec![statement.clone()]),
            10,
            HOLD,
        )));
        assert_eq!(error, Error::Refused(Refusal::MixedRollback), "{statement}");
        block_on(bench.prod.execute_irreversible(None, &statement, 10)).unwrap();
    }
}

#[test]
fn a_quoted_function_that_outlives_a_rollback_needs_confirming() {
    let bench = Bench::new(Engine::Postgres);
    exec(&bench.plain, &bench.sql("create sequence {s}.counter"));
    let used = bench.sql("select is_called::text from {s}.counter");
    for call in [
        r#"select "nextval"('{s}.counter')"#,
        r#"select pg_catalog."nextval"('{s}.counter')"#,
    ] {
        let statement = bench.sql(call);
        let error = block_on(bench.prod.execute(None, &statement, 10)).unwrap_err();
        assert_eq!(error, Error::Refused(Refusal::NeedsSafeRun), "{call}");
        let error = refused(bench.start(&[call]));
        assert_eq!(error, Error::Refused(Refusal::MixedRollback), "{call}");
    }
    assert_eq!(texts(&rows(&bench.plain, &used), 0), ["false"]);
    let confirmed = bench.sql(r#"select "nextval"('{s}.counter')"#);
    block_on(bench.prod.execute_irreversible(None, &confirmed, 10)).unwrap();
    assert_eq!(texts(&rows(&bench.plain, &used), 0), ["true"]);
}
