mod support;

use std::{fs, path::PathBuf, sync::Arc, thread, time::Duration};

use raica_domain::{
    Capture, Cell, CommitMode, ConnectionId, ConnectionProfile, Engine, Environment, Error, NoUndo,
    Outcome, PageRequest, Refusal, Reversibility, RowChange, SafeRun, Session, Skip, Skipped,
    TableRef, Verdict, Work, sql::Dialect,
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
    file: Option<PathBuf>,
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

fn as_prod(profile: &ConnectionProfile) -> ConnectionProfile {
    ConnectionProfile {
        environment: Environment::Prod,
        ..profile.clone()
    }
}

impl Bench {
    fn new(engine: Engine) -> Self {
        let id = ConnectionId::new().0.simple().to_string();
        let schema = format!("undo_{id}");
        let (profile, password, schema, file) = match engine.dialect() {
            Dialect::Postgres | Dialect::Mysql => {
                (server(engine, "raica"), Some("raica"), schema, None)
            }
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
        let prod = connect(&as_prod(&profile), password).unwrap();
        Self {
            engine,
            profile,
            password,
            schema,
            plain,
            prod,
            file,
        }
    }

    fn sql(&self, template: &str) -> String {
        template.replace("{s}", &self.schema)
    }

    fn setup(&self, statements: &[&str]) {
        for statement in statements {
            exec(&self.plain, &self.sql(statement));
        }
    }

    fn read(&self, query: &str) -> Vec<String> {
        let result = rows(&self.plain, &self.sql(query));
        result
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|cell| cell.as_text().unwrap_or("NULL"))
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .collect()
    }

    fn start(&self, work: Work) -> Result<Arc<dyn SafeRun>, Error> {
        block_on(self.prod.safe_run(None, work, 100, HOLD))
    }

    fn run(&self, statement: &str) -> Arc<dyn SafeRun> {
        self.start(Work::Script(vec![self.sql(statement)]))
            .unwrap_or_else(|error| panic!("{statement}: {error}"))
    }

    fn commit(&self, statement: &str) -> Arc<Capture> {
        ready(self.run(statement), statement)
    }

    fn save(&self, table: &str, changes: &[RowChange]) -> Arc<dyn SafeRun> {
        self.start(Work::Changes {
            table: TableRef {
                schema: self.schema.clone(),
                name: table.into(),
            },
            changes: changes.to_vec(),
        })
        .unwrap_or_else(|error| panic!("{changes:?}: {error}"))
    }

    fn commit_save(&self, table: &str, changes: &[RowChange]) -> Arc<Capture> {
        ready(self.save(table, changes), &format!("{changes:?}"))
    }

    fn save_refused(&self, table: &str, changes: &[RowChange]) -> NoUndo {
        let run = self.save(table, changes);
        let refused = match &run.report().undo {
            Reversibility::Refused(refused) => refused.clone(),
            other => panic!("{changes:?}: {other:?}"),
        };
        settle(run, false);
        refused
    }

    fn save_round_trip(&self, table: &str, changes: &[RowChange], snapshot: &str) {
        let before = self.read(snapshot);
        let capture = self.commit_save(table, changes);
        let after = self.read(snapshot);
        assert_ne!(before, after, "{changes:?} changed nothing");
        let rows = capture.rows.len();
        assert_eq!(self.undo(&capture, false), (rows, Vec::new()));
        assert_eq!(self.read(snapshot), after, "a rolled back undo wrote");
        assert_eq!(self.undo(&capture, true), (rows, Vec::new()));
        assert_eq!(self.read(snapshot), before, "{:?} {changes:?}", self.engine);
    }

    fn refused(&self, statement: &str) -> NoUndo {
        let run = self.run(statement);
        let refused = match &run.report().undo {
            Reversibility::Refused(refused) => refused.clone(),
            other => panic!("{statement}: {other:?}"),
        };
        settle(run, false);
        refused
    }

    fn undo(&self, capture: &Arc<Capture>, commit: bool) -> (usize, Vec<Skipped>) {
        let run = self
            .start(Work::Undo(capture.clone()))
            .unwrap_or_else(|error| panic!("undo: {error}"));
        let found = match &run.report().undo {
            Reversibility::Restores {
                restored,
                statements,
                skipped,
            } => {
                assert_eq!(statements.len(), restored.rows.len());
                (restored.rows.len(), skipped.clone())
            }
            other => panic!("{other:?}"),
        };
        settle(run, commit);
        found
    }

    fn undo_refused(&self, capture: &Arc<Capture>) -> NoUndo {
        match self.start(Work::Undo(capture.clone())) {
            Err(Error::Refused(Refusal::Undo(refused))) => refused,
            Err(error) => panic!("{error}"),
            Ok(_) => panic!("the undo was accepted"),
        }
    }

    fn round_trip(&self, statement: &str, rows: usize, snapshot: &str) {
        let before = self.read(snapshot);
        let capture = self.commit(statement);
        let after = self.read(snapshot);
        assert_ne!(before, after, "{statement} changed nothing");
        assert_eq!(capture.rows.len(), rows, "{statement}");
        assert_eq!(self.undo(&capture, false), (rows, Vec::new()));
        assert_eq!(self.read(snapshot), after, "a rolled back undo wrote");
        assert_eq!(self.undo(&capture, true), (rows, Vec::new()));
        assert_eq!(self.read(snapshot), before, "{statement}");
    }

    fn session_settings(&self, session: &Arc<dyn Session>, statements: &[&str]) {
        block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
        for statement in statements {
            exec(session, statement);
        }
        block_on(session.commit()).unwrap();
        block_on(session.set_commit_mode(CommitMode::Safe)).unwrap();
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
        if let Some(path) = &self.file {
            let _ = fs::remove_file(path);
        }
    }
}

fn settle(run: Arc<dyn SafeRun>, commit: bool) {
    run.decide(commit);
    let expected = if commit {
        Verdict::Committed
    } else {
        Verdict::RolledBack
    };
    assert_eq!(block_on(run.verdict()).unwrap(), expected);
}

fn ready(run: Arc<dyn SafeRun>, what: &str) -> Arc<Capture> {
    let capture = match &run.report().undo {
        Reversibility::Ready(capture) => capture.clone(),
        other => panic!("{what}: {other:?}"),
    };
    settle(run, true);
    capture
}

fn cells(pairs: &[(&str, Option<&str>)]) -> Vec<(String, Cell)> {
    pairs
        .iter()
        .map(|(column, value)| {
            let cell = value.map_or(Cell::Null, Cell::text);
            (column.to_string(), cell)
        })
        .collect()
}

fn update(id: &str, values: &[(&str, Option<&str>)]) -> RowChange {
    RowChange::Update {
        key: cells(&[("id", Some(id))]),
        values: cells(values),
    }
}

fn insert(values: &[(&str, Option<&str>)]) -> RowChange {
    RowChange::Insert {
        values: cells(values),
    }
}

fn delete(id: &str) -> RowChange {
    RowChange::Delete {
        key: cells(&[("id", Some(id))]),
    }
}

fn skipped(key: &str, why: Skip) -> Skipped {
    Skipped {
        key: key.into(),
        why,
    }
}

const POSTGRES_SNAPSHOT: &str = "select t::text from {s}.v t order by id";

fn postgres_values(bench: &Bench) {
    bench.setup(&[
        "create type {s}.mood as enum ('calm', 'it''s loud')",
        "create table {s}.v (id int primary key, price numeric(30,10), seen timestamptz, \
         wall timestamp(3), day date, clock timetz, span interval, raw bytea, doc jsonb, \
         loose json, name text, code char(5), ratio float8, small float4, tags text[], \
         flag boolean, uid uuid, mood {s}.mood, address inet, huge numeric)",
        "insert into {s}.v values (1, 12345678901234567890.0000000001, \
         '2024-03-10 02:30:00.123456+07', '1999-12-31 23:59:59.999', '0044-03-15 BC', \
         '23:59:59.5+05:30', '1 year 2 mons -3 days 04:05:06.789', \
         decode('00275cff0a0d', 'hex'), '{\"a\": 1.50, \"u\": \"é\\\"q\"}', \
         '{ \"b\":1,  \"b\":2 }', E'O''Brien \\\\ \"q\" 🦦 Tiếng Việt\\n\\t%_', 'ab', \
         0.1::float8 + 0.2::float8, 1.2345678, array['a b', 'c,d', 'e\"f', null, ''], true, \
         '6f9619ff-8b86-d011-b42d-00c04fc964ff', 'it''s loud', '10.0.0.1/8', \
         '-0.000000000000000000000000000001')",
        "insert into {s}.v (id) values (2)",
        "insert into {s}.v values (3, -0.5, 'infinity', '-infinity', 'infinity', '00:00+00', \
         '-1 microsecond', '', 'null', '\"\"', '', '', 'NaN', '-Infinity', '{}', false, \
         null, 'calm', '::1', 'NaN')",
    ]);
}

const POSTGRES_UPDATE: &str = "update {s}.v set price = 1, seen = now(), wall = now(), \
    day = '2000-01-01', clock = '01:00+01', span = '1 day', raw = '\\x01', doc = '[1]', \
    loose = '2', name = 'gone', code = 'zz', ratio = 9, small = 9, tags = array['z'], \
    flag = null, uid = null, mood = 'calm', address = null, huge = 7";

#[test]
fn postgres_undo_puts_every_value_back() {
    let bench = Bench::new(Engine::Postgres);
    postgres_values(&bench);
    bench.round_trip(POSTGRES_UPDATE, 3, POSTGRES_SNAPSHOT);
    bench.round_trip("delete from {s}.v", 3, POSTGRES_SNAPSHOT);
}

#[test]
fn postgres_undo_is_not_moved_by_session_settings() {
    let bench = Bench::new(Engine::Postgres);
    postgres_values(&bench);
    let settings = "select concat_ws(';', current_setting('datestyle'), \
        current_setting('timezone'), current_setting('intervalstyle'), \
        current_setting('bytea_output'), current_setting('extra_float_digits'))";
    bench.session_settings(
        &bench.prod,
        &[
            "set datestyle = 'German, DMY'",
            "set timezone = 'Asia/Kolkata'",
            "set intervalstyle = 'sql_standard'",
            "set bytea_output = 'escape'",
            "set extra_float_digits = -5",
        ],
    );
    let chosen = texts(&rows(&bench.prod, settings), 0);
    let before = bench.read(POSTGRES_SNAPSHOT);
    let run = bench.run("delete from {s}.v where seen < '01.01.2030' or seen is null");
    let capture = match &run.report().undo {
        Reversibility::Ready(capture) => capture.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(capture.rows.len(), 2);
    settle(run, true);
    assert_eq!(texts(&rows(&bench.prod, settings), 0), chosen);
    bench.session_settings(
        &bench.prod,
        &[
            "set datestyle = 'SQL, MDY'",
            "set timezone = 'America/St_Johns'",
        ],
    );
    assert_eq!(bench.undo(&capture, true), (2, Vec::new()));
    assert_eq!(bench.read(POSTGRES_SNAPSHOT), before);
}

const MYSQL_SNAPSHOT: &str = "select id, price, unix_timestamp(seen), wall, day, span, \
    hex(raw), hex(body), doc, hex(name), hex(latin), hex(code), ratio, mood, tags, \
    hex(flags), born, big, hex(note) from {s}.v order by id";

fn mysql_values(bench: &Bench) {
    bench.setup(&[
        "create table {s}.v (id int primary key auto_increment, price decimal(30,10), \
         seen timestamp(6) null, wall datetime(3), day date, span time(6), raw varbinary(64), \
         body mediumblob, doc json, name varchar(200), latin varchar(50) character set latin1, \
         code binary(4), ratio double, mood enum('calm', 'it''s loud'), tags set('a', 'b'), \
         flags bit(12), born year, big bigint unsigned, note text)",
        "insert into {s}.v values (1, 12345678901234567890.0000000001, \
         '2024-03-10 02:30:00.123456', '1999-12-31 23:59:59.999', '1000-01-01', \
         '-838:59:59.000000', x'00275cff0a0d1a', x'ff00', \
         '{\"a\": 1.50, \"u\": \"é\\\\\"q\"}', 'O''Brien \\\\ \"q\" 🦦 Tiếng Việt\\n\\t%_', \
         'café ''\\\\', x'0102', 0.30000000000000004, 'it''s loud', 'a,b', b'101010101010', \
         2024, 18446744073709551615, 'trailing   ')",
        "insert into {s}.v (id) values (2)",
        "set sql_mode = 'NO_AUTO_VALUE_ON_ZERO'",
        "insert into {s}.v values (0, -0.5, '1970-01-02 00:00:00', '9999-12-31 23:59:59', \
         '9999-12-31', '00:00:00', '', '', '\"\"', '', '', '', -1.7976931348623157e308, 'calm', \
         '', b'0', 1901, 0, '')",
    ]);
}

const MYSQL_UPDATE: &str = "update {s}.v set price = 1, seen = now(), wall = now(), \
    day = '2000-01-01', span = '01:00', raw = x'01', body = x'02', doc = '[1]', name = 'gone', \
    latin = 'z', code = x'ff', ratio = 9, mood = 'calm', tags = 'a', flags = b'1', born = 2000, \
    big = 1, note = null";

#[test]
fn mysql_undo_puts_every_value_back() {
    let bench = Bench::new(Engine::Mysql);
    mysql_values(&bench);
    bench.round_trip(MYSQL_UPDATE, 3, MYSQL_SNAPSHOT);
    bench.round_trip("delete from {s}.v", 3, MYSQL_SNAPSHOT);
}

#[test]
fn mysql_undo_is_not_moved_by_session_settings() {
    let bench = Bench::new(Engine::Mysql);
    mysql_values(&bench);
    bench.session_settings(&bench.plain, &["set time_zone = '+00:00'"]);
    let settings = "select concat_ws(';', @@time_zone, @@sql_mode)";
    let before = bench.read(MYSQL_SNAPSHOT);
    bench.session_settings(&bench.prod, &["set time_zone = '+07:00'"]);
    let chosen = texts(&rows(&bench.prod, settings), 0);
    let capture =
        bench.commit("delete from {s}.v where seen < '2024-03-10 09:30:00.2' or seen is null");
    assert_eq!(capture.rows.len(), 3);
    assert_eq!(texts(&rows(&bench.prod, settings), 0), chosen);
    bench.session_settings(&bench.prod, &["set time_zone = '-09:30'"]);
    let chosen = texts(&rows(&bench.prod, settings), 0);
    assert_eq!(bench.undo(&capture, true), (3, Vec::new()));
    assert_eq!(texts(&rows(&bench.prod, settings), 0), chosen);
    assert_eq!(bench.read(MYSQL_SNAPSHOT), before);
}

#[test]
fn mysql_undo_keeps_an_automatic_update_time() {
    let bench = Bench::new(Engine::Mysql);
    bench.setup(&[
        "create table {s}.v (id int primary key, name varchar(20), \
         changed timestamp(6) not null default current_timestamp(6) \
         on update current_timestamp(6))",
        "insert into {s}.v values (1, 'one', '2001-02-03 04:05:06.000007'), \
         (2, 'two', '2002-02-03 04:05:06')",
    ]);
    let snapshot = "select id, name, changed from {s}.v order by id";
    bench.round_trip("update {s}.v set name = 'new'", 2, snapshot);
    bench.round_trip(
        "update {s}.v set name = 'kept', changed = changed where id = 1",
        1,
        snapshot,
    );
    bench.round_trip("delete from {s}.v where id = 2", 1, snapshot);
}

const SQLITE_SNAPSHOT: &str = "select rowid, quote(id), quote(price), typeof(price), \
    quote(seen), quote(raw), quote(doc), quote(name), quote(ratio), quote(loose), \
    typeof(loose) from v order by 1";

#[test]
fn sqlite_undo_puts_every_value_back() {
    let bench = Bench::new(Engine::Sqlite);
    bench.setup(&[
        "create table v (id integer primary key, price decimal(10,2), seen text, raw blob, \
         doc json, name text, ratio real, loose)",
        "insert into v values (1, 12.34, '2024-03-10T02:30:00.123456+07:00', \
         x'00275cff0a', '{\"a\": 1.50}', 'O''Brien \\ \"q\" 🦦 Tiếng Việt\n\t%_', \
         0.1 + 0.2, 9223372036854775807)",
        "insert into v (id) values (2)",
        "insert into v values (3, -9223372036854775808, '', x'', 'null', \
         cast(x'610062' as text), 1.7976931348623157e308, -9e999)",
        "insert into v values (4, 0.1, 'x', x'01', '[]', cast(x'ff' as text), 5e-324, '1')",
    ]);
    bench.round_trip(
        "update v set price = 1, seen = datetime('now'), raw = x'02', doc = '[1]', \
         name = 'gone', ratio = 9, loose = 'z'",
        4,
        SQLITE_SNAPSHOT,
    );
    bench.round_trip("delete from v", 4, SQLITE_SNAPSHOT);
}

#[test]
fn sqlite_undo_gives_a_deleted_row_its_rowid_back() {
    let bench = Bench::new(Engine::Sqlite);
    bench.setup(&[
        "create table named (code text primary key, note text)",
        "insert into named (rowid, code, note) values (41, 'a', 'x'), (7, 'b', 'y')",
        "create table bare (a int, b text, c text, primary key (a, b)) without rowid",
        "insert into bare values (1, 'x', 'one'), (1, 'y', 'two')",
    ]);
    bench.round_trip(
        "delete from named where code = 'a'",
        1,
        "select rowid, code, note from named order by code",
    );
    bench.round_trip(
        "delete from bare",
        2,
        "select a, b, c from bare order by a, b",
    );
    bench.round_trip(
        "update bare set c = 'z' where b = 'y'",
        1,
        "select a, b, c from bare order by a, b",
    );
}

fn people(bench: &Bench) {
    bench.setup(&[
        "create table {s}.people (id int primary key, name varchar(40), note varchar(40))",
        "insert into {s}.people values (1, 'ann', null), (2, 'bob', null), (3, 'cam', null)",
    ]);
}

fn listing(bench: &Bench) -> Vec<String> {
    bench.read("select id, name, note from {s}.people order by id")
}

#[test]
fn a_row_someone_else_changed_is_listed_and_not_overwritten() {
    for engine in ENGINES {
        let bench = Bench::new(engine);
        people(&bench);
        let label = |id: u32| match engine.dialect() {
            Dialect::Sqlite => format!("id={id}"),
            _ => format!("id='{id}'"),
        };
        let capture = bench.commit("update {s}.people set name = 'x'");
        bench.setup(&[
            "update {s}.people set note = 'theirs' where id = 1",
            "delete from {s}.people where id = 2",
        ]);
        assert_eq!(
            bench.undo(&capture, true),
            (
                1,
                vec![
                    skipped(&label(1), Skip::Changed),
                    skipped(&label(2), Skip::Gone)
                ]
            )
        );
        assert_eq!(listing(&bench), ["1|x|theirs", "3|cam|NULL"]);

        let capture = bench.commit("delete from {s}.people");
        bench.setup(&["insert into {s}.people values (1, 'new', null)"]);
        assert_eq!(
            bench.undo(&capture, true),
            (1, vec![skipped(&label(1), Skip::Present)])
        );
        assert_eq!(listing(&bench), ["1|new|NULL", "3|cam|NULL"]);
    }
}

#[test]
fn rows_the_statement_left_as_they_were_are_not_part_of_the_undo() {
    for engine in ENGINES {
        let bench = Bench::new(engine);
        people(&bench);
        bench.setup(&["update {s}.people set name = 'same' where id = 2"]);
        bench.round_trip(
            "update {s}.people set name = 'same' where id in (1, 2, 3)",
            2,
            "select id, name from {s}.people order by id",
        );
        bench.setup(&["update {s}.people set name = 'same'"]);
        assert_eq!(
            bench.refused("update {s}.people set name = 'same'"),
            NoUndo::Unchanged,
            "{engine:?}"
        );
    }
}

#[test]
fn a_change_of_case_counts_as_someone_elses_change() {
    let bench = Bench::new(Engine::Mysql);
    bench.setup(&[
        "create table {s}.words (word varchar(20) primary key, meaning varchar(20))",
        "insert into {s}.words values ('abc', 'one'), ('def', 'two')",
    ]);
    let capture = bench.commit("update {s}.words set meaning = 'same'");
    bench.setup(&["update {s}.words set meaning = 'Same' where word = 'abc'"]);
    let (restored, left) = bench.undo(&capture, true);
    assert_eq!((restored, left.len()), (1, 1));
    assert_eq!(left[0].why, Skip::Changed);

    let capture = bench.commit("delete from {s}.words");
    bench.setup(&["insert into {s}.words values ('ABC', 'theirs')"]);
    let (restored, left) = bench.undo(&capture, true);
    assert_eq!((restored, left.len()), (1, 1));
    assert_eq!(left[0].why, Skip::Present);
    assert_eq!(
        bench.read("select word, meaning from {s}.words order by word"),
        ["ABC|theirs", "def|two"]
    );
}

#[test]
fn a_thousand_rows_can_be_undone_and_one_more_cannot() {
    for engine in ENGINES {
        let bench = Bench::new(engine);
        bench.setup(&["create table {s}.n (a int, b int, v int, primary key (a, b))"]);
        let values: Vec<String> = (0..1001).map(|n| format!("(1, {n}, {n})")).collect();
        bench.setup(&[&format!("insert into {{s}}.n values {}", values.join(", "))]);
        let snapshot = "select sum(v), count(*) from {s}.n";
        assert_eq!(
            bench.refused("update {s}.n set v = 0"),
            NoUndo::TooManyRows(1000),
            "{engine:?}"
        );
        bench.round_trip("update {s}.n set v = -1 where b < 1000", 1000, snapshot);
        bench.round_trip("delete from {s}.n where b < 1000", 1000, snapshot);
    }
}

#[test]
fn old_values_too_large_to_keep_are_refused() {
    for engine in ENGINES {
        let bench = Bench::new(engine);
        let (kind, filler) = match engine.dialect() {
            Dialect::Postgres => ("text", "repeat('x', 1048576)"),
            Dialect::Mysql => ("mediumtext", "repeat('x', 1048576)"),
            Dialect::Sqlite => ("text", "printf('%.*c', 1048576, 'x')"),
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
        };
        bench.setup(&[&format!(
            "create table {{s}}.big (id int primary key, body {kind})"
        )]);
        for id in 1..=9 {
            bench.setup(&[&format!("insert into {{s}}.big values ({id}, {filler})")]);
        }
        assert_eq!(
            bench.refused("delete from {s}.big where id > 0"),
            NoUndo::TooLarge,
            "{engine:?}"
        );
    }
}

fn refusals_everywhere(bench: &Bench) {
    people(bench);
    bench.setup(&[
        "create table {s}.loose (id int, name varchar(10))",
        "insert into {s}.loose values (1, 'a')",
        "create view {s}.seen as select * from {s}.people",
    ]);
    assert_eq!(
        bench.refused("update {s}.loose set name = 'b'"),
        NoUndo::NoPrimaryKey
    );
    assert_eq!(
        bench.refused("update {s}.people set id = id + 10"),
        NoUndo::KeyChanged("id".into())
    );
    assert_eq!(
        bench.refused("update {s}.people set name = 'x' where id = 99"),
        NoUndo::NoRows
    );
    assert_eq!(
        bench.refused("insert into {s}.people values (9, 'i', null)"),
        NoUndo::Statement
    );
    assert_eq!(
        bench.refused("delete from {s}.people where id in (select id from {s}.loose)"),
        NoUndo::Subquery
    );
    let two = bench
        .start(Work::Script(vec![
            bench.sql("delete from {s}.people where id = 1"),
            bench.sql("delete from {s}.people where id = 2"),
        ]))
        .unwrap();
    assert_eq!(two.report().undo, Reversibility::Refused(NoUndo::Script));
    settle(two, false);
    let reads = bench.run("select 1");
    assert_eq!(reads.report().undo, Reversibility::Nothing);
    settle(reads, false);

    let run = bench.run("update {s}.loose set name = 'anyway'");
    settle(run, true);
    assert_eq!(bench.read("select name from {s}.loose"), ["anyway"]);
}

#[test]
fn postgres_refuses_what_it_cannot_undo_and_says_why() {
    let bench = Bench::new(Engine::Postgres);
    refusals_everywhere(&bench);
    bench.setup(&[
        "create table {s}.fired (id int primary key, n int)",
        "create function {s}.noop() returns trigger language plpgsql as 'begin return new; end'",
        "create trigger bump before update on {s}.fired for each row execute function {s}.noop()",
        "insert into {s}.fired values (1, 1)",
        "create table {s}.parent (id int primary key, n int)",
        "create table {s}.child (id int primary key, \
         parent_id int references {s}.parent on delete cascade)",
        "insert into {s}.parent values (1, 1)",
        "insert into {s}.child values (1, 1)",
        "create table {s}.made (id int primary key, n int, twice int generated always as (n * 2) stored)",
        "insert into {s}.made (id, n) values (1, 1)",
        "create table {s}.numbered (id int generated always as identity primary key, n int)",
        "insert into {s}.numbered (n) values (1)",
        "create table {s}.split (id int primary key, n int) partition by range (id)",
        "create table {s}.split_one partition of {s}.split for values from (0) to (10)",
        "insert into {s}.split values (1, 1)",
        "create table {s}.base (id int primary key, n int)",
        "create table {s}.heir () inherits ({s}.base)",
        "insert into {s}.base values (1, 1)",
        "create table {s}.priced (id int primary key, cost money)",
        "insert into {s}.priced values (1, 1)",
        "create table {s}.ruled (id int primary key, n int)",
        "create rule quiet as on delete to {s}.ruled do instead nothing",
        "create temporary table passing (id int primary key, n int)",
    ]);
    for (statement, expected) in [
        ("update {s}.fired set n = 2", NoUndo::Trigger("bump".into())),
        (
            "update {s}.parent set n = 2",
            NoUndo::Cascade("child_parent_id_fkey".into()),
        ),
        (
            "delete from {s}.child",
            NoUndo::Cascade("child_parent_id_fkey".into()),
        ),
        (
            "update {s}.made set n = 2",
            NoUndo::Generated("twice".into()),
        ),
        (
            "update {s}.numbered set n = 2",
            NoUndo::Identity("id".into()),
        ),
        ("update {s}.split set n = 2", NoUndo::Partitioned),
        ("update {s}.split_one set n = 2", NoUndo::Partitioned),
        ("update {s}.base set n = 2", NoUndo::Inherited),
        ("update {s}.heir set n = 2", NoUndo::Inherited),
        (
            "update {s}.priced set cost = 2",
            NoUndo::ColumnType {
                column: "cost".into(),
                type_name: "money".into(),
            },
        ),
        ("delete from {s}.ruled", NoUndo::Rewritten),
        ("update {s}.seen set name = 'x'", NoUndo::NotATable),
    ] {
        assert_eq!(bench.refused(statement), expected, "{statement}");
    }
}

#[test]
fn mysql_refuses_what_it_cannot_undo_and_says_why() {
    let bench = Bench::new(Engine::Mysql);
    refusals_everywhere(&bench);
    bench.setup(&[
        "create table {s}.fired (id int primary key, n int)",
        "create trigger {s}.bump before update on {s}.fired for each row set new.n = new.n",
        "insert into {s}.fired values (1, 1)",
        "create table {s}.parent (id int primary key, n int)",
        "create table {s}.child (id int primary key, parent_id int, \
         constraint owned foreign key (parent_id) references {s}.parent (id) on delete set null)",
        "insert into {s}.parent values (1, 1)",
        "insert into {s}.child values (1, 1)",
        "create table {s}.made (id int primary key, n int, twice int as (n * 2))",
        "insert into {s}.made (id, n) values (1, 1)",
        "create table {s}.split (id int primary key, n int) partition by hash (id) partitions 2",
        "insert into {s}.split values (1, 1)",
        "create table {s}.rounded (id int primary key, ratio float)",
        "insert into {s}.rounded values (1, 1.2345678)",
    ]);
    for (statement, expected) in [
        ("update {s}.fired set n = 2", NoUndo::Trigger("bump".into())),
        (
            "update {s}.parent set n = 2",
            NoUndo::Cascade("owned".into()),
        ),
        ("delete from {s}.child", NoUndo::Cascade("owned".into())),
        (
            "update {s}.made set n = 2",
            NoUndo::Generated("twice".into()),
        ),
        ("update {s}.split set n = 2", NoUndo::Partitioned),
        (
            "update {s}.rounded set ratio = 2",
            NoUndo::ColumnType {
                column: "ratio".into(),
                type_name: "float".into(),
            },
        ),
        ("update {s}.seen set name = 'x'", NoUndo::NotATable),
    ] {
        assert_eq!(bench.refused(statement), expected, "{statement}");
    }
}

#[test]
fn mysql_refuses_json_that_would_come_back_as_a_string() {
    let bench = Bench::new(Engine::Mysql);
    bench.setup(&[
        "create table {s}.v (id int primary key, doc json, n int)",
        "insert into {s}.v values (1, json_object('at', cast('2024-01-01 10:00:00' as datetime)), 1)",
        "insert into {s}.v values (2, json_object('price', cast(1.50 as decimal(10,2))), 1)",
        "insert into {s}.v values (3, json_object('bytes', x'0102'), 1)",
        "insert into {s}.v values (4, '{\"at\": \"2024-01-01 10:00:00.000000\", \"x\": 0.30000000000000004}', 1)",
    ]);
    for id in 1..=3 {
        assert_eq!(
            bench.refused(&format!("update {{s}}.v set n = 2 where id = {id}")),
            NoUndo::TypedJson("doc".into()),
            "{id}"
        );
    }
    let snapshot = "select id, json_type(doc->'$.at'), doc->'$.x' = 0.30000000000000004e0, n \
        from {s}.v order by id";
    bench.round_trip("delete from {s}.v where id = 4", 1, snapshot);
}

#[test]
fn undo_leaves_columns_the_statement_did_not_change() {
    for engine in ENGINES {
        let bench = Bench::new(engine);
        people(&bench);
        let run = bench.run("update {s}.people set name = 'x' where id = 1");
        let capture = match &run.report().undo {
            Reversibility::Ready(capture) => capture.clone(),
            other => panic!("{other:?}"),
        };
        settle(run, true);
        let undo = bench.start(Work::Undo(capture)).unwrap();
        assert_eq!(undo.report().executions[0].outcome, Outcome::Affected(1));
        settle(undo, true);
        assert_eq!(listing(&bench), ["1|ann|NULL", "2|bob|NULL", "3|cam|NULL"]);
    }
}

#[test]
fn mysql_refuses_an_account_that_cannot_see_every_trigger_and_key() {
    let bench = Bench::new(Engine::Mysql);
    people(&bench);
    let user = &bench.schema[..30];
    bench.setup(&[
        &format!("create user '{user}'@'%' identified by 'raica'"),
        &format!("grant all on {{s}}.* to '{user}'@'%'"),
    ]);
    let limited = ConnectionProfile {
        user: user.into(),
        database: bench.schema.clone(),
        ..as_prod(&bench.profile)
    };
    let session = connect(&limited, Some("raica")).unwrap();
    let script = vec![bench.sql("delete from {s}.people")];
    let run = block_on(session.safe_run(None, Work::Script(script), 10, HOLD)).unwrap();
    let report = run.report().undo.clone();
    settle(run, false);
    bench.setup(&[&format!("drop user '{user}'@'%'")]);
    assert_eq!(report, Reversibility::Refused(NoUndo::Hidden));
}

#[test]
fn sqlite_refuses_what_it_cannot_undo_and_says_why() {
    let bench = Bench::new(Engine::Sqlite);
    refusals_everywhere(&bench);
    bench.setup(&[
        "create table fired (id integer primary key, n int)",
        "create trigger bump after update on fired begin select 1; end",
        "insert into fired values (1, 1)",
        "create table parent (id integer primary key, n int)",
        "create table child (id integer primary key, \
         parent_id int references parent on delete cascade)",
        "insert into parent values (1, 1)",
        "insert into child values (1, 1)",
        "create table made (id integer primary key, n int, twice int as (n * 2))",
        "insert into made (id, n) values (1, 1)",
        "create table swapping (id integer primary key, code text unique on conflict replace)",
        "insert into swapping values (1, 'a'), (2, 'b')",
        "create table nullable (code text primary key, n int)",
        "insert into nullable values (null, 1), (null, 2)",
        "create virtual table search using fts5 (body)",
        "insert into search values ('x')",
    ]);
    for (statement, expected) in [
        ("update fired set n = 2", NoUndo::Trigger("bump".into())),
        ("update parent set n = 2", NoUndo::Cascade("parent".into())),
        ("delete from child", NoUndo::Cascade("child".into())),
        ("update made set n = 2", NoUndo::Generated("twice".into())),
        (
            "update swapping set code = 'b' where id = 1",
            NoUndo::Replacing,
        ),
        ("update nullable set n = 3", NoUndo::NullKey),
        (
            "update people set rowid = 7 where id = 1",
            NoUndo::KeyChanged("rowid".into()),
        ),
        ("delete from search", NoUndo::NotATable),
    ] {
        assert_eq!(bench.refused(statement), expected, "{statement}");
    }
}

#[test]
fn undo_is_refused_once_the_table_is_not_the_same() {
    for engine in ENGINES {
        let bench = Bench::new(engine);
        people(&bench);
        let capture = bench.commit("update {s}.people set name = 'x'");
        let trigger = match engine.dialect() {
            Dialect::Postgres => {
                bench.setup(&[
                    "create function {s}.noop() returns trigger language plpgsql \
                     as 'begin return new; end'",
                ]);
                "create trigger late before update on {s}.people for each row \
                 execute function {s}.noop()"
            }
            Dialect::Mysql => {
                "create trigger {s}.late before update on {s}.people for each row \
                 set new.note = 'fired'"
            }
            Dialect::Sqlite => "create trigger late after update on people begin select 1; end",
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
        };
        bench.setup(&[trigger]);
        assert_eq!(bench.undo_refused(&capture), NoUndo::Trigger("late".into()));
        let drop = match engine.dialect() {
            Dialect::Postgres => "drop trigger late on {s}.people",
            Dialect::Mysql => "drop trigger {s}.late",
            Dialect::Sqlite => "drop trigger late",
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
        };
        bench.setup(&[drop, "alter table {s}.people add column extra int"]);
        assert_eq!(bench.undo_refused(&capture), NoUndo::TableChanged);
        bench.setup(&["alter table {s}.people drop column extra"]);

        let mut elsewhere = Capture::clone(&capture);
        elsewhere.target.origin[0].push('0');
        assert_eq!(
            bench.undo_refused(&Arc::new(elsewhere)),
            NoUndo::OtherServer
        );
        assert_eq!(listing(&bench), ["1|x|NULL", "2|x|NULL", "3|x|NULL"]);
        assert_eq!(bench.undo(&capture, true).0, 3);
    }
}

#[test]
fn an_undo_that_would_not_read_back_writes_nothing() {
    for (engine, column, unstorable) in [
        (Engine::Postgres, "numeric(10,2)", "'1.005'"),
        (Engine::Mysql, "decimal(10,2)", "'1.005'"),
        (Engine::Sqlite, "text", "5"),
    ] {
        let bench = Bench::new(engine);
        bench.setup(&[
            &format!("create table {{s}}.v (id int primary key, n {column})"),
            "insert into {s}.v values (1, '1.00'), (2, '2.00')",
        ]);
        let capture = bench.commit("update {s}.v set n = '9.00'");
        let mut spoiled = Capture::clone(&capture);
        spoiled.rows[1].before.as_mut().unwrap()[1] = unstorable.into();
        assert!(
            matches!(bench.undo_refused(&Arc::new(spoiled)), NoUndo::ReadBack(_)),
            "{engine:?}"
        );
        assert_eq!(
            bench.read("select n from {s}.v order by id").len(),
            2,
            "{engine:?}"
        );
        let kept = bench.read("select id from {s}.v where n = '9.00' order by id");
        assert_eq!(kept, ["1", "2"], "{engine:?}");
    }
}

#[test]
fn postgres_still_runs_a_statement_whose_old_rows_cannot_be_read() {
    let bench = Bench::new(Engine::Postgres);
    people(&bench);
    let role = bench.schema.clone();
    bench.setup(&[
        &format!("create role {role} login password 'raica'"),
        &format!("grant usage on schema {{s}} to {role}"),
        &format!("grant select (id), update on {{s}}.people to {role}"),
    ]);
    let limited = ConnectionProfile {
        user: role.clone(),
        ..as_prod(&bench.profile)
    };
    let session = connect(&limited, Some("raica")).unwrap();
    let script = |name: &str| {
        Work::Script(vec![bench.sql(&format!(
            "update {{s}}.people set name = '{name}' where id = 1"
        ))])
    };
    let run = block_on(session.safe_run(None, script("z"), 10, HOLD)).unwrap();
    let blind = run.report().undo.clone();
    settle(run, true);
    let written = listing(&bench);
    bench.setup(&[&format!("grant select on {{s}}.people to {role}")]);
    let run = block_on(session.safe_run(None, script("y"), 10, HOLD)).unwrap();
    let sighted = run.report().undo.clone();
    settle(run, false);
    drop(session);
    bench.setup(&[
        &format!("drop owned by {role}"),
        &format!("drop role {role}"),
    ]);
    assert!(
        matches!(blind, Reversibility::Refused(NoUndo::Unreadable(_))),
        "{blind:?}"
    );
    assert_eq!(written, ["1|z|NULL", "2|bob|NULL", "3|cam|NULL"]);
    assert!(matches!(sighted, Reversibility::Ready(_)), "{sighted:?}");
}

#[test]
fn postgres_refuses_when_written_tables_are_not_reported() {
    let bench = Bench::new(Engine::Postgres);
    people(&bench);
    bench.session_settings(&bench.prod, &["set track_counts = off"]);
    assert_eq!(
        bench.refused("update {s}.people set name = 'z'"),
        NoUndo::Uncounted
    );
}

#[test]
fn postgres_refuses_when_a_row_appears_between_the_read_and_the_statement() {
    let bench = Bench::new(Engine::Postgres);
    people(&bench);
    let other = connect(&bench.profile, bench.password).unwrap();
    block_on(other.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(
        &other,
        &bench.sql("update {s}.people set note = 'held' where id = 1"),
    );
    exec(
        &other,
        &bench.sql("insert into {s}.people values (4, 'dee', null)"),
    );
    let prod = bench.prod.clone();
    let script = vec![bench.sql("update {s}.people set name = 'x'")];
    let worker = thread::spawn(move || {
        block_on(prod.safe_run(None, Work::Script(script), 10, HOLD)).unwrap()
    });
    thread::sleep(Duration::from_millis(700));
    block_on(other.commit()).unwrap();
    let run = worker.join().unwrap();
    assert_eq!(run.report().undo, Reversibility::Refused(NoUndo::Mismatch));
    settle(run, false);
}

#[test]
fn postgres_undo_is_refused_on_another_database() {
    let bench = Bench::new(Engine::Postgres);
    people(&bench);
    let capture = bench.commit("update {s}.people set name = 'x'");
    let database = &bench.schema;
    bench.setup(&[&format!("create database {database}")]);
    let other = server(Engine::Postgres, database);
    let plain = connect(&other, bench.password).unwrap();
    for statement in [
        "create schema {s}",
        "create table {s}.people (id int primary key, name varchar(40), note varchar(40))",
        "insert into {s}.people values (1, 'x', null)",
    ] {
        exec(&plain, &bench.sql(statement));
    }
    let prod = connect(&as_prod(&other), bench.password).unwrap();
    let refused = block_on(prod.safe_run(None, Work::Undo(capture), 10, HOLD)).map(drop);
    let kept = texts(&rows(&plain, &bench.sql("select name from {s}.people")), 0);
    drop(plain);
    drop(prod);
    exec(
        &bench.plain,
        &format!("drop database {database} with (force)"),
    );
    assert_eq!(
        refused,
        Err(Error::Refused(Refusal::Undo(NoUndo::OtherServer)))
    );
    assert_eq!(kept, ["x"]);
}

#[test]
fn undo_goes_back_to_the_same_table_whatever_the_search_path_says() {
    let bench = Bench::new(Engine::Postgres);
    people(&bench);
    let decoy = format!("{}_decoy", bench.schema);
    bench.setup(&[
        &format!("create schema {decoy}"),
        &format!(
            "create table {decoy}.people (id int primary key, name varchar(40), note varchar(40))"
        ),
        &format!("insert into {decoy}.people values (1, 'x', null)"),
    ]);
    block_on(bench.prod.use_schema(&bench.schema)).unwrap();
    let capture = bench.commit("update people set name = 'x'");
    block_on(bench.prod.use_schema(&decoy)).unwrap();
    assert_eq!(bench.undo(&capture, true).0, 3);
    let theirs = texts(
        &rows(&bench.plain, &format!("select name from {decoy}.people")),
        0,
    );
    bench.setup(&[&format!("drop schema {decoy} cascade")]);
    assert_eq!(theirs, ["x"]);
    assert_eq!(listing(&bench), ["1|ann|NULL", "2|bob|NULL", "3|cam|NULL"]);
}

#[test]
fn sqlite_undo_is_refused_when_the_file_was_replaced() {
    let bench = Bench::new(Engine::Sqlite);
    people(&bench);
    let capture = bench.commit("update people set name = 'x'");
    let path = bench.file.clone().unwrap();
    let copy = path.with_extension("copy");
    fs::copy(&path, &copy).unwrap();
    fs::rename(&copy, &path).unwrap();
    let prod = connect(&as_prod(&bench.profile), None).unwrap();
    let refused = block_on(prod.safe_run(None, Work::Undo(capture), 10, HOLD)).map(drop);
    assert_eq!(
        refused,
        Err(Error::Refused(Refusal::Undo(NoUndo::OtherServer)))
    );
}

const PEOPLE: &str = "select id, name, note from {s}.people order by id";

#[test]
fn grid_undo_reverses_updates_deletes_and_new_rows() {
    for engine in ENGINES {
        let bench = Bench::new(engine);
        people(&bench);
        bench.save_round_trip("people", &[update("1", &[("name", Some("x"))])], PEOPLE);
        bench.save_round_trip("people", &[delete("2")], PEOPLE);
        bench.save_round_trip(
            "people",
            &[insert(&[
                ("id", Some("9")),
                ("name", Some("O'Brien \\ 🦦")),
            ])],
            PEOPLE,
        );
        bench.save_round_trip(
            "people",
            &[
                delete("1"),
                update("2", &[("name", None), ("note", Some("seen"))]),
                insert(&[("id", Some("9")), ("name", Some("ivy"))]),
                insert(&[("id", Some("10"))]),
            ],
            PEOPLE,
        );
        bench.save_round_trip(
            "people",
            &[
                delete("1"),
                insert(&[("id", Some("1")), ("name", Some("again"))]),
            ],
            PEOPLE,
        );
    }
}

#[test]
fn grid_undo_removes_exactly_the_row_the_server_numbered() {
    for engine in ENGINES {
        let bench = Bench::new(engine);
        let id = match engine.dialect() {
            Dialect::Postgres => "serial primary key",
            Dialect::Mysql => "int auto_increment primary key",
            Dialect::Sqlite => "integer primary key",
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
        };
        bench.setup(&[
            &format!("create table {{s}}.t (id {id}, name varchar(20) default 'anon')"),
            "insert into {s}.t (name) values ('first'), ('anon')",
        ]);
        let snapshot = "select id, name from {s}.t order by id";
        let changes = [insert(&[]), insert(&[("name", Some("anon"))])];
        bench.save_round_trip("t", &changes, snapshot);
        bench.save_round_trip("t", &[insert(&[("id", Some("40"))])], snapshot);

        let capture = bench.commit_save("t", &changes);
        bench.setup(&["insert into {s}.t (name) values ('later')"]);
        let later = bench.read("select id from {s}.t where name = 'later'");
        assert_eq!(bench.undo(&capture, true), (2, Vec::new()), "{engine:?}");
        assert_eq!(
            bench.read("select name from {s}.t order by id"),
            ["first", "anon", "later"],
            "{engine:?}"
        );
        assert_eq!(
            bench.read("select id from {s}.t where name = 'later'"),
            later
        );
    }
}

#[test]
fn mysql_grid_undo_follows_a_number_typed_as_zero() {
    let bench = Bench::new(Engine::Mysql);
    bench.setup(&[
        "create table {s}.t (id int auto_increment primary key, name varchar(20))",
        "insert into {s}.t (name) values ('first')",
    ]);
    bench.save_round_trip(
        "t",
        &[insert(&[("id", Some("0")), ("name", Some("zero"))])],
        "select id, name from {s}.t order by id",
    );
}

#[test]
fn grid_undo_leaves_rows_someone_else_touched() {
    for engine in ENGINES {
        let bench = Bench::new(engine);
        people(&bench);
        let label = |id: u32| match engine.dialect() {
            Dialect::Sqlite => format!("id={id}"),
            _ => format!("id='{id}'"),
        };
        let capture = bench.commit_save(
            "people",
            &[
                delete("1"),
                update("2", &[("name", Some("x"))]),
                update("3", &[("name", Some("y"))]),
                insert(&[("id", Some("8")), ("name", Some("mine"))]),
                insert(&[("id", Some("9")), ("name", Some("mine"))]),
                insert(&[("id", Some("10")), ("name", Some("mine"))]),
            ],
        );
        bench.setup(&[
            "insert into {s}.people values (1, 'theirs', null)",
            "update {s}.people set note = 'theirs' where id = 2",
            "delete from {s}.people where id = 3",
            "update {s}.people set note = 'theirs' where id = 8",
            "delete from {s}.people where id = 9",
        ]);
        let (restored, mut left) = bench.undo(&capture, true);
        left.sort_by(|a, b| a.key.cmp(&b.key));
        assert_eq!(restored, 1, "{engine:?}");
        let mut expected = vec![
            skipped(&label(1), Skip::Present),
            skipped(&label(2), Skip::Changed),
            skipped(&label(3), Skip::Gone),
            skipped(&label(8), Skip::Changed),
            skipped(&label(9), Skip::Gone),
        ];
        expected.sort_by(|a, b| a.key.cmp(&b.key));
        assert_eq!(left, expected, "{engine:?}");
        assert_eq!(
            listing(&bench),
            ["1|theirs|NULL", "2|x|theirs", "8|mine|theirs"],
            "{engine:?}"
        );
    }
}

#[test]
fn grid_undo_writes_back_in_the_reverse_order() {
    for engine in ENGINES {
        let bench = Bench::new(engine);
        let parent = match engine.dialect() {
            Dialect::Mysql => "parent int, foreign key (parent) references {s}.tree (id)",
            Dialect::Postgres => "parent int references {s}.tree (id)",
            Dialect::Sqlite => "parent int references tree (id)",
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
        };
        bench.setup(&[
            &format!(
                "create table {{s}}.tree (id int primary key, code varchar(10) unique, {parent})"
            ),
            "insert into {s}.tree values (1, 'a', null), (2, 'b', null)",
        ]);
        let snapshot = "select id, code, parent from {s}.tree order by id";
        bench.save_round_trip(
            "tree",
            &[
                insert(&[("id", Some("3")), ("code", Some("c"))]),
                insert(&[
                    ("id", Some("4")),
                    ("code", Some("d")),
                    ("parent", Some("3")),
                ]),
            ],
            snapshot,
        );
        bench.save_round_trip(
            "tree",
            &[
                update("1", &[("code", Some("z"))]),
                update("2", &[("code", Some("a"))]),
            ],
            snapshot,
        );
        bench.setup(&["insert into {s}.tree values (5, 'e', null), (6, 'f', 5)"]);
        bench.save_round_trip("tree", &[delete("6"), delete("5")], snapshot);
    }
}

#[test]
fn postgres_grid_undo_reads_keys_under_session_settings() {
    let bench = Bench::new(Engine::Postgres);
    bench.setup(&[
        "create table {s}.seen (id timestamptz primary key, note text)",
        "insert into {s}.seen values ('2024-03-05 10:00:00+00', 'kept')",
    ]);
    bench.session_settings(
        &bench.prod,
        &[
            "set datestyle = 'German, DMY'",
            "set timezone = 'Asia/Ho_Chi_Minh'",
        ],
    );
    let key = texts(&rows(&bench.prod, &bench.sql("select id from {s}.seen")), 0).remove(0);
    let snapshot = "select id, note from {s}.seen order by id";
    let mut changes = vec![insert(&[("id", Some("06.03.2024 11:00:00"))])];
    bench.save_round_trip("seen", &changes, snapshot);
    changes.push(RowChange::Update {
        key: cells(&[("id", Some(key.as_str()))]),
        values: cells(&[("note", Some("changed"))]),
    });
    bench.save_round_trip("seen", &changes, snapshot);
}

#[test]
fn grid_saves_that_cannot_be_undone_say_why() {
    for engine in ENGINES {
        let bench = Bench::new(engine);
        people(&bench);
        assert_eq!(
            bench.save_refused("people", &[update("1", &[("id", Some("11"))])]),
            NoUndo::KeyChanged("id".into()),
            "{engine:?}"
        );
        assert_eq!(
            bench.save_refused("people", &[update("1", &[("name", Some("ann"))])]),
            NoUndo::Unchanged,
            "{engine:?}"
        );
        let many: Vec<RowChange> = (0..1001)
            .map(|id| insert(&[("id", Some(&(id + 100).to_string()))]))
            .collect();
        assert_eq!(
            bench.save_refused("people", &many),
            NoUndo::TooManyRows(1000),
            "{engine:?}"
        );
        let trigger = match engine.dialect() {
            Dialect::Postgres => {
                bench.setup(&[
                    "create function {s}.noop() returns trigger language plpgsql as 'begin return new; end'",
                    "create trigger late before insert on {s}.people for each row execute function {s}.noop()",
                ]);
                "late"
            }
            Dialect::Mysql => {
                bench.setup(&[
                    "create trigger {s}.late before insert on {s}.people for each row set @x = 1",
                ]);
                "late"
            }
            Dialect::Sqlite => {
                bench.setup(&["create trigger late before insert on people begin select 1; end"]);
                "late"
            }
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
        };
        assert_eq!(
            bench.save_refused("people", &[insert(&[("id", Some("9"))])]),
            NoUndo::Trigger(trigger.into()),
            "{engine:?}"
        );
        let run = bench.save("people", &[insert(&[("id", Some("9"))])]);
        settle(run, true);
        assert_eq!(listing(&bench).len(), 4, "{engine:?}");
    }
}

#[test]
fn mysql_grid_undo_is_refused_when_the_new_key_cannot_be_known() {
    let bench = Bench::new(Engine::Mysql);
    bench.setup(&[
        "create table {s}.t (id char(36) primary key default (uuid()), name varchar(20))",
        "create table {s}.n (id int primary key, name varchar(20))",
    ]);
    assert_eq!(
        bench.save_refused("t", &[insert(&[("name", Some("a"))])]),
        NoUndo::NewKey
    );
    bench.session_settings(&bench.prod, &["set sql_mode = ''"]);
    assert_eq!(
        bench.save_refused("n", &[insert(&[("id", Some("1.6"))])]),
        NoUndo::NewKey
    );
}

fn under_german_kolkata(session: &Arc<dyn Session>) {
    exec(session, "set datestyle = 'German'");
    exec(session, "set timezone = 'Asia/Kolkata'");
    exec(session, "set extra_float_digits = 0");
}

fn key_shown(session: &Arc<dyn Session>, bench: &Bench, table: &str, note: &str) -> Cell {
    let request = PageRequest {
        table: TableRef {
            schema: bench.schema.clone(),
            name: table.into(),
        },
        filter: Some(format!("note = '{note}'")),
        sort: Vec::new(),
        offset: 0,
        limit: 10,
    };
    block_on(session.fetch_page(&request)).unwrap().rows[0][0].clone()
}

#[test]
fn a_grid_save_changes_the_row_it_showed_whatever_the_session_formats() {
    let bench = Bench::new(Engine::Postgres);
    bench.setup(&[
        "create table {s}.slots (at timestamptz primary key, note text)",
        "insert into {s}.slots values ('2026-12-24 04:00:00+00', 'first'), \
         ('2026-12-24 07:30:00+00', 'other')",
        "create table {s}.ratios (at float8 primary key, note text)",
        "insert into {s}.ratios values (0.1::float8 + 0.2, 'first'), (0.3, 'other')",
    ]);
    for (table, manual) in [("slots", false), ("ratios", false), ("slots", true)] {
        let session = &bench.plain;
        under_german_kolkata(session);
        if manual {
            block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
            exec(
                session,
                &format!("update {}.{table} set note = note", bench.schema),
            );
        }
        let key = key_shown(session, &bench, table, "first");
        let change = RowChange::Update {
            key: vec![("at".into(), key)],
            values: vec![("note".into(), Cell::text("edited"))],
        };
        let target = TableRef {
            schema: bench.schema.clone(),
            name: table.into(),
        };
        assert_eq!(
            block_on(session.apply(&target, &[change])),
            Ok(1),
            "{table}"
        );
        assert_eq!(texts(&rows(session, "show datestyle"), 0), ["German, DMY"]);
        if manual {
            block_on(session.commit()).unwrap();
            block_on(session.set_commit_mode(CommitMode::Auto)).unwrap();
        }
        let notes = bench.read(&format!("select note from {{s}}.{table} order by at"));
        let expected = match table {
            "slots" => ["edited", "other"],
            _ => ["other", "edited"],
        };
        assert_eq!(notes, expected, "{table} manual {manual}");
        bench.setup(&[&format!(
            "update {{s}}.{table} set note = 'first' where note = 'edited'"
        )]);
    }
}

#[test]
fn a_grid_insert_by_an_account_without_table_wide_select_is_still_saved() {
    let bench = Bench::new(Engine::Postgres);
    people(&bench);
    let role = format!("writer_{}", ConnectionId::new().0.simple());
    bench.setup(&[
        &format!("create role {role} login password 'raica'"),
        &format!("grant usage on schema {{s}} to {role}"),
        &format!("grant insert, update, delete on {{s}}.people to {role}"),
        &format!("grant select (id, name, note) on {{s}}.people to {role}"),
    ]);
    let profile = ConnectionProfile {
        user: role.clone(),
        ..as_prod(&bench.profile)
    };
    let writer = connect(&profile, Some("raica")).unwrap();
    let work = Work::Changes {
        table: TableRef {
            schema: bench.schema.clone(),
            name: "people".into(),
        },
        changes: vec![insert(&[("id", Some("9")), ("name", Some("new"))])],
    };
    let saved = block_on(writer.safe_run(None, work, 1000, HOLD)).map(|run| {
        let undo = run.report().undo.clone();
        settle(run, true);
        undo
    });
    let stored = bench.read("select name from {s}.people where id = 9");
    drop(writer);
    bench.setup(&[
        &format!("drop owned by {role}"),
        &format!("drop role {role}"),
    ]);
    assert!(matches!(saved, Ok(Reversibility::Refused(_))), "{saved:?}");
    assert_eq!(stored, ["new"]);
}

#[test]
fn sqlite_a_row_the_table_skips_is_not_reported_as_added() {
    let bench = Bench::new(Engine::Sqlite);
    bench.setup(&[
        "create table held (id integer primary key on conflict ignore, note text)",
        "insert into held values (1, 'kept')",
    ]);
    let target = TableRef {
        schema: bench.schema.clone(),
        name: "held".into(),
    };
    let changes = vec![
        insert(&[("id", Some("2")), ("note", Some("new"))]),
        insert(&[("id", Some("1")), ("note", Some("typed"))]),
    ];
    let work = Work::Changes {
        table: target.clone(),
        changes: changes.clone(),
    };
    let rehearsed = block_on(bench.plain.safe_run(None, work, 10, HOLD))
        .map(|run| run.report().executions[0].outcome.clone());
    let skipped = Error::Conflict(Refusal::SkippedInsert);
    assert_eq!(rehearsed, Err(skipped.clone()));
    let saved = block_on(bench.plain.apply(&target, &changes));
    assert_eq!(saved, Err(skipped));
    assert_eq!(bench.read("select note from held order by id"), ["kept"]);
}

#[test]
fn mysql_undo_puts_text_back_whatever_character_set_the_session_uses() {
    let bench = Bench::new(Engine::Mysql);
    bench.setup(&[
        "create table {s}.v (id int primary key, doc json, mood enum('é', 'a\\\\b'), \
         name varchar(20))",
        "insert into {s}.v values (1, '{\"a\": \"é\\\\\\\\q\"}', 'é', 'é\\\\n'), \
         (2, '{\"a\": \"é\"}', 'a\\\\b', 'ü')",
    ]);
    let snapshot = "select id, hex(doc), hex(mood), hex(name) from {s}.v order by id";
    let before = bench.read(snapshot);
    let changed = [
        update(
            "1",
            &[
                ("doc", Some("[1]")),
                ("mood", Some("a\\b")),
                ("name", Some("z")),
            ],
        ),
        delete("2"),
    ];
    for setting in ["set names latin1", "set sql_mode = 'NO_BACKSLASH_ESCAPES'"] {
        let capture = bench.commit_save("v", &changed);
        bench.session_settings(&bench.prod, &[setting]);
        assert_eq!(bench.undo(&capture, true), (2, Vec::new()), "{setting}");
        assert_eq!(bench.read(snapshot), before, "{setting}");
        bench.session_settings(
            &bench.prod,
            &["set names utf8mb4", "set sql_mode = default"],
        );
    }
    bench.session_settings(&bench.prod, &["set names latin1"]);
    assert_eq!(
        bench.refused("delete from {s}.v where id > 0"),
        NoUndo::SessionSettings
    );
    bench.session_settings(
        &bench.prod,
        &["set names utf8mb4", "set sql_mode = 'NO_BACKSLASH_ESCAPES'"],
    );
    let capture = bench.commit("delete from {s}.v where id > 0");
    assert_eq!(bench.undo(&capture, true), (2, Vec::new()));
    assert_eq!(
        bench.read(snapshot),
        before,
        "captured with plain backslashes"
    );
}

#[test]
fn postgres_undo_puts_text_back_whatever_character_set_the_session_uses() {
    let bench = Bench::new(Engine::Postgres);
    bench.setup(&[
        "create table {s}.v (id int primary key, name text, doc jsonb)",
        "insert into {s}.v values (1, 'é', '{\"a\": \"é\"}'), (2, 'ü', null)",
    ]);
    let snapshot =
        "select id, encode(convert_to(name, 'UTF8'), 'hex'), doc::text from {s}.v order by id";
    let before = bench.read(snapshot);
    let capture = bench.commit_save("v", &[update("1", &[("name", Some("z"))]), delete("2")]);
    bench.session_settings(&bench.prod, &["set client_encoding = 'latin1'"]);
    assert_eq!(bench.undo(&capture, true), (2, Vec::new()));
    bench.session_settings(&bench.prod, &["set client_encoding = 'UTF8'"]);
    assert_eq!(bench.read(snapshot), before);
}
