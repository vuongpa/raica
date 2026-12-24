mod support;

use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use raica_domain::{
    ConnectionId, ConnectionProfile, Engine, Error, ReadLimits, Refusal, Result, ResultSet, Session,
};
use raica_drivers::registry;
use support::*;

const PASSWORD: Option<&str> = Some("raica");

fn server(engine: Engine, database: &str) -> ConnectionProfile {
    ConnectionProfile {
        engine,
        host: "127.0.0.1".into(),
        port: Some(if engine == Engine::Postgres {
            55433
        } else {
            53306
        }),
        user: if engine == Engine::Postgres {
            "postgres".into()
        } else {
            "root".into()
        },
        database: database.into(),
        ..Default::default()
    }
}

fn limits() -> ReadLimits {
    ReadLimits {
        rows: 100,
        bytes: 64 * 1024,
        cell_bytes: 1024,
        time: Duration::from_secs(10),
    }
}

fn read_with(
    profile: &ConnectionProfile,
    statement: &str,
    limits: ReadLimits,
) -> Result<ResultSet> {
    let driver = registry().driver(profile.engine).expect("driver");
    block_on(driver.read_only_query(profile, PASSWORD, statement, limits))
}

fn read(profile: &ConnectionProfile, statement: &str) -> Result<ResultSet> {
    read_with(profile, statement, limits())
}

fn first(result: &ResultSet) -> &str {
    result.rows[0][0].as_text().unwrap_or("NULL")
}

struct Postgres {
    schema: String,
    profile: ConnectionProfile,
    owner: Arc<dyn Session>,
}

impl Postgres {
    fn new() -> Self {
        let profile = server(Engine::Postgres, "raica");
        let owner = connect(&profile, PASSWORD).unwrap();
        let schema = format!("ro_{}", ConnectionId::new().0.simple());
        for statement in [
            format!("create schema {schema}"),
            format!("create table {schema}.t (id int primary key)"),
            format!("insert into {schema}.t values (1), (2)"),
            format!("create sequence {schema}.s"),
            format!(
                "create function {schema}.w() returns int language sql as $$ insert into {schema}.t values (3) returning id $$"
            ),
            format!(
                "create procedure {schema}.p() language plpgsql as $$ begin commit; insert into {schema}.t values (4); end $$"
            ),
        ] {
            exec(&owner, &statement);
        }
        Self {
            schema,
            profile,
            owner,
        }
    }

    fn untouched(&self) {
        let schema = &self.schema;
        let found = rows(
            &self.owner,
            &format!("select string_agg(id::text, ',' order by id) from {schema}.t"),
        );
        assert_eq!(first(&found), "1,2");
        let sequence = rows(&self.owner, &format!("select is_called from {schema}.s"));
        assert_eq!(first(&sequence), "f");
        let tables = rows(
            &self.owner,
            &format!("select count(*) from pg_tables where schemaname = '{schema}'"),
        );
        assert_eq!(first(&tables), "1");
    }
}

impl Drop for Postgres {
    fn drop(&mut self) {
        exec(&self.owner, &format!("drop schema {} cascade", self.schema));
    }
}

#[test]
fn postgres_read_only_queries_cannot_write_even_without_the_classifier() {
    let fixture = Postgres::new();
    let s = &fixture.schema;
    assert_eq!(
        first(&read(&fixture.profile, &format!("select count(*) from {s}.t")).unwrap()),
        "2"
    );
    for statement in [
        format!("insert into {s}.t values (9)"),
        format!("update {s}.t set id = id + 10"),
        format!("delete from {s}.t"),
        format!("drop table {s}.t"),
        format!("create table {s}.u (id int)"),
        format!("select * into {s}.u from {s}.t"),
        format!("with a as (delete from {s}.t returning *) select * from a"),
        format!("select {s}.w()"),
        format!("select nextval('{s}.s')"),
        format!("call {s}.p()"),
        format!("do $$ begin delete from {s}.t; end $$"),
        format!("do $$ begin commit; delete from {s}.t; end $$"),
        format!("explain analyze delete from {s}.t"),
        format!("select * from {s}.t for update"),
        format!("select set_config('transaction_read_only', 'off', true), {s}.w()"),
        format!("select query_to_xml('select {s}.w()', true, true, '')"),
    ] {
        assert!(read(&fixture.profile, &statement).is_err(), "{statement}");
        fixture.untouched();
    }
}

#[test]
fn postgres_read_only_queries_take_one_statement_only() {
    let fixture = Postgres::new();
    let s = &fixture.schema;
    for statement in [
        format!("commit; delete from {s}.t"),
        format!("select 1; delete from {s}.t"),
        format!("rollback; drop table {s}.t"),
        format!("select 1 /* */; delete from {s}.t"),
        format!("commit; set session characteristics as transaction read write; delete from {s}.t"),
    ] {
        assert!(read(&fixture.profile, &statement).is_err(), "{statement}");
        fixture.untouched();
    }
    for statement in [
        "commit".to_string(),
        "set session characteristics as transaction read write".to_string(),
    ] {
        let _ = read(&fixture.profile, &statement);
        assert!(read(&fixture.profile, &format!("delete from {s}.t")).is_err());
        fixture.untouched();
    }
    assert_eq!(first(&read(&fixture.profile, "select 1;").unwrap()), "1");
    assert_eq!(
        first(&read(&fixture.profile, "-- why\nselect 1 -- done").unwrap()),
        "1"
    );
}

struct Mysql {
    database: String,
    profile: ConnectionProfile,
    owner: Arc<dyn Session>,
}

impl Mysql {
    fn new() -> Self {
        let owner = connect(&server(Engine::Mysql, "raica"), PASSWORD).unwrap();
        let database = format!("ro_{}", ConnectionId::new().0.simple());
        for statement in [
            format!("create database {database}"),
            format!("create table {database}.t (id int primary key) engine = innodb"),
            format!("create table {database}.m (id int primary key) engine = myisam"),
            format!("insert into {database}.t values (1), (2)"),
            format!("insert into {database}.m values (1)"),
            format!(
                "create function {database}.w() returns int deterministic modifies sql data begin insert into {database}.t values (3); return 1; end"
            ),
            format!(
                "create function {database}.wm() returns int deterministic modifies sql data begin insert into {database}.m values (3); return 1; end"
            ),
        ] {
            exec(&owner, &statement);
        }
        Self {
            profile: server(Engine::Mysql, &database),
            database,
            owner,
        }
    }

    fn untouched(&self) {
        let database = &self.database;
        let found = rows(
            &self.owner,
            &format!(
                "select concat((select group_concat(id order by id) from {database}.t), ';', (select group_concat(id order by id) from {database}.m))"
            ),
        );
        assert_eq!(first(&found), "1,2;1");
        let tables = rows(
            &self.owner,
            &format!(
                "select count(*) from information_schema.tables where table_schema = '{database}'"
            ),
        );
        assert_eq!(first(&tables), "2");
    }
}

impl Drop for Mysql {
    fn drop(&mut self) {
        exec(&self.owner, &format!("drop database {}", self.database));
    }
}

#[test]
fn mysql_read_only_queries_cannot_write_even_without_the_classifier() {
    let fixture = Mysql::new();
    assert_eq!(
        first(&read(&fixture.profile, "select count(*) from t").unwrap()),
        "2"
    );
    for statement in [
        "insert into t values (9)",
        "insert into m values (9)",
        "update t set id = id + 10",
        "delete from t",
        "delete from m",
        "drop table t",
        "truncate table m",
        "rename table t to u",
        "create table u (id int)",
        "alter table t add column b int",
        "select w()",
        "select wm()",
        "select 1 /*! , w() */",
        "select * from t for update",
        "with a as (select 1) delete from t",
        "create user if not exists ro_nobody@localhost",
    ] {
        assert!(read(&fixture.profile, statement).is_err(), "{statement}");
        fixture.untouched();
    }
}

#[test]
fn mysql_read_only_queries_take_one_statement_only() {
    let fixture = Mysql::new();
    for statement in [
        "commit; delete from t",
        "select 1; delete from t",
        "commit; set session transaction read write; delete from t",
        "select 1 /*! ; delete from t */",
        "select 1 /*!50000 ; delete from t */",
        "select 1 -- x\n; delete from t",
        "select 'a\\'; select 2; -- '; delete from t",
    ] {
        assert!(read(&fixture.profile, statement).is_err(), "{statement}");
        fixture.untouched();
    }
    let _ = read(&fixture.profile, "set session transaction read write");
    assert!(read(&fixture.profile, "delete from t").is_err());
    fixture.untouched();
    for statement in [
        "select 1;",
        "show tables",
        "describe t",
        "explain select * from t",
    ] {
        assert!(read(&fixture.profile, statement).is_ok(), "{statement}");
    }
    assert_eq!(
        first(&read(&fixture.profile, "select ':id'").unwrap()),
        ":id"
    );
}

struct Sqlite {
    directory: PathBuf,
    profile: ConnectionProfile,
}

impl Sqlite {
    fn new() -> Self {
        let directory = std::env::temp_dir().join(format!(
            "raica-read-only-{}",
            ConnectionId::new().0.simple()
        ));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("data.db");
        fs::File::create(&path).unwrap();
        let profile = ConnectionProfile {
            engine: Engine::Sqlite,
            database: path.display().to_string(),
            ..Default::default()
        };
        let owner = connect(&profile, None).unwrap();
        exec(&owner, "create table t (id integer primary key)");
        exec(&owner, "insert into t values (1), (2)");
        Self { directory, profile }
    }

    fn untouched(&self) {
        let owner = connect(&self.profile, None).unwrap();
        let found = rows(&owner, "select group_concat(id) from t");
        assert_eq!(first(&found), "1,2");
        let version = rows(&owner, "pragma user_version");
        assert_eq!(first(&version), "0");
        let files: Vec<_> = fs::read_dir(&self.directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(files, ["data.db"]);
    }
}

impl Drop for Sqlite {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

#[test]
fn sqlite_read_only_queries_cannot_write_or_reach_other_files() {
    let fixture = Sqlite::new();
    let inside = |name: &str| fixture.directory.join(name).display().to_string();
    assert_eq!(
        first(&read(&fixture.profile, "select count(*) from t;").unwrap()),
        "2"
    );
    for statement in [
        "insert into t values (9)".to_string(),
        "delete from t".to_string(),
        "drop table t".to_string(),
        "create table u (id int)".to_string(),
        "create temp table u (id int)".to_string(),
        "with a as (select 1) delete from t".to_string(),
        "commit".to_string(),
        "begin".to_string(),
        "rollback".to_string(),
        "savepoint a".to_string(),
        "vacuum".to_string(),
        format!("vacuum into '{}'", inside("copy.db")),
        format!("attach '{}' as other", inside("other.db")),
        "detach main".to_string(),
        "pragma query_only = off".to_string(),
        "pragma user_version = 7".to_string(),
        "pragma journal_mode = wal".to_string(),
        "pragma writable_schema = on".to_string(),
        "commit; delete from t".to_string(),
        "select 1; delete from t".to_string(),
        "select 1; pragma query_only = off".to_string(),
    ] {
        assert!(read(&fixture.profile, &statement).is_err(), "{statement}");
        fixture.untouched();
    }
}

#[test]
fn rows_bytes_and_cells_are_capped() {
    let pg = server(Engine::Postgres, "raica");
    let mysql = server(Engine::Mysql, "raica");
    let sqlite = Sqlite::new();
    let cases = [
        (
            &pg,
            "select n from generate_series(1, 5000) as g(n)",
            "select repeat('x', 5000)",
        ),
        (
            &mysql,
            "with recursive g(n) as (select 1 union all select n + 1 from g where n < 900) select n from g limit 900",
            "select repeat('x', 5000)",
        ),
        (
            &sqlite.profile,
            "with recursive g(n) as (select 1 union all select n + 1 from g where n < 5000) select n from g",
            "select printf('%.*c', 5000, 'x')",
        ),
    ];
    for (profile, many, wide) in cases {
        let engine = profile.engine;
        let cut = read(profile, many).unwrap();
        assert_eq!((cut.rows.len(), cut.truncated), (100, true), "{engine:?}");

        let small = ReadLimits {
            bytes: 64,
            ..limits()
        };
        let cut = read_with(profile, many, small).unwrap();
        assert!(cut.truncated && cut.rows.len() < 40, "{engine:?}");

        let cell = read(profile, wide).unwrap();
        assert!(cell.truncated, "{engine:?}");
        assert!(first(&cell).len() < 1100, "{engine:?}");
        assert!(first(&cell).ends_with("[cut]"), "{engine:?}");
    }
}

#[test]
fn a_slow_statement_is_stopped_at_the_time_limit() {
    let short = ReadLimits {
        time: Duration::from_secs(1),
        ..limits()
    };
    let sqlite = Sqlite::new();
    let cases = [
        (server(Engine::Postgres, "raica"), "select pg_sleep(30)"),
        (server(Engine::Mysql, "raica"), "select sleep(30)"),
        (
            sqlite.profile.clone(),
            "with recursive g(n) as (select 1 union all select n + 1 from g) select count(*) from g",
        ),
    ];
    for (profile, statement) in cases {
        let started = Instant::now();
        let outcome = read_with(&profile, statement, short);
        assert!(
            matches!(outcome, Err(Error::Refused(Refusal::ReadTooSlow(1)))),
            "{:?}: {outcome:?}",
            profile.engine
        );
        assert!(started.elapsed() < Duration::from_secs(8), "{statement}");
    }
}

#[test]
fn sqlite_reads_that_use_its_own_machinery_still_work() {
    let fixture = Sqlite::new();
    let owner = connect(&fixture.profile, None).unwrap();
    for statement in [
        "create view v as select id from t",
        "create virtual table f using fts5(body)",
        "insert into f values ('hello world')",
        "create virtual table r using rtree(id, low, high)",
        "insert into r values (1, 0, 5)",
    ] {
        exec(&owner, statement);
    }
    for statement in [
        "select count(*) from v",
        "select body from f where f match 'hello'",
        "select id from r where low < 1",
        "select value from json_each('[1,2]')",
        "with recursive g(n) as (select 1 union all select n + 1 from g where n < 3) select n from g",
        "select name from sqlite_schema",
        "explain query plan select * from t",
    ] {
        let found = read(&fixture.profile, statement);
        assert!(
            found.as_ref().is_ok_and(|result| !result.rows.is_empty()),
            "{statement}: {found:?}"
        );
    }
}

#[test]
fn mysql_read_only_queries_show_floats_in_full() {
    let server = server(Engine::Mysql, "raica");
    let result = read(
        &server,
        "-- sizes\n(select cast(16777216 as float), cast(16777200 as float), cast(0.1 as float))",
    )
    .unwrap();
    let shown: Vec<&str> = result.rows[0]
        .iter()
        .map(|cell| cell.as_text().unwrap_or("NULL"))
        .collect();
    assert_eq!(shown, ["16777216", "16777200", "0.1"]);
}
