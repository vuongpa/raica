mod support;

use std::{fs, path::PathBuf, sync::Arc, sync::mpsc, thread, time::Duration};

use raica_domain::{
    CommitMode, ConnectionId, ConnectionProfile, CsvFault, CsvFormat, CsvImport, Engine,
    Environment, Error, ImportColumn, NoUndo, Refusal, Reversibility, RowEffect, RowsDone, Session,
    SslMode, TableRef, Verdict, Work, sql::Dialect,
};
use support::*;

const ENGINES: [Engine; 3] = [Engine::Postgres, Engine::Mysql, Engine::Sqlite];

const HOLD: Duration = Duration::from_secs(20);

struct Bench {
    engine: Engine,
    profile: ConnectionProfile,
    password: Option<&'static str>,
    schema: String,
    plain: Arc<dyn Session>,
    prod: Arc<dyn Session>,
    files: Vec<PathBuf>,
}

fn server(engine: Engine, database: &str) -> ConnectionProfile {
    let (port, user) = match engine.dialect() {
        Dialect::Postgres => (55433, "postgres"),
        _ => (53306, "root"),
    };
    ConnectionProfile {
        engine,
        host: "127.0.0.1".into(),
        port: Some(port),
        user: user.into(),
        database: database.into(),
        ..Default::default()
    }
}

impl Bench {
    fn new(engine: Engine) -> Self {
        let id = ConnectionId::new().0.simple().to_string();
        let mut files = Vec::new();
        let (profile, password, schema) = match engine.dialect() {
            Dialect::Postgres | Dialect::Mysql => (
                server(engine, "raica"),
                Some("raica"),
                format!("import_{id}"),
            ),
            Dialect::Sqlite => {
                let path = std::env::temp_dir().join(format!("raica-{id}.db"));
                fs::File::create(&path).unwrap();
                let profile = ConnectionProfile {
                    engine,
                    database: path.display().to_string(),
                    ..Default::default()
                };
                files.push(path);
                (profile, None, "main".to_string())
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
            profile,
            password,
            schema,
            plain,
            prod,
            files,
        };
        bench.setup(&[
            "create table {s}.people (id int primary key, name varchar(200) not null, \
             note varchar(200))",
            "insert into {s}.people values (1, 'ann', null)",
        ]);
        bench
    }

    fn through(&self, relay: &Relay) -> Arc<dyn Session> {
        let profile = ConnectionProfile {
            port: Some(relay.port),
            ssl: SslMode::Disable,
            ..self.profile.clone()
        };
        connect(&profile, self.password).unwrap()
    }

    fn setup(&self, statements: &[&str]) {
        for statement in statements {
            exec(&self.plain, &statement.replace("{s}", &self.schema));
        }
    }

    fn read(&self, query: &str) -> Vec<String> {
        let result = rows(&self.plain, &query.replace("{s}", &self.schema));
        result
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|cell| cell.as_text().unwrap_or("<null>"))
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .collect()
    }

    fn people(&self) -> Vec<String> {
        self.read("select id, name, note from {s}.people order by id")
    }

    fn file(&mut self, content: &[u8]) -> PathBuf {
        let id = ConnectionId::new().0.simple().to_string();
        let path = std::env::temp_dir().join(format!("raica-{id}.csv"));
        fs::write(&path, content).unwrap();
        self.files.push(path.clone());
        path
    }

    fn import(&mut self, table: &str, columns: &[&str], content: &str) -> CsvImport {
        let header: Vec<String> = content
            .lines()
            .next()
            .unwrap_or_default()
            .split(',')
            .map(str::to_string)
            .collect();
        CsvImport {
            path: self.file(content.as_bytes()),
            format: CsvFormat::default(),
            table: TableRef {
                schema: self.schema.clone(),
                name: table.into(),
            },
            columns: columns
                .iter()
                .enumerate()
                .filter(|(_, name)| !name.is_empty())
                .map(|(source, name)| ImportColumn {
                    source,
                    name: name.to_string(),
                })
                .collect(),
            first: header,
            done: RowsDone::default(),
        }
    }

    fn safe_import(&self, import: &CsvImport, commit: bool) -> Result<u64, Error> {
        let work = Work::Import(import.clone());
        let run = block_on(self.prod.safe_run(None, work, 0, HOLD))?;
        assert_eq!(
            run.report().undo,
            Reversibility::Refused(NoUndo::Import),
            "{:?}",
            self.engine
        );
        let inserted: u64 = run
            .report()
            .impacts
            .iter()
            .filter(|impact| impact.effect == RowEffect::Inserted)
            .map(|impact| impact.rows)
            .sum();
        run.decide(commit);
        let expected = if commit {
            Verdict::Committed
        } else {
            Verdict::RolledBack
        };
        assert_eq!(block_on(run.verdict()).unwrap(), expected);
        Ok(inserted)
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = block_on(self.prod.rollback());
        let drop = match self.engine.dialect() {
            Dialect::Postgres => Some(format!("drop schema {} cascade", self.schema)),
            Dialect::Mysql => Some(format!("drop database {}", self.schema)),
            Dialect::Sqlite => None,
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
        };
        if let Some(statement) = drop {
            let cleaner = connect(&self.profile, self.password).unwrap();
            exec(&cleaner, &statement);
        }
        for path in &self.files {
            let _ = fs::remove_file(path);
        }
    }
}

fn rejected_line(error: Error) -> u64 {
    match error {
        Error::Refused(Refusal::ImportRow { line, message }) => {
            assert!(!message.is_empty());
            line
        }
        Error::Refused(Refusal::CsvLine { line, .. }) => line,
        other => panic!("{other:?}"),
    }
}

fn numbered(first: u32, last: u32) -> String {
    (first..=last)
        .map(|id| format!("{id},name {id},\n"))
        .collect()
}

const TRICKY: &str = "id,skipped,name,note\n\
    2,x,\"O'Brien \\ \"\"q\"\" 🦦 Tiếng Việt\",\n\
    3,x,\"two\nlines, and $$ ; --\",\"\"\n\
    4,x, padded ,NULL\n";

#[test]
fn a_file_arrives_exactly_on_every_engine() {
    for engine in ENGINES {
        let mut bench = Bench::new(engine);
        let import = bench.import("people", &["id", "", "name", "note"], TRICKY);
        assert_eq!(bench.safe_import(&import, false).unwrap(), 3, "{engine:?}");
        assert_eq!(bench.people(), ["1|ann|<null>"], "{engine:?}");
        assert_eq!(bench.safe_import(&import, true).unwrap(), 3, "{engine:?}");
        assert_eq!(
            bench.people(),
            [
                "1|ann|<null>",
                "2|O'Brien \\ \"q\" 🦦 Tiếng Việt|<null>",
                "3|two\nlines, and $$ ; --|",
                "4| padded |NULL",
            ],
            "{engine:?}"
        );
        assert_eq!(import.done.rows(), 6, "{engine:?}");
    }
}

#[test]
fn one_bad_row_leaves_nothing_and_names_its_line() {
    for engine in ENGINES {
        let mut bench = Bench::new(engine);
        let content = format!(
            "id,name,note\n2,\"a\nb\",\n{}1,taken,\n{}",
            numbered(3, 800),
            numbered(801, 900)
        );
        let import = bench.import("people", &["id", "name", "note"], &content);
        let line = 2 + 2 + 798;
        let error = bench.safe_import(&import, true).unwrap_err();
        assert_eq!(rejected_line(error), line, "{engine:?}");
        assert_eq!(bench.people(), ["1|ann|<null>"], "{engine:?}");
        let error = block_on(bench.plain.import(&import)).unwrap_err();
        assert_eq!(rejected_line(error), line, "{engine:?}");
        assert_eq!(bench.people(), ["1|ann|<null>"], "{engine:?}");

        let short = bench.import(
            "people",
            &["id", "name", "note"],
            "id,name,note\n2,b,\n3,c\n",
        );
        let error = bench.safe_import(&short, true).unwrap_err();
        assert_eq!(
            error,
            Error::Refused(Refusal::CsvLine {
                line: 3,
                fault: CsvFault::FieldCount {
                    expected: 3,
                    found: 2
                }
            }),
            "{engine:?}"
        );
        assert_eq!(bench.people(), ["1|ann|<null>"], "{engine:?}");
    }
}

#[test]
fn an_import_runs_on_its_own_or_joins_an_open_transaction() {
    for engine in ENGINES {
        let mut bench = Bench::new(engine);
        let first = bench.import("people", &["id", "name"], "id,name\n2,bob\n");
        assert_eq!(block_on(bench.plain.import(&first)).unwrap(), 1);
        assert_eq!(bench.people().len(), 2, "{engine:?}");

        let second = bench.import("people", &["id", "name"], "id,name\n3,cam\n4,dan\n");
        block_on(bench.plain.set_commit_mode(CommitMode::Manual)).unwrap();
        assert_eq!(block_on(bench.plain.import(&second)).unwrap(), 2);
        assert_eq!(bench.plain.state().rows, 2, "{engine:?}");
        block_on(bench.plain.rollback()).unwrap();
        block_on(bench.plain.set_commit_mode(CommitMode::Auto)).unwrap();
        assert_eq!(bench.people().len(), 2, "{engine:?}");
    }
}

#[test]
fn production_and_read_only_connections_hold_an_import_back() {
    for engine in ENGINES {
        let mut bench = Bench::new(engine);
        let import = bench.import("people", &["id", "name"], "id,name\n2,bob\n");
        assert_eq!(
            block_on(bench.prod.import(&import)),
            Err(Error::Refused(Refusal::NeedsSafeRun)),
            "{engine:?}"
        );
        block_on(bench.plain.set_read_only(true)).unwrap();
        assert_eq!(
            block_on(bench.plain.import(&import)),
            Err(Error::ReadOnly),
            "{engine:?}"
        );
        block_on(bench.prod.set_read_only(true)).unwrap();
        assert_eq!(
            bench.safe_import(&import, true),
            Err(Error::ReadOnly),
            "{engine:?}"
        );
        block_on(bench.plain.set_read_only(false)).unwrap();
        assert_eq!(bench.people(), ["1|ann|<null>"], "{engine:?}");
    }
}

#[test]
fn a_file_that_changed_since_the_preview_is_refused() {
    let mut bench = Bench::new(Engine::Sqlite);
    let import = bench.import("people", &["id", "name"], "id,name\n2,bob\n");
    fs::write(&import.path, "name,id\nbob,2\n").unwrap();
    assert_eq!(
        bench.safe_import(&import, true),
        Err(Error::Refused(Refusal::CsvChanged))
    );
    assert_eq!(bench.people(), ["1|ann|<null>"]);
}

#[test]
fn mysql_does_not_bend_values_to_fit() {
    let mut bench = Bench::new(Engine::Mysql);
    bench.setup(&[
        "create table {s}.t (id int auto_increment primary key, n int, short varchar(3))",
    ]);
    block_on(bench.plain.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(&bench.plain, "set sql_mode = 'NO_BACKSLASH_ESCAPES'");
    block_on(bench.plain.commit()).unwrap();
    block_on(bench.plain.set_commit_mode(CommitMode::Auto)).unwrap();
    for bad in ["abc,ab", "1,abcdef"] {
        let import = bench.import("t", &["n", "short"], &format!("n,short\n{bad}\n"));
        let error = block_on(bench.plain.import(&import)).unwrap_err();
        assert_eq!(rejected_line(error), 2, "{bad}");
    }
    let import = bench.import("t", &["id", "short"], "id,short\n0,a\\b\n");
    block_on(bench.plain.import(&import)).unwrap();
    assert_eq!(bench.read("select id, short from {s}.t"), ["0|a\\b"]);
    assert_eq!(
        texts(&rows(&bench.plain, "select @@sql_mode"), 0),
        ["NO_BACKSLASH_ESCAPES"]
    );
}

#[test]
fn mysql_tables_without_transactions_take_no_import() {
    let mut bench = Bench::new(Engine::Mysql);
    bench.setup(&["create table {s}.loose (id int primary key) engine = MyISAM"]);
    let import = bench.import("loose", &["id"], "id\n1\n1\n");
    let safe = bench.safe_import(&import, true).unwrap_err();
    let direct = block_on(bench.plain.import(&import)).unwrap_err();
    assert_eq!(
        safe,
        Error::Refused(Refusal::NotTransactional("loose".into()))
    );
    assert_eq!(safe, direct);
    assert_eq!(bench.read("select id from {s}.loose").len(), 0);
}

#[test]
fn sqlite_never_replaces_a_row_on_import() {
    let mut bench = Bench::new(Engine::Sqlite);
    bench.setup(&[
        "create table kept (id int primary key on conflict replace, name text)",
        "insert into kept values (1, 'mine')",
    ]);
    let import = bench.import("kept", &["id", "name"], "id,name\n2,b\n1,theirs\n");
    let error = bench.safe_import(&import, true).unwrap_err();
    assert_eq!(rejected_line(error), 3);
    assert_eq!(bench.read("select id, name from kept"), ["1|mine"]);
}

#[test]
fn a_nul_character_stops_a_postgres_import_at_its_line() {
    let mut bench = Bench::new(Engine::Postgres);
    let import = bench.import("people", &["id", "name"], "id,name\n2,a\0b\n");
    let error = bench.safe_import(&import, true).unwrap_err();
    assert_eq!(rejected_line(error), 2);
    assert_eq!(bench.people(), ["1|ann|<null>"]);
}

#[test]
fn a_running_import_can_be_cancelled_and_leaves_nothing() {
    let mut bench = Bench::new(Engine::Postgres);
    bench.setup(&[
        "create function {s}.slow() returns trigger language plpgsql as \
         'begin perform pg_sleep(0.002); return new; end'",
        "create trigger slow before insert on {s}.people for each row execute function {s}.slow()",
    ]);
    let content = format!("id,name,note\n{}", numbered(2, 5000));
    let import = bench.import("people", &["id", "name", "note"], &content);
    let done = import.done.clone();
    let session = bench.prod.clone();
    let canceller = thread::spawn(move || {
        while done.rows() == 0 {
            thread::sleep(Duration::from_millis(20));
        }
        block_on(session.cancel()).unwrap();
    });
    let outcome = bench.safe_import(&import, true);
    canceller.join().unwrap();
    assert_eq!(outcome, Err(Error::Cancelled));
    assert!(import.done.rows() < 4999);
    assert_eq!(bench.people(), ["1|ann|<null>"]);
}

fn slow_people(bench: &Bench) {
    bench.setup(&[
        "create function {s}.slow() returns trigger language plpgsql as \
         'begin perform pg_sleep(0.002); return new; end'",
        "create trigger slow before insert on {s}.people for each row execute function {s}.slow()",
    ]);
}

#[test]
fn a_commit_pressed_while_an_import_runs_does_not_commit_it() {
    for typed in [false, true] {
        let mut bench = Bench::new(Engine::Postgres);
        slow_people(&bench);
        block_on(bench.plain.set_commit_mode(CommitMode::Manual)).unwrap();
        exec(
            &bench.plain,
            &format!(
                "insert into {}.people values (5000, 'mine', null)",
                bench.schema
            ),
        );
        let content = format!("id,name,note\n{}", numbered(2, 1500));
        let import = bench.import("people", &["id", "name", "note"], &content);
        let done = import.done.clone();
        let session = bench.plain.clone();
        let committer = thread::spawn(move || {
            while done.rows() == 0 {
                thread::sleep(Duration::from_millis(20));
            }
            match typed {
                true => block_on(session.execute(None, "commit", 1)).map(drop),
                false => block_on(session.commit()),
            }
        });
        assert_eq!(block_on(bench.plain.import(&import)).unwrap(), 1499);
        let committed = committer.join().unwrap();
        block_on(bench.plain.rollback()).unwrap();
        block_on(bench.plain.set_commit_mode(CommitMode::Auto)).unwrap();
        assert_eq!(bench.people().len(), 1, "typed {typed}");
        assert_eq!(committed, Err(Error::Refused(Refusal::ImportRunning)));
    }
}

#[test]
fn a_long_failed_import_does_not_count_as_idle_time() {
    let mut bench = Bench::new(Engine::Postgres);
    slow_people(&bench);
    block_on(bench.plain.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(
        &bench.plain,
        &format!(
            "insert into {}.people values (5000, 'mine', null)",
            bench.schema
        ),
    );
    let content = format!("id,name,note\n{}1,taken,\n", numbered(2, 1500));
    let import = bench.import("people", &["id", "name", "note"], &content);
    block_on(bench.plain.import(&import)).unwrap_err();
    let expired = block_on(bench.plain.expire_idle(Duration::from_millis(1500)));
    assert_eq!(expired, Ok(None));
    assert_eq!(bench.plain.state().rows, 1);
    block_on(bench.plain.rollback()).unwrap();
}

#[test]
fn a_headerless_file_that_changed_since_the_preview_is_refused() {
    let mut bench = Bench::new(Engine::Sqlite);
    let mut import = bench.import("people", &["id", "name"], "2,bob\n");
    import.format.header = false;
    fs::write(&import.path, "9,eve\n").unwrap();
    assert_eq!(
        bench.safe_import(&import, true),
        Err(Error::Refused(Refusal::CsvChanged))
    );
    assert_eq!(bench.people(), ["1|ann|<null>"]);
}

#[test]
fn a_cleanup_statement_that_fails_once_keeps_the_edits_waiting_for_commit() {
    for (engine, server, statement) in [
        (Engine::Postgres, 55433, "ROLLBACK TO SAVEPOINT raica_apply"),
        (Engine::Postgres, 55433, "ROLLBACK TO SAVEPOINT raica_read"),
        (Engine::Mysql, 53306, "ROLLBACK TO SAVEPOINT raica_apply"),
    ] {
        let mut bench = Bench::new(engine);
        let relay = Relay::to(server);
        let session = bench.through(&relay);
        block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
        exec(
            &session,
            &format!(
                "insert into {}.people values (500000, 'mine', null)",
                bench.schema
            ),
        );
        let import = bench.import("people", &["id", "name"], "id,name\n2,bob\n1,taken\n");
        relay.fail_once(statement);
        let outcome = block_on(session.import(&import));
        let committed = block_on(session.commit());
        assert!(relay.has_failed_it(), "{engine:?} never sent {statement}");
        assert!(
            matches!(
                outcome,
                Err(Error::Refused(Refusal::ImportRow { line: 3, .. }))
            ),
            "{engine:?} {statement}: {outcome:?}"
        );
        assert_eq!(
            (committed, bench.people().len()),
            (Ok(()), 2),
            "{engine:?} {statement}"
        );
    }
}

#[test]
fn a_commit_is_not_reported_once_postgres_has_given_up_the_transaction() {
    let mut bench = Bench::new(Engine::Postgres);
    let relay = Relay::to(55433);
    let session = bench.through(&relay);
    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(
        &session,
        &format!(
            "insert into {}.people values (500000, 'mine', null)",
            bench.schema
        ),
    );
    let import = bench.import("people", &["id", "name"], "id,name\n2,bob\n");
    relay.fail_once("SAVEPOINT raica_read");
    block_on(session.import(&import)).unwrap_err();
    assert!(relay.has_failed_it());
    assert_eq!(
        block_on(session.commit()),
        Err(Error::Refused(Refusal::FailedTransaction))
    );
    block_on(session.rollback()).unwrap();
    assert_eq!(bench.people().len(), 1);
}

#[test]
fn mysql_gets_its_sql_mode_back_when_the_first_try_fails() {
    let mut bench = Bench::new(Engine::Mysql);
    let relay = Relay::to(53306);
    let session = bench.through(&relay);
    let mode = || texts(&rows(&session, "select @@session.sql_mode"), 0);
    let before = mode();
    let import = bench.import("people", &["id", "name"], "id,name\n2,bob\n");
    relay.fail_once("SET SESSION sql_mode = '");
    let outcome = block_on(session.import(&import));
    assert!(relay.has_failed_it());
    assert_eq!((outcome, mode()), (Ok(1), before));
}

#[test]
fn stopping_an_import_keeps_the_edits_already_waiting_for_commit() {
    for engine in ENGINES {
        let mut bench = Bench::new(engine);
        match engine.dialect() {
            Dialect::Postgres => slow_people(&bench),
            Dialect::Mysql => bench.setup(&[
                "create trigger {s}.slow before insert on {s}.people for each row do sleep(0.002)",
            ]),
            Dialect::Sqlite => {
                bench.setup(&["create trigger {s}.slow before insert on people begin \
                 select count(*) from (with recursive n(i) as \
                 (select 1 union all select i + 1 from n where i < 1000) select i from n); end"])
            }
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
        }
        block_on(bench.plain.set_commit_mode(CommitMode::Manual)).unwrap();
        exec(
            &bench.plain,
            &format!(
                "insert into {}.people values (500000, 'mine', null)",
                bench.schema
            ),
        );
        let content = format!("id,name,note\n{}", numbered(2, 5000));
        let import = bench.import("people", &["id", "name", "note"], &content);
        let done = import.done.clone();
        let session = bench.plain.clone();
        let canceller = thread::spawn(move || {
            while done.rows() == 0 {
                thread::sleep(Duration::from_millis(1));
            }
            block_on(session.cancel()).unwrap();
        });
        let outcome = block_on(bench.plain.import(&import));
        canceller.join().unwrap();
        let committed = block_on(bench.plain.commit());
        let _ = block_on(bench.plain.rollback());
        block_on(bench.plain.set_commit_mode(CommitMode::Auto)).unwrap();
        assert_eq!(
            (outcome, committed, bench.people().len()),
            (Err(Error::Cancelled), Ok(()), 2),
            "{engine:?}"
        );
    }
}

#[test]
fn stop_is_obeyed_while_the_last_rows_are_going_in() {
    for engine in ENGINES {
        let mut bench = Bench::new(engine);
        bench.setup(&[match engine.dialect() {
            Dialect::Postgres => {
                "create function {s}.slow() returns trigger language plpgsql as \
                 'begin perform pg_sleep(0.01); return new; end'"
            }
            Dialect::Mysql => {
                "create trigger {s}.slow before insert on {s}.people for each row do sleep(0.01)"
            }
            Dialect::Sqlite => {
                "create trigger {s}.slow before insert on people begin \
                 select count(*) from (with recursive n(i) as \
                 (select 1 union all select i + 1 from n where i < 50000) select i from n); end"
            }
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
        }]);
        if engine == Engine::Postgres {
            bench.setup(&[
                "create trigger slow before insert on {s}.people for each row execute function {s}.slow()",
            ]);
        }
        let content = format!("id,name,note\n{}", numbered(2, 300));
        let import = bench.import("people", &["id", "name", "note"], &content);
        let session = bench.plain.clone();
        let canceller = thread::spawn(move || {
            thread::sleep(Duration::from_millis(500));
            block_on(session.cancel()).unwrap();
        });
        let outcome = block_on(bench.plain.import(&import));
        canceller.join().unwrap();
        assert_eq!(
            (outcome, bench.people().len()),
            (Err(Error::Cancelled), 1),
            "{engine:?}"
        );
    }
}

#[test]
fn stop_frees_an_import_that_waits_for_a_lock() {
    for (engine, lock) in [
        (Engine::Postgres, "lock table {s}.people in share mode"),
        (Engine::Mysql, "select * from {s}.people for update"),
    ] {
        let mut bench = Bench::new(engine);
        let holder = connect(&bench.profile, bench.password).unwrap();
        exec(&holder, "begin");
        exec(&holder, &lock.replace("{s}", &bench.schema));
        let import = bench.import("people", &["id", "name"], "id,name\n2,bob\n");
        let session = bench.plain.clone();
        let (finished, waited) = mpsc::channel();
        let importer = thread::spawn(move || finished.send(block_on(session.import(&import))));
        thread::sleep(Duration::from_millis(500));
        block_on(bench.plain.cancel()).unwrap();
        let outcome = waited.recv_timeout(Duration::from_secs(10));
        exec(&holder, "rollback");
        importer.join().unwrap().unwrap_or_default();
        assert_eq!(outcome, Ok(Err(Error::Cancelled)), "{engine:?}");
        assert_eq!(bench.people().len(), 1, "{engine:?}");
    }
}

#[test]
fn an_import_writes_what_the_file_holds_or_nothing_whatever_character_set_the_session_uses() {
    for (engine, setting, restore) in [
        (Engine::Mysql, "set names latin1", "set names utf8mb4"),
        (
            Engine::Postgres,
            "set client_encoding = 'latin1'",
            "set client_encoding = 'UTF8'",
        ),
    ] {
        let mut bench = Bench::new(engine);
        let import = bench.import("people", &["id", "name"], "id,name\n2,é\n");
        exec(&bench.plain, setting);
        let joined = block_on(bench.plain.import(&import));
        exec(&bench.prod, setting);
        let tried = bench.safe_import(&import, true);
        exec(&bench.plain, restore);
        let refused = Some(Error::Refused(Refusal::SessionSettings));
        assert_eq!(joined.err(), refused, "{engine:?}");
        assert_eq!(tried.err(), refused, "{engine:?} safe run");
        assert_eq!(bench.people(), ["1|ann|<null>"], "{engine:?}");
    }
}
