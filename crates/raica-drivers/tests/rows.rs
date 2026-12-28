mod support;

use std::{collections::BTreeSet, fs, path::PathBuf, sync::Arc, time::Duration};

use raica_domain::{
    Cell, ConnectionId, ConnectionProfile, Engine, Environment, Error, PageRequest, Refusal,
    ResultSet, RowChange, Session, TableRef, Work, sql::Dialect, to_sql_insert,
};
use support::*;

struct Scratch {
    engine: Engine,
    profile: ConnectionProfile,
    name: String,
    admin: Arc<dyn Session>,
    file: Option<PathBuf>,
}

fn profile(engine: Engine, database: &str) -> ConnectionProfile {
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

impl Scratch {
    fn new(engine: Engine) -> Self {
        Self::configured(engine, &[])
    }

    fn configured(engine: Engine, defaults: &[&str]) -> Self {
        let name = format!("rows_{}", ConnectionId::new().0.simple());
        let (server, file) = match engine.dialect() {
            Dialect::Sqlite => {
                let path = std::env::temp_dir().join(format!("raica-{name}.db"));
                fs::File::create(&path).unwrap();
                let server = ConnectionProfile {
                    engine,
                    database: path.display().to_string(),
                    ..Default::default()
                };
                (server, Some(path))
            }
            _ => (profile(engine, "raica"), None),
        };
        let admin = connect(&server, Some("raica")).unwrap();
        let profile = match engine.dialect() {
            Dialect::Sqlite => server,
            _ => {
                exec(&admin, &format!("create database {name}"));
                for default in defaults {
                    exec(&admin, &format!("alter database {name} set {default}"));
                }
                profile(engine, &name)
            }
        };
        Self {
            engine,
            profile,
            name,
            admin,
            file,
        }
    }

    fn session(&self) -> Arc<dyn Session> {
        connect(&self.profile, Some("raica")).unwrap()
    }

    fn table(&self, name: &str) -> TableRef {
        let schema = match self.engine.dialect() {
            Dialect::Postgres => "public",
            Dialect::Mysql => &self.name,
            Dialect::Sqlite => "main",
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
        };
        table(schema, name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        match &self.file {
            Some(path) => {
                let _ = fs::remove_file(path);
            }
            None => {
                let force = match self.engine.dialect() {
                    Dialect::Postgres => " with (force)",
                    _ => "",
                };
                let drop = format!("drop database {}{force}", self.name);
                let _ = block_on(self.admin.execute(None, &drop, 1));
            }
        }
    }
}

fn run(session: &Arc<dyn Session>, statements: &[&str]) {
    for statement in statements {
        exec(session, statement);
    }
}

fn page(session: &Arc<dyn Session>, table: &TableRef) -> ResultSet {
    let request = PageRequest {
        table: table.clone(),
        filter: None,
        sort: Vec::new(),
        offset: 0,
        limit: 500,
    };
    block_on(session.fetch_page(&request)).unwrap()
}

fn position(result: &ResultSet, name: &str) -> usize {
    result
        .columns
        .iter()
        .position(|column| column.name == name)
        .unwrap()
}

fn notes(session: &Arc<dyn Session>, table: &TableRef) -> Vec<String> {
    let query = format!(
        "select note from {}.{} order by note",
        table.schema, table.name
    );
    texts(&rows(session, &query), 0)
}

fn editable_after(
    session: &Arc<dyn Session>,
    table: &TableRef,
    keys: &[&str],
    between: &[&str],
) -> BTreeSet<String> {
    let shown = page(session, table);
    run(session, between);
    let note = position(&shown, "note");
    let mut editable = BTreeSet::new();
    for row in &shown.rows {
        let key: Vec<(String, Cell)> = keys
            .iter()
            .map(|name| (name.to_string(), row[position(&shown, name)].clone()))
            .collect();
        let was = row[note].as_text().unwrap().to_string();
        let before = notes(session, table);
        let change = RowChange::Update {
            key: key.clone(),
            values: vec![("note".into(), Cell::text("edited"))],
        };
        let saved = block_on(session.apply(table, &[change]));
        let after = notes(session, table);
        let mut expected = before.clone();
        match saved {
            Ok(written) => {
                assert_eq!(written, 1, "{} {was}", table.name);
                let at = expected.iter().position(|other| *other == was).unwrap();
                expected[at] = "edited".into();
                expected.sort();
                assert_eq!(after, expected, "{} {was}: wrong row", table.name);
                let undo = RowChange::Update {
                    key,
                    values: vec![("note".into(), Cell::text(was.clone()))],
                };
                assert_eq!(block_on(session.apply(table, &[undo])), Ok(1), "{was}");
                editable.insert(was);
            }
            Err(error) => {
                assert!(
                    matches!(error, Error::Conflict(_) | Error::Refused(_)),
                    "{} {was}: {error}",
                    table.name
                );
                assert_eq!(after, before, "{} {was}: wrote and failed", table.name);
            }
        }
    }
    editable
}

fn editable(session: &Arc<dyn Session>, table: &TableRef, keys: &[&str]) -> BTreeSet<String> {
    editable_after(session, table, keys, &[])
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| name.to_string()).collect()
}

type KeyedTable<'a> = (&'a str, &'a str, &'a str, &'a [&'a str], &'a [&'a str]);

#[test]
fn mysql_a_grid_save_changes_the_shown_row_or_nothing() {
    let scratch = Scratch::new(Engine::Mysql);
    let session = scratch.session();
    let name = &scratch.name;
    run(&session, &[&format!("use {name}")]);
    let cases: &[KeyedTable] = &[
        (
            "floats",
            "id float primary key",
            "(16777216, 'a'), (16777200, 'b'), (1.5, 'c'), (0.1, 'd')",
            &["id"],
            &["a", "b", "c"],
        ),
        (
            "pairs",
            "x int, id float, primary key (x, id)",
            "(1, 16777216, 'a'), (1, 16777200, 'b')",
            &["x", "id"],
            &["a", "b"],
        ),
        (
            "doubles",
            "id double primary key",
            "(0.1e0 + 0.2e0, 'a'), (0.3, 'b'), (1e300, 'c'), (5e-324, 'd')",
            &["id"],
            &["a", "b", "c", "d"],
        ),
        (
            "wide",
            "id bigint primary key",
            "(9007199254740992, 'a'), (9007199254740993, 'b'), (-9223372036854775808, 'c')",
            &["id"],
            &["a", "b", "c"],
        ),
        (
            "decimals",
            "id decimal(30, 10) primary key",
            "(12345678901234567.1, 'a'), (12345678901234567.2, 'b')",
            &["id"],
            &["a", "b"],
        ),
        (
            "times",
            "d datetime(6), t time(6), primary key (d, t)",
            "('2026-12-24 01:02:03.000001', '-838:59:59', 'a'), \
             ('2026-12-24 01:02:03.000002', '00:00:00.5', 'b')",
            &["d", "t"],
            &["a", "b"],
        ),
        (
            "years",
            "id year primary key",
            "(0, 'a'), (2000, 'b')",
            &["id"],
            &["a", "b"],
        ),
        (
            "labels",
            "e enum('2', '1'), s set('1', '2'), primary key (e, s)",
            "('1', '1', 'a'), ('2', '1,2', 'b')",
            &["e", "s"],
            &["a", "b"],
        ),
        (
            "bits",
            "id bit(16) primary key",
            "(49, 'a'), (13369, 'b'), (1, 'c')",
            &["id"],
            &[],
        ),
        (
            "words",
            "id varchar(40) primary key",
            "('a\\\\b', 'a'), ('a\\\\\\\\b', 'b'), ('O''Brien', 'c'), ('é日', 'd')",
            &["id"],
            &["a", "b", "c", "d"],
        ),
    ];
    for (table, columns, values, keys, expected) in cases {
        let columns = match columns.split_once(", primary key") {
            Some((before, after)) => format!("{before}, note text, primary key{after}"),
            None => format!("{columns}, note text"),
        };
        run(
            &session,
            &[
                &format!("create table {table} ({columns})"),
                &format!("insert into {table} values {values}"),
            ],
        );
        assert_eq!(
            editable(&session, &scratch.table(table), keys),
            set(expected),
            "{table}"
        );
    }
}

#[test]
fn mysql_a_timestamp_key_in_a_repeated_hour_is_refused() {
    let scratch = Scratch::new(Engine::Mysql);
    let session = scratch.session();
    let name = &scratch.name;
    run(
        &session,
        &[
            &format!("use {name}"),
            "set time_zone = '+00:00'",
            "create table moments (id timestamp(6) primary key, note text)",
            "insert into moments values ('2026-10-25 00:30:00', 'early'), \
             ('2026-10-25 01:30:00', 'late'), ('2026-12-24 12:00:00', 'plain')",
            "set sql_mode = ''",
            "insert into moments values ('0000-00-00 00:00:00', 'zero')",
            "create table halves (id timestamp primary key, note text)",
            "insert into halves values ('2026-04-04 14:45:00', 'early'), \
             ('2026-04-04 15:15:00', 'late')",
            "set time_zone = 'Europe/London'",
        ],
    );
    let moments = scratch.table("moments");
    assert_eq!(
        editable(&session, &moments, &["id"]),
        set(&["plain", "zero"])
    );
    let late = vec![("id".to_string(), Cell::text("2026-10-25 01:30:00.000000"))];
    let delete = [RowChange::Delete { key: late }];
    let prod = connect(
        &ConnectionProfile {
            environment: Environment::Prod,
            ..scratch.profile.clone()
        },
        Some("raica"),
    )
    .unwrap();
    run(
        &prod,
        &[&format!("use {name}"), "set time_zone = 'Europe/London'"],
    );
    page(&prod, &moments);
    let work = Work::Changes {
        table: moments.clone(),
        changes: delete.to_vec(),
    };
    let refused = Some(Error::Refused(Refusal::InexactKey("id".into())));
    let rehearsed = block_on(prod.safe_run(None, work, 10, Duration::from_secs(20)));
    assert_eq!(rehearsed.err(), refused);
    assert_eq!(block_on(session.apply(&moments, &delete)).err(), refused);
    assert_eq!(notes(&session, &moments).len(), 4);
    run(&session, &["set time_zone = 'Australia/Lord_Howe'"]);
    let halves = scratch.table("halves");
    assert_eq!(editable(&session, &halves, &["id"]), set(&[]));
    run(&session, &["set time_zone = '+00:00'"]);
    assert_eq!(
        editable(&session, &moments, &["id"]),
        set(&["early", "late", "plain", "zero"])
    );
    let unseen = scratch.session();
    assert_eq!(
        block_on(unseen.apply(&moments, &delete)).err(),
        Some(Error::Refused(Refusal::SessionSettings))
    );
}

#[test]
fn mysql_a_save_is_refused_when_the_session_reads_keys_differently() {
    let scratch = Scratch::new(Engine::Mysql);
    let session = scratch.session();
    let name = &scratch.name;
    run(
        &session,
        &[
            &format!("use {name}"),
            "set time_zone = '+00:00'",
            "create table moments (id timestamp primary key, note text)",
            "insert into moments values ('2026-12-24 10:00:00', 'ten'), \
             ('2026-12-24 11:00:00', 'eleven')",
            "create table words (id varchar(20) primary key, note text)",
            "insert into words values ('a\\\\b', 'one'), ('a\\\\\\\\b', 'two')",
            "create table accents (id varchar(20) primary key, note text)",
            "insert into accents values ('é', 'accent'), ('Ã©', 'mojibake')",
        ],
    );
    let moments = scratch.table("moments");
    assert_eq!(
        editable_after(&session, &moments, &["id"], &["set time_zone = '-01:00'"]),
        set(&[])
    );
    run(&session, &["set time_zone = '+00:00'"]);
    page(&session, &moments);
    run(&session, &["set time_zone = '-01:00'"]);
    let refresh = PageRequest {
        table: moments.clone(),
        filter: Some("no_such_column = 1".into()),
        sort: Vec::new(),
        offset: 0,
        limit: 500,
    };
    assert!(block_on(session.fetch_page(&refresh)).is_err());
    let delete = [RowChange::Delete {
        key: vec![("id".into(), Cell::text("2026-12-24 10:00:00"))],
    }];
    assert_eq!(
        block_on(session.apply(&moments, &delete)).err(),
        Some(Error::Refused(Refusal::SessionSettings))
    );
    assert_eq!(notes(&session, &moments), ["eleven", "ten"]);
    let words = scratch.table("words");
    let backslashes = "set sql_mode = 'NO_BACKSLASH_ESCAPES'";
    assert_eq!(
        editable_after(&session, &words, &["id"], &[backslashes]),
        set(&[])
    );
    assert_eq!(editable(&session, &words, &["id"]), set(&[]));
    run(&session, &["set sql_mode = default"]);
    assert_eq!(editable(&session, &words, &["id"]), set(&["one", "two"]));
    let accents = scratch.table("accents");
    assert_eq!(
        editable_after(&session, &accents, &["id"], &["set names latin1"]),
        set(&[])
    );
    assert_eq!(editable(&session, &accents, &["id"]), set(&[]));
}

#[test]
fn postgres_a_grid_save_changes_the_shown_row_or_nothing() {
    let scratch = Scratch::configured(
        Engine::Postgres,
        &[
            "datestyle = 'German'",
            "timezone = 'Asia/Kolkata'",
            "extra_float_digits = 0",
            "intervalstyle = 'sql_standard'",
        ],
    );
    let session = scratch.session();
    let cases: &[(&str, &str, &str, &[&str])] = &[
        (
            "doubles",
            "float8",
            "(0.1::float8 + 0.2, 'a'), (0.3, 'b'), ('NaN', 'c'), ('-Infinity', 'd')",
            &["a", "b", "c", "d"],
        ),
        (
            "reals",
            "real",
            "(16777216, 'a'), (16777200, 'b'), (0.1, 'c')",
            &["a", "b", "c"],
        ),
        (
            "instants",
            "timestamptz",
            "('2026-12-24 04:00:00+00', 'a'), ('2026-12-24 07:30:00+00', 'b'), \
             ('0044-03-15 12:00:00+00 BC', 'c'), ('infinity', 'd')",
            &["a", "b", "c", "d"],
        ),
        (
            "spans",
            "interval",
            "('-1 day -02:00:00', 'a'), (interval '-1 day' + interval '2 hours', 'b'), \
             (interval '-1 year' + interval '3 days', 'c')",
            &["a", "b", "c"],
        ),
        (
            "lists",
            "float8[]",
            "(array[0.1::float8 + 0.2], 'a'), (array[0.3::float8], 'b')",
            &["a", "b"],
        ),
    ];
    for (name, data_type, values, expected) in cases {
        run(
            &session,
            &[
                &format!("create table {name} (id {data_type} primary key, note text)"),
                &format!("insert into {name} values {values}"),
            ],
        );
        assert_eq!(
            editable(&session, &scratch.table(name), &["id"]),
            set(expected),
            "{name}"
        );
    }
}

#[test]
fn postgres_a_save_is_refused_when_the_session_reads_keys_differently() {
    let scratch = Scratch::new(Engine::Postgres);
    let session = scratch.session();
    run(
        &session,
        &[
            "create table accents (id text primary key, note text)",
            "insert into accents values ('é', 'accent'), ('Ã©', 'mojibake')",
            "create table family (id int primary key, note text)",
            "create table child () inherits (family)",
            "insert into family values (1, 'parent')",
            "insert into child values (1, 'child')",
        ],
    );
    let accents = scratch.table("accents");
    assert_eq!(
        editable_after(
            &session,
            &accents,
            &["id"],
            &["set client_encoding = 'latin1'"]
        ),
        set(&[])
    );
    run(&session, &["reset client_encoding"]);
    assert_eq!(
        editable(&session, &accents, &["id"]),
        set(&["accent", "mojibake"])
    );
    assert_eq!(
        editable(&session, &scratch.table("family"), &["id"]),
        set(&[])
    );
}

#[test]
fn sqlite_a_grid_save_changes_the_shown_row_or_nothing() {
    let scratch = Scratch::new(Engine::Sqlite);
    let session = scratch.session();
    let reals: Vec<String> = (1..200)
        .map(|n| {
            let value = f64::from(n).sqrt() * 10f64.powi(n % 37 - 18);
            format!("({value:?}, 'r{n:03}')")
        })
        .collect();
    let reals = format!("{}, (9e999, 'inf'), (-9e999, 'neg')", reals.join(", "));
    let all_reals: BTreeSet<String> = (1..200)
        .map(|n| format!("r{n:03}"))
        .chain(["inf".into(), "neg".into()])
        .collect();
    let cases: &[(&str, &str, &str, BTreeSet<String>)] = &[
        (
            "mixed",
            "",
            "(1, 'int'), ('1', 'text'), (2, 'two'), ('007', 'padded'), (7, 'seven'), \
             (1.5, 'half'), ('x', 'word')",
            set(&["padded", "word"]),
        ),
        (
            "codes",
            "text",
            "('007', 'a'), ('7', 'b'), ('7.0', 'c')",
            set(&["a", "b", "c"]),
        ),
        (
            "numbers",
            "numeric",
            "(1, 'a'), ('1x', 'b'), (9223372036854775807, 'c')",
            set(&["a", "b", "c"]),
        ),
        ("reals", "real", &reals, all_reals),
        (
            "broken",
            "text",
            "(cast(x'ff' as text), 'a'), (cast(x'fe' as text), 'b'), (char(65533), 'c')",
            set(&[]),
        ),
    ];
    for (name, data_type, values, expected) in cases {
        run(
            &session,
            &[
                &format!("create table {name} (id {data_type} primary key, note text)"),
                &format!("insert into {name} values {values}"),
            ],
        );
        assert_eq!(
            &editable(&session, &scratch.table(name), &["id"]),
            expected,
            "{name}"
        );
    }
}

fn loads_back(session: &Arc<dyn Session>, engine: Engine, copy: &TableRef, shown: &ResultSet) {
    run(
        session,
        &[&format!("delete from {}.{}", copy.schema, copy.name)],
    );
    let script = to_sql_insert(engine.dialect(), copy, shown).unwrap();
    for statement in script.lines() {
        exec(session, statement);
    }
}

fn exported(session: &Arc<dyn Session>, query: &str) -> [ResultSet; 2] {
    let shown = rows(session, query);
    let poured = stream(session, query).unwrap();
    let streamed = ResultSet {
        columns: shown.columns.clone(),
        rows: poured.rows,
        truncated: false,
    };
    [shown, streamed]
}

#[test]
fn postgres_exported_values_load_back_unchanged() {
    let scratch = Scratch::configured(
        Engine::Postgres,
        &[
            "datestyle = 'German'",
            "timezone = 'Asia/Kolkata'",
            "extra_float_digits = 0",
            "intervalstyle = 'sql_standard'",
        ],
    );
    let session = scratch.session();
    run(
        &session,
        &[
            "create table source (id int, at timestamptz, plain timestamp, day date, \
             ratio float8, small real, span interval, list float8[])",
            "insert into source values (1, '2026-12-24 04:00:00+00', '2026-01-02 03:04:05', \
             '2026-01-02', 0.1::float8 + 0.2, 16777216, interval '-1 day' + interval '2 hours', \
             array[0.1::float8 + 0.2])",
            "create table copy (like source)",
        ],
    );
    let differences = "select count(*) from (select * from source except all \
         select * from copy) as lost";
    let query = "select * from source";
    let copy = scratch.table("copy");
    let mut shown = exported(&session, query).to_vec();
    run(
        &session,
        &[
            "set datestyle = 'German'",
            "set extra_float_digits = 0",
            "set intervalstyle = 'sql_standard'",
        ],
    );
    shown.push(exported(&session, query)[1].clone());
    run(&session, &["reset all"]);
    for (way, result) in shown.iter().enumerate() {
        loads_back(&session, Engine::Postgres, &copy, result);
        assert_eq!(texts(&rows(&session, differences), 0), ["0"], "way {way}");
    }
}

#[test]
fn mysql_exported_floats_load_back_unchanged() {
    let scratch = Scratch::new(Engine::Mysql);
    let session = scratch.session();
    let name = &scratch.name;
    run(
        &session,
        &[
            &format!("use {name}"),
            "set sql_mode = ''",
            "create table source (id int primary key, small float, ratio double, \
             day date, at datetime(3), span time, made timestamp, y year, raw bit(8), \
             exact decimal(20, 5), big bigint unsigned, word varchar(20), nothing float)",
            "insert into source values (1, 16777216, 0.1e0 + 0.2e0, '2026-01-02', \
             '2026-01-02 03:04:05.5', '-101:02:03', '2026-01-02 03:04:05', 0, 5, 1.5, \
             18446744073709551615, 'é', null), (2, 0.1, 1e300, '0000-00-00', \
             '2026-01-02 03:04:05', '00:00:01', '2026-06-02 03:04:05', 2000, 255, -0.00001, \
             0, '', null)",
            "create table copy like source",
        ],
    );
    let differences = "select count(*) from source s left join copy c on c.id = s.id \
         and c.small <=> s.small and c.ratio <=> s.ratio and c.day <=> s.day \
         and c.at <=> s.at and c.span <=> s.span and c.made <=> s.made and c.y <=> s.y \
         and c.raw <=> s.raw and c.exact <=> s.exact and c.big <=> s.big \
         and c.word <=> s.word and c.nothing <=> s.nothing where c.id is null";
    let others = "id, ratio, day, at, span, made, y, raw, exact, big, word";
    assert_eq!(
        rows(
            &session,
            &format!("select {others}, nothing from source order by id")
        )
        .rows,
        rows(
            &session,
            &format!("select {others}, null from source order by id")
        )
        .rows,
    );
    let copy = scratch.table("copy");
    for (way, result) in exported(&session, "select * from source order by id")
        .iter()
        .enumerate()
    {
        loads_back(&session, Engine::Mysql, &copy, result);
        assert_eq!(texts(&rows(&session, differences), 0), ["0"], "way {way}");
    }
}

#[test]
fn sqlite_exported_reals_load_back_unchanged() {
    let scratch = Scratch::new(Engine::Sqlite);
    let session = scratch.session();
    run(
        &session,
        &[
            "create table source (id integer primary key, ratio real)",
            "insert into source values (1, 9e999), (2, -9e999), (3, 0.1 + 0.2), (4, -0.0)",
            "create table copy (id integer primary key, ratio real)",
        ],
    );
    let differences = "select count(*) from (select id, ratio, typeof(ratio) from source \
         except select id, ratio, typeof(ratio) from copy)";
    let copy = scratch.table("copy");
    for result in exported(&session, "select * from source") {
        loads_back(&session, Engine::Sqlite, &copy, &result);
        assert_eq!(texts(&rows(&session, differences), 0), ["0"]);
    }
}

#[test]
fn postgres_a_new_row_is_added_as_typed_or_not_at_all_after_client_encoding_changes() {
    let scratch = Scratch::new(Engine::Postgres);
    let session = scratch.session();
    run(
        &session,
        &[
            "create table accents (id text primary key, note text)",
            "set client_encoding = 'latin1'",
        ],
    );
    let accents = scratch.table("accents");
    let added = block_on(session.apply(
        &accents,
        &[RowChange::Insert {
            values: vec![("id".into(), Cell::text("é"))],
        }],
    ));
    run(&session, &["reset client_encoding"]);
    assert_eq!(added.err(), Some(Error::Refused(Refusal::SessionSettings)));
    assert_eq!(
        texts(&rows(&session, "select id from accents"), 0),
        Vec::<String>::new()
    );
}
