use std::{
    fs,
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
};

use futures::executor::block_on;
use raica_domain::{
    CommitMode, ConnectionId, ConnectionProfile, Engine, Environment, Error, Outcome, Refusal,
    SAFE_RUN_HOLD, Session, TableRef, Work,
    sql::Dialect,
    sql::{left_changed, script_statements},
};
use raica_drivers::registry;

use super::{
    data::{self, Comparison, Plan, Problem, Refused, Run, Skip, Ticks},
    schema::{self, Change, Difference, Object, Reason},
    slow::{self, Blocked, Measure, Report},
};

type Db = Arc<dyn Session>;

fn connect(profile: ConnectionProfile, password: Option<&str>) -> Db {
    let driver = registry().driver(profile.engine).expect("driver");
    block_on(driver.connect(&profile, password)).expect("connection")
}

fn postgres_profile(database: &str, user: &str) -> ConnectionProfile {
    ConnectionProfile {
        engine: Engine::Postgres,
        host: "127.0.0.1".into(),
        port: Some(55433),
        user: user.into(),
        database: database.into(),
        ..Default::default()
    }
}

fn postgres() -> Db {
    connect(postgres_profile("raica", "postgres"), Some("raica"))
}

fn mysql_profile(user: &str) -> ConnectionProfile {
    ConnectionProfile {
        engine: Engine::Mysql,
        host: "127.0.0.1".into(),
        port: Some(53306),
        user: user.into(),
        ..Default::default()
    }
}

fn mysql() -> Db {
    connect(mysql_profile("root"), Some("raica"))
}

struct File(PathBuf);

impl File {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("raica-analyze-{}.db", ConnectionId::new().0));
        fs::File::create(&path).expect("database file");
        File(path)
    }

    fn open(&self) -> Db {
        let profile = ConnectionProfile {
            engine: Engine::Sqlite,
            database: self.0.display().to_string(),
            ..Default::default()
        };
        connect(profile, None)
    }
}

impl Drop for File {
    fn drop(&mut self) {
        fs::remove_file(&self.0).ok();
    }
}

struct Scratch {
    session: Db,
    drop: Vec<String>,
}

impl Scratch {
    fn new(session: Db, create: &[String], drop: Vec<String>) -> Self {
        for statement in drop.iter().chain(create) {
            run(&session, statement);
        }
        Scratch { session, drop }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        for statement in &self.drop {
            block_on(self.session.execute_irreversible(None, statement, 0)).ok();
        }
    }
}

fn run(session: &Db, statement: &str) -> Outcome {
    block_on(session.execute_irreversible(None, statement, 1000))
        .unwrap_or_else(|error| panic!("{statement}: {error}"))
        .outcome
}

fn run_script(session: &Db, script: &str) {
    for range in script_statements(script, session.engine().dialect()) {
        run(session, &script[range]);
    }
}

fn count(session: &Db, table: &str) -> String {
    let Outcome::Rows(rows) = run(session, &format!("SELECT COUNT(*) FROM {table}")) else {
        panic!("no rows");
    };
    rows.rows[0][0].as_text().unwrap_or_default().to_string()
}

fn reader(session: Db) -> Db {
    block_on(session.set_read_only(true)).expect("read only");
    session
}

fn differences(
    source: &Db,
    source_schema: &str,
    target: &Db,
    target_schema: &str,
) -> Vec<Difference> {
    let read = |session: &Db, name: &str| {
        block_on(schema::read(session.clone(), name.to_string())).expect("schema")
    };
    schema::diff(
        source.engine().dialect(),
        &read(source, source_schema),
        &read(target, target_schema),
        target_schema,
    )
}

fn described(differences: &[Difference]) -> Vec<String> {
    differences
        .iter()
        .map(|difference| {
            format!(
                "{:?} {:?} {}.{} {:?} [{:?} | {:?}]",
                difference.change,
                difference.object,
                difference.table,
                difference.name,
                difference.reason,
                difference.source,
                difference.target,
            )
        })
        .collect()
}

fn all(differences: &[Difference]) -> Vec<bool> {
    vec![true; differences.len()]
}

fn safe_ticks(differences: &[Difference]) -> Vec<bool> {
    differences
        .iter()
        .map(Difference::ticked_by_default)
        .collect()
}

fn find<'a>(differences: &'a [Difference], table: &str, name: &str) -> &'a Difference {
    differences
        .iter()
        .find(|difference| difference.table == table && difference.name == name)
        .unwrap_or_else(|| panic!("{table}.{name} in {:#?}", described(differences)))
}

fn converges(
    source: &Db,
    source_schema: &str,
    target: &Db,
    target_schema: &str,
    writer: &Db,
    lossy: &[&str],
) {
    let read = || differences(source, source_schema, target, target_schema);
    let found = read();
    let safe = schema::script(&found, &safe_ticks(&found));
    for statement in lossy {
        assert!(!safe.contains(statement), "{statement} in\n{safe}");
    }
    run_script(writer, &safe);
    let found = read();
    assert!(
        found.iter().all(|difference| difference.destructive),
        "left after the default script {:#?}",
        described(&found)
    );
    let everything = schema::script(&found, &all(&found));
    run_script(writer, &everything);
    let left = read();
    assert!(left.is_empty(), "{:#?}\n{everything}", described(&left));
}

fn postgres_schemas(writer: &Db, source: &str, target: &str, statements: &[String]) -> Scratch {
    let mut create = vec![
        format!("CREATE SCHEMA {source}"),
        format!("CREATE SCHEMA {target}"),
    ];
    create.extend_from_slice(statements);
    Scratch::new(
        writer.clone(),
        &create,
        vec![
            format!("DROP SCHEMA IF EXISTS {source} CASCADE"),
            format!("DROP SCHEMA IF EXISTS {target} CASCADE"),
        ],
    )
}

#[test]
fn postgres_schema_script_makes_the_target_like_the_source() {
    let writer = postgres();
    let (s, t) = ("raica_analyze_a_src", "raica_analyze_a_tgt");
    let _scratch = postgres_schemas(
        &writer,
        s,
        t,
        &[
            format!(
                "CREATE TABLE {s}.customer (id serial PRIMARY KEY, name text NOT NULL, \
                 email varchar(200), note text DEFAULT 'n/a', state int NOT NULL DEFAULT 0, \
                 CONSTRAINT customer_email_key UNIQUE (email), \
                 CONSTRAINT customer_state_check CHECK (state >= 0))"
            ),
            format!(
                "CREATE TABLE {s}.orders (id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, \
                 customer_id int NOT NULL REFERENCES {s}.customer (id) ON DELETE CASCADE, \
                 total numeric(12,2) NOT NULL, code varchar(40) NOT NULL DEFAULT 'x')"
            ),
            format!("CREATE INDEX orders_customer_idx ON {s}.orders (customer_id)"),
            format!(
                "CREATE TABLE {s}.review (id int PRIMARY KEY, \
                 customer_id int REFERENCES {s}.customer (id))"
            ),
            format!(
                "CREATE TABLE {s}.added (id serial PRIMARY KEY, \
                 parent bigint REFERENCES {s}.orders (id), label text NOT NULL)"
            ),
            format!("CREATE INDEX added_label_idx ON {s}.added (lower(label))"),
            format!(
                "CREATE VIEW {s}.big_orders AS SELECT o.id, c.name FROM {s}.orders o \
                 JOIN {s}.customer c ON c.id = o.customer_id\n\nWHERE o.total > 100"
            ),
            format!("CREATE VIEW {s}.top_names AS SELECT name FROM {s}.big_orders"),
            format!(
                "CREATE TABLE {t}.customer (id serial CONSTRAINT customer_old_pk PRIMARY KEY, \
                 name varchar(80), email varchar(200), state int DEFAULT 1, legacy text, \
                 CONSTRAINT customer_state_check CHECK (state >= 1))"
            ),
            format!(
                "CREATE TABLE {t}.orders (id bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY, \
                 customer_id int NOT NULL REFERENCES {t}.customer (id), \
                 total numeric(12,2) NOT NULL, code varchar(40) NOT NULL DEFAULT 'x')"
            ),
            format!(
                "CREATE TABLE {t}.review (id int PRIMARY KEY, \
                 customer_id int REFERENCES {t}.customer (id))"
            ),
            format!(
                "CREATE TABLE {t}.obsolete (id int PRIMARY KEY, \
                 customer_id int REFERENCES {t}.customer (id))"
            ),
            format!(
                "CREATE VIEW {t}.big_orders AS SELECT o.id, c.name FROM {t}.orders o \
                 JOIN {t}.customer c ON c.id = o.customer_id"
            ),
            format!("CREATE VIEW {t}.top_names AS SELECT name FROM {t}.big_orders"),
            format!("CREATE VIEW {t}.stale AS SELECT 1 AS one"),
            format!("INSERT INTO {t}.customer (name, email, legacy) VALUES ('a', 'a@x', 'keep')"),
            format!("INSERT INTO {t}.obsolete VALUES (1, 1)"),
        ],
    );
    let source = reader(postgres());
    let target = reader(postgres());

    let found = differences(&source, s, &target, t);
    for (table, name) in [
        ("obsolete", "obsolete"),
        ("customer", "legacy"),
        ("customer", "name"),
    ] {
        let difference = find(&found, table, name);
        assert!(
            difference.destructive && !difference.ticked_by_default(),
            "{name}"
        );
    }
    assert_eq!(find(&found, "added", "added").change, Change::Missing);
    assert_eq!(find(&found, "stale", "stale").object, Object::View);

    let safe = schema::script(&found, &safe_ticks(&found));
    run_script(&writer, &safe);
    assert_eq!(count(&writer, &format!("{t}.obsolete")), "1");
    assert_eq!(
        count(&writer, &format!("{t}.customer WHERE legacy = 'keep'")),
        "1"
    );

    converges(
        &source,
        s,
        &target,
        t,
        &writer,
        &["DROP TABLE", "DROP COLUMN", " TYPE "],
    );
}

#[test]
fn postgres_lists_what_it_cannot_write_with_the_reason() {
    let writer = postgres();
    let (s, t) = ("raica_analyze_b_src", "raica_analyze_b_tgt");
    let _scratch = postgres_schemas(
        &writer,
        s,
        t,
        &[
            format!("CREATE TYPE {s}.mood AS ENUM ('ok', 'bad')"),
            format!("CREATE TABLE {s}.a (id int PRIMARY KEY, m {s}.mood, n date, total bigint)"),
            format!("CREATE VIEW {s}.totals AS SELECT total FROM {s}.a"),
            format!("CREATE TABLE {s}.parts (id int) PARTITION BY RANGE (id)"),
            format!("CREATE TABLE {t}.a (id int PRIMARY KEY, n int, total int)"),
            format!("CREATE VIEW {t}.totals AS SELECT total FROM {t}.a"),
        ],
    );
    let source = reader(postgres());
    let target = reader(postgres());

    let found = differences(&source, s, &target, t);
    let reasons = [
        ("a", "m", Reason::Missing("mood".into())),
        ("a", "n", Reason::NeedsConversion),
        ("parts", "parts", Reason::UnsupportedTable),
    ];
    for (table, name, reason) in reasons {
        let difference = find(&found, table, name);
        assert_eq!(difference.reason, Some(reason), "{name}");
        assert!(difference.steps.is_empty(), "{name}");
    }
    let total = find(&found, "a", "total");
    assert!(total.destructive && total.reason.is_none(), "{total:?}");
    let written = schema::script(std::slice::from_ref(total), &[true]);
    assert!(
        written.contains("DROP VIEW") && written.contains("CREATE VIEW"),
        "{written}"
    );
    run_script(&writer, &written);
}

fn mysql_databases(writer: &Db, source: &str, target: &str, statements: &[String]) -> Scratch {
    let mut create = vec![
        format!("CREATE DATABASE {source}"),
        format!("CREATE DATABASE {target}"),
    ];
    create.extend_from_slice(statements);
    Scratch::new(
        writer.clone(),
        &create,
        vec![
            format!("DROP DATABASE IF EXISTS {source}"),
            format!("DROP DATABASE IF EXISTS {target}"),
        ],
    )
}

#[test]
fn mysql_schema_script_makes_the_target_like_the_source() {
    let writer = mysql();
    let (s, t) = ("raica_analyze_a_src", "raica_analyze_a_tgt");
    let _scratch = mysql_databases(
        &writer,
        s,
        t,
        &[
            format!(
                "CREATE TABLE {s}.customer (id int AUTO_INCREMENT PRIMARY KEY, \
                 name varchar(100) NOT NULL, email varchar(200), \
                 state int NOT NULL DEFAULT 0, note text, \
                 UNIQUE KEY customer_email (email), \
                 CONSTRAINT state_positive CHECK (state >= 0))"
            ),
            format!(
                "CREATE TABLE {s}.orders (id bigint PRIMARY KEY, customer_id int NOT NULL, \
                 total decimal(12,2) NOT NULL, \
                 code varchar(40) CHARACTER SET latin1 NOT NULL DEFAULT 'x', \
                 KEY orders_customer (customer_id), \
                 CONSTRAINT orders_customer_fk FOREIGN KEY (customer_id) \
                 REFERENCES {s}.customer (id) ON DELETE CASCADE)"
            ),
            format!(
                "CREATE TABLE {s}.review (id int PRIMARY KEY, order_id bigint, \
                 CONSTRAINT review_order_fk FOREIGN KEY (order_id) REFERENCES {s}.orders (id))"
            ),
            format!("CREATE TABLE {s}.tag (a int NOT NULL, b int NOT NULL, PRIMARY KEY (a, b))"),
            format!(
                "CREATE TABLE {s}.added (id int AUTO_INCREMENT PRIMARY KEY, parent int, \
                 label varchar(30) NOT NULL, KEY added_label (label), \
                 CONSTRAINT added_parent_fk FOREIGN KEY (parent) REFERENCES {s}.customer (id))"
            ),
            format!(
                "CREATE VIEW {s}.big_orders AS SELECT o.id, c.name FROM {s}.orders o \
                 JOIN {s}.customer c ON c.id = o.customer_id WHERE o.total > 100"
            ),
            format!("CREATE VIEW {s}.top_names AS SELECT name FROM {s}.big_orders"),
            format!(
                "CREATE TABLE {t}.customer (id int AUTO_INCREMENT PRIMARY KEY, \
                 name varchar(80), email varchar(200), state int DEFAULT 1, legacy text, \
                 CONSTRAINT state_positive CHECK (state >= 1))"
            ),
            format!(
                "CREATE TABLE {t}.orders (id int PRIMARY KEY, customer_id int NOT NULL, \
                 total decimal(12,2) NOT NULL, code varchar(40) NOT NULL DEFAULT 'x', \
                 CONSTRAINT orders_customer_fk FOREIGN KEY (customer_id) \
                 REFERENCES {t}.customer (id))"
            ),
            format!(
                "CREATE TABLE {t}.review (id int PRIMARY KEY, order_id int, \
                 CONSTRAINT review_order_fk FOREIGN KEY (order_id) REFERENCES {t}.orders (id))"
            ),
            format!("CREATE TABLE {t}.tag (a int NOT NULL, b int NOT NULL, PRIMARY KEY (a))"),
            format!(
                "CREATE TABLE {t}.obsolete (id int PRIMARY KEY, customer_id int, \
                 FOREIGN KEY (customer_id) REFERENCES {t}.customer (id))"
            ),
            format!(
                "CREATE VIEW {t}.big_orders AS SELECT o.id, c.name FROM {t}.orders o \
                 JOIN {t}.customer c ON c.id = o.customer_id"
            ),
            format!("CREATE VIEW {t}.top_names AS SELECT name FROM {t}.big_orders"),
            format!("INSERT INTO {t}.customer (name, email, legacy) VALUES ('a', 'a@x', 'keep')"),
            format!("INSERT INTO {t}.obsolete VALUES (1, 1)"),
        ],
    );
    let source = reader(mysql());
    let target = reader(mysql());

    let found = differences(&source, s, &target, t);
    for (table, name) in [
        ("obsolete", "obsolete"),
        ("customer", "legacy"),
        ("orders", "id"),
    ] {
        let difference = find(&found, table, name);
        assert!(
            difference.destructive && !difference.ticked_by_default(),
            "{name}"
        );
    }

    run_script(&writer, &schema::script(&found, &safe_ticks(&found)));
    assert_eq!(count(&writer, &format!("{t}.obsolete")), "1");

    let found = differences(&source, s, &target, t);
    let everything = schema::script(&found, &all(&found));
    run_script(&writer, &everything);
    let left = differences(&source, s, &target, t);
    assert!(left.is_empty(), "{:#?}\n{everything}", described(&left));
}

#[test]
fn sqlite_schema_script_makes_the_target_like_the_source() {
    let (source_file, target_file) = (File::new(), File::new());
    let source_writer = source_file.open();
    let writer = target_file.open();
    for statement in [
        "CREATE TABLE customer (id integer PRIMARY KEY, name text NOT NULL, email text, \
         note text DEFAULT 'n/a')",
        "CREATE TABLE orders (id integer PRIMARY KEY, \
         customer_id int REFERENCES customer (id), total real)",
        "CREATE INDEX orders_customer ON orders (customer_id)",
        "CREATE TABLE added (id integer PRIMARY KEY, [odd name] text, UNIQUE ([odd name]))",
        "CREATE VIEW names AS SELECT name, note FROM customer",
        "CREATE VIEW upper_names AS SELECT upper(name) AS name FROM names",
    ] {
        run(&source_writer, statement);
    }
    for statement in [
        "CREATE TABLE customer (id integer PRIMARY KEY, name text NOT NULL, email text, \
         legacy text)",
        "CREATE TABLE orders (id integer PRIMARY KEY, \
         customer_id int REFERENCES customer (id), total real)",
        "CREATE TABLE obsolete (id integer PRIMARY KEY, \
         customer_id int REFERENCES customer (id))",
        "CREATE VIEW names AS SELECT name FROM customer",
        "CREATE VIEW upper_names AS SELECT upper(name) AS name FROM names",
        "INSERT INTO customer VALUES (1, 'a', 'a@x', 'keep')",
        "INSERT INTO orders VALUES (1, 1, 2.5)",
        "INSERT INTO obsolete VALUES (1, 1)",
    ] {
        run(&writer, statement);
    }
    let source = reader(source_file.open());
    let target = reader(target_file.open());

    converges(
        &source,
        "main",
        &target,
        "main",
        &writer,
        &["DROP TABLE", "DROP COLUMN"],
    );
    assert_eq!(count(&writer, "orders"), "1");
}

#[test]
fn sqlite_lists_what_it_cannot_write_with_the_reason() {
    let (source_file, target_file) = (File::new(), File::new());
    let source_writer = source_file.open();
    let writer = target_file.open();
    run(
        &source_writer,
        "CREATE TABLE a (id integer PRIMARY KEY, n text, must int NOT NULL)",
    );
    run(
        &source_writer,
        "CREATE TABLE b (id integer PRIMARY KEY, a_id int REFERENCES gone (id))",
    );
    for statement in [
        "CREATE TABLE a (id integer PRIMARY KEY, n int)",
        "CREATE TABLE gone (id integer PRIMARY KEY)",
        "CREATE TABLE b (id integer PRIMARY KEY, a_id int REFERENCES gone (id))",
    ] {
        run(&writer, statement);
    }
    let found = differences(
        &reader(source_file.open()),
        "main",
        &reader(target_file.open()),
        "main",
    );
    let reasons = [
        ("a", "n", Reason::Rebuild),
        ("a", "must", Reason::CannotAdd),
        ("gone", "gone", Reason::Referenced),
    ];
    for (table, name, reason) in reasons {
        let difference = find(&found, table, name);
        assert_eq!(difference.reason, Some(reason), "{name}");
        assert!(difference.steps.is_empty(), "{name}");
    }
}

fn table(schema: &str, name: &str) -> TableRef {
    TableRef {
        schema: schema.into(),
        name: name.into(),
    }
}

fn compare(source: &Db, from: &TableRef, target: &Db, to: &TableRef) -> (Plan, Comparison) {
    let plan = block_on(data::prepare(source.as_ref(), from, target.as_ref(), to))
        .expect("facts")
        .expect("plan");
    let comparison = data::compare(source, target, &plan, &Run::default()).expect("comparison");
    (plan, comparison)
}

fn delete_too() -> Ticks {
    Ticks {
        delete: true,
        ..Ticks::default()
    }
}

fn counts(comparison: &Comparison) -> (u64, u64, u64) {
    (comparison.missing, comparison.changed, comparison.extra)
}

fn same_after_script(
    source: &Db,
    from: &TableRef,
    target: &Db,
    to: &TableRef,
    writer: &Db,
    expected: (u64, u64, u64),
) {
    let (plan, comparison) = compare(source, from, target, to);
    assert_eq!(counts(&comparison), expected, "{comparison:#?}");
    let kept = data::script(&plan, &comparison, Ticks::default()).expect("script");
    assert!(!kept.contains("DELETE"), "{kept}");
    run_script(writer, &kept);
    let (plan, comparison) = compare(source, from, target, to);
    assert_eq!(
        counts(&comparison),
        (0, 0, expected.2),
        "{comparison:#?}\n{kept}"
    );
    let all = data::script(&plan, &comparison, delete_too()).expect("script");
    run_script(writer, &all);
    let (_, comparison) = compare(source, from, target, to);
    assert_eq!(counts(&comparison), (0, 0, 0), "{comparison:#?}\n{all}");
    assert_eq!(comparison.source_rows, comparison.target_rows);
}

#[test]
fn postgres_data_script_makes_the_target_like_the_source() {
    let writer = postgres();
    let (s, t) = ("raica_analyze_c_src", "raica_analyze_c_tgt");
    let columns = "(id int, code text, label text, flag bool, price numeric(10,3), ratio float8, \
                   raw bytea, at timestamptz, doc jsonb, tags text[], cost money, \
                   seq int GENERATED ALWAYS AS IDENTITY, PRIMARY KEY (id, code))";
    let _scratch = postgres_schemas(
        &writer,
        s,
        t,
        &[
            format!("CREATE TABLE {s}.item {columns}"),
            format!("CREATE TABLE {t}.item {columns}"),
            format!(
                "CREATE TABLE {s}.auto (id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, v text)"
            ),
            format!(
                "CREATE TABLE {t}.auto (id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, v text)"
            ),
            format!(
                "INSERT INTO {s}.item (id, code, label, flag, price, ratio, raw, at, doc, tags) VALUES \
                 (1, 'a', E'it''s \\\\ \"q\"; --', true, 1.500, 0.1, '\\xdeadbeef', \
                  '2024-01-02 03:04:05.123456+07', '{{\"a\": \"x'';y\"}}', '{{x,\"y z\"}}'), \
                 (2, 'b', E'line\\n\\n\\nblank', NULL, NULL, 'NaN', NULL, NULL, NULL, NULL), \
                 (10, 'é', '', false, -1, 1e-300, '\\x', '1999-12-31 23:59:59+00', '[]', '{{}}')"
            ),
            format!(
                "INSERT INTO {t}.item (id, code, label, flag, price, ratio) VALUES \
                 (1, 'a', 'old', false, 2, 0.2), (9, 'z', 'extra', true, 1, 1)"
            ),
            format!(
                "INSERT INTO {t}.item (id, code, label, ratio) VALUES \
                 (2, 'b', E'line\\n\\n\\nblank', 'NaN')"
            ),
            format!("INSERT INTO {s}.auto (v) VALUES ('one'), ('two')"),
        ],
    );
    let source = reader(postgres());
    let target = reader(postgres());
    let (from, to) = (table(s, "item"), table(t, "item"));

    let (plan, _) = compare(&source, &from, &target, &to);
    assert!(
        plan.skipped
            .contains(&("cost".into(), Skip::Unsupported("money".into())))
    );
    assert!(plan.skipped.contains(&("seq".into(), Skip::Identity)));
    same_after_script(&source, &from, &target, &to, &writer, (1, 1, 1));
    same_after_script(
        &source,
        &table(s, "auto"),
        &target,
        &table(t, "auto"),
        &writer,
        (2, 0, 0),
    );
}

#[test]
fn mysql_data_script_makes_the_target_like_the_source() {
    let writer = mysql();
    let (s, t) = ("raica_analyze_c_src", "raica_analyze_c_tgt");
    let columns = "(id bigint, code varchar(20), label text, flag tinyint, price decimal(10,3), \
                   ratio float, wide double, raw blob, bits bit(8), at timestamp(6) NULL, \
                   d datetime, j json, e enum('a','b'), twice bigint AS (id * 2) STORED, \
                   PRIMARY KEY (id, code))";
    let _scratch = mysql_databases(
        &writer,
        s,
        t,
        &[
            format!("CREATE TABLE {s}.item {columns}"),
            format!("CREATE TABLE {t}.item {columns}"),
            format!("CREATE TABLE {s}.auto (id int AUTO_INCREMENT PRIMARY KEY, v text)"),
            format!("CREATE TABLE {t}.auto (id int AUTO_INCREMENT PRIMARY KEY, v text)"),
            format!(
                "INSERT INTO {s}.item (id, code, label, flag, price, ratio, wide, raw, bits, at, d, j, e) \
                 VALUES (9007199254740993, 'a', 'it''s \\\\ \"q\"; -- ☃', 1, 1.5, 0.1, 0.1, \
                 X'DEADBEEF', b'10100101', '2024-01-02 03:04:05.123456', '2024-01-02 03:04:05', \
                 '{{\"a\": \"x'';y\"}}', 'b'), \
                 (2, 'B', 'line\\n\\n\\nblank', NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL), \
                 (3, 'é', '', 0, -1, -2.5, 1e300, X'', b'0', NULL, NULL, '[]', 'a')"
            ),
            format!(
                "INSERT INTO {t}.item (id, code, label) VALUES (9007199254740992, 'a', 'neighbour'), \
                 (9007199254740993, 'a', 'old'), (2, 'B', 'line\\n\\n\\nblank')"
            ),
            "SET SESSION sql_mode = CONCAT(@@sql_mode, ',NO_AUTO_VALUE_ON_ZERO')".to_string(),
            format!("INSERT INTO {s}.auto VALUES (0, 'zero'), (5, 'five')"),
            "SET SESSION sql_mode = DEFAULT".to_string(),
        ],
    );
    let source = reader(mysql());
    let target = reader(mysql());
    let (from, to) = (table(s, "item"), table(t, "item"));

    let (plan, _) = compare(&source, &from, &target, &to);
    assert!(plan.skipped.contains(&("twice".into(), Skip::Generated)));
    same_after_script(&source, &from, &target, &to, &writer, (1, 1, 1));
    same_after_script(
        &source,
        &table(s, "auto"),
        &target,
        &table(t, "auto"),
        &writer,
        (2, 0, 0),
    );
}

#[test]
fn sqlite_data_script_makes_the_target_like_the_source() {
    let (source_file, target_file) = (File::new(), File::new());
    let source_writer = source_file.open();
    let writer = target_file.open();
    for session in [&source_writer, &writer] {
        run(
            session,
            "CREATE TABLE item (id, code text, v, PRIMARY KEY (id, code))",
        );
    }
    run(
        &source_writer,
        "INSERT INTO item VALUES (1, 'a', 0.1 + 0.2), (1.5, 'a', 'it''s'), \
         ('1', 'a', x'00ff'), (2, 'é', NULL), (3, 'a', 'nul' || char(0) || 'tail'), \
         (4, 'a', 9e999), (5, 'a', 'NULL'), (6, 'a', 1.0)",
    );
    run(
        &writer,
        "INSERT INTO item VALUES (1, 'a', 0.3), (2, 'é', NULL), (6, 'a', 1), (7, 'a', 'extra')",
    );
    let source = reader(source_file.open());
    let target = reader(target_file.open());
    let item = table("main", "item");
    same_after_script(&source, &item, &target, &item, &writer, (5, 2, 1));
}

#[test]
fn data_compare_refuses_a_table_without_a_primary_key() {
    let file = File::new();
    let writer = file.open();
    run(&writer, "CREATE TABLE loose (id int)");
    run(&writer, "CREATE TABLE keyed (id int PRIMARY KEY)");
    let session = reader(file.open());
    let outcome = block_on(data::prepare(
        session.as_ref(),
        &table("main", "loose"),
        session.as_ref(),
        &table("main", "keyed"),
    ))
    .expect("facts");
    assert_eq!(outcome.map(|_| ()), Err(Refused::NoPrimaryKey));
}

#[test]
fn a_stopped_data_compare_reports_no_result() {
    let file = File::new();
    let writer = file.open();
    run(&writer, "CREATE TABLE t (id integer PRIMARY KEY)");
    run(
        &writer,
        "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < 200000) \
         INSERT INTO t SELECT x FROM n",
    );
    let (source, target) = (reader(file.open()), reader(file.open()));
    let t = table("main", "t");
    let plan = block_on(data::prepare(source.as_ref(), &t, target.as_ref(), &t))
        .expect("facts")
        .expect("plan");
    let running = Run::default();
    let watched = running.clone();
    let stopper = std::thread::spawn(move || {
        while watched.read.load(Ordering::Relaxed) == 0 {
            std::thread::yield_now();
        }
        watched.stop.store(true, Ordering::Relaxed);
    });
    let outcome = data::compare(&source, &target, &plan, &running);
    stopper.join().expect("stopper");
    assert!(matches!(outcome, Err(Problem::Server(_))), "{outcome:?}");
    assert!(running.read.load(Ordering::Relaxed) < 400_000);
}

#[test]
fn more_than_ten_thousand_changes_get_a_count_and_no_script() {
    let (source_file, target_file) = (File::new(), File::new());
    for (file, rows) in [(&source_file, data::LIMIT + 1), (&target_file, 0)] {
        let writer = file.open();
        run(&writer, "CREATE TABLE t (id integer PRIMARY KEY)");
        if rows > 0 {
            run(
                &writer,
                &format!(
                    "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < {rows}) \
                     INSERT INTO t SELECT x FROM n"
                ),
            );
        }
    }
    let t = table("main", "t");
    let (plan, comparison) = compare(
        &reader(source_file.open()),
        &t,
        &reader(target_file.open()),
        &t,
    );
    assert_eq!(comparison.missing, data::LIMIT + 1);
    assert!(comparison.too_many());
    assert_eq!(data::script(&plan, &comparison, Ticks::default()), None);
}

fn report(session: &Db) -> Report {
    block_on(slow::read(session.as_ref(), Measure::Total)).expect("report")
}

#[test]
fn postgres_slow_queries_say_what_is_missing_and_enable_nothing() {
    let writer = postgres();
    let database = "raica_analyze_slow";
    let role = "raica_analyze_viewer";
    let _scratch = Scratch::new(
        writer.clone(),
        &[
            format!("CREATE DATABASE {database}"),
            format!("CREATE ROLE {role} LOGIN PASSWORD 'viewer'"),
        ],
        vec![
            format!("DROP DATABASE IF EXISTS {database} WITH (FORCE)"),
            format!("DROP ROLE IF EXISTS {role}"),
        ],
    );
    let session = reader(connect(
        postgres_profile(database, "postgres"),
        Some("raica"),
    ));
    assert!(matches!(
        report(&session),
        Report::Blocked(Blocked::ExtensionMissing)
    ));
    let installed = count(
        &connect(postgres_profile(database, "postgres"), Some("raica")),
        "pg_extension WHERE extname = 'pg_stat_statements'",
    );
    assert_eq!(installed, "0");
    run(
        &connect(postgres_profile(database, "postgres"), Some("raica")),
        "CREATE EXTENSION pg_stat_statements",
    );
    match report(&session) {
        Report::Listed { own_only, .. } => assert_eq!(own_only, None),
        Report::Blocked(blocked) => assert_eq!(blocked, Blocked::NotPreloaded),
    }
    let limited = reader(connect(postgres_profile(database, role), Some("viewer")));
    match report(&limited) {
        Report::Listed { own_only, .. } => assert_eq!(own_only.as_deref(), Some(role)),
        Report::Blocked(blocked) => assert_eq!(blocked, Blocked::NotPreloaded),
    }
}

#[test]
fn mysql_slow_queries_list_statements_or_name_the_missing_grant() {
    let writer = mysql();
    let user = "raica_analyze_viewer";
    let _scratch = Scratch::new(
        writer.clone(),
        &[format!("CREATE USER '{user}'@'%' IDENTIFIED BY 'viewer'")],
        vec![format!("DROP USER IF EXISTS '{user}'@'%'")],
    );
    let session = reader(mysql());
    run(&writer, "SELECT 'raica pro slow query probe'");
    for measure in [Measure::Calls, Measure::Total, Measure::Mean, Measure::Rows] {
        let listed = block_on(slow::read(session.as_ref(), measure)).expect("report");
        let Report::Listed { statements, .. } = listed else {
            panic!("{listed:?}");
        };
        assert!(!statements.is_empty());
        let by = |index: usize| {
            let statement = &statements[index];
            match measure {
                Measure::Calls => statement.calls,
                Measure::Total => statement.total_ms,
                Measure::Mean => statement.mean_ms,
                Measure::Rows => statement.rows,
            }
        };
        assert!((1..statements.len()).all(|index| by(index - 1) >= by(index)));
    }
    let limited = reader(connect(mysql_profile(user), Some("viewer")));
    assert!(matches!(
        report(&limited),
        Report::Blocked(Blocked::NoAccess(_))
    ));
}

#[test]
fn mysql_data_script_changes_the_rows_it_names_whatever_the_session_settings() {
    let writer = mysql();
    let (s, t) = ("raica_analyze_k_src", "raica_analyze_k_tgt");
    let mut statements = vec!["SET time_zone = '+00:00'".to_string()];
    for database in [s, t] {
        statements.push(format!(
            "CREATE TABLE {database}.moment (at timestamp PRIMARY KEY, note text)"
        ));
        statements.push(format!(
            "CREATE TABLE {database}.word (id varchar(40) PRIMARY KEY, note text) \
             CHARACTER SET utf8mb4 COLLATE utf8mb4_bin"
        ));
    }
    statements.extend([
        format!(
            "INSERT INTO {s}.moment VALUES ('2026-01-01 00:00:00', 'same'), \
             ('2026-01-01 07:00:00', 'new'), ('2026-02-01 00:00:00', 'kept'), \
             ('2026-03-01 07:00:00', 'added')"
        ),
        format!(
            "INSERT INTO {t}.moment VALUES ('2026-01-01 00:00:00', 'same'), \
             ('2026-01-01 07:00:00', 'old'), ('2026-02-01 00:00:00', 'kept'), \
             ('2026-02-01 07:00:00', 'extra')"
        ),
        format!(
            "INSERT INTO {s}.word VALUES ('é', 'ü'), ('Ã©', 'same'), ('a\\\\b', 'new'), \
             ('a\\\\\\\\b', 'same')"
        ),
        format!(
            "INSERT INTO {t}.word VALUES ('é', 'old'), ('Ã©', 'same'), ('a\\\\b', 'old'), \
             ('a\\\\\\\\b', 'same')"
        ),
    ]);
    let _scratch = mysql_databases(&writer, s, t, &statements);
    for setting in [
        "SET time_zone = '+07:00'",
        "SET NAMES latin1",
        "SET sql_mode = 'NO_BACKSLASH_ESCAPES'",
    ] {
        run(&writer, setting);
    }
    let source = reader(mysql());
    let target = reader(mysql());
    for (name, expected) in [("moment", (1, 1, 1)), ("word", (0, 2, 0))] {
        same_after_script(
            &source,
            &table(s, name),
            &target,
            &table(t, name),
            &writer,
            expected,
        );
    }
    let Outcome::Rows(rows) = run(
        &writer,
        "SELECT CONCAT_WS(' ', @@time_zone, @@character_set_client, @@sql_mode)",
    ) else {
        panic!("no rows");
    };
    assert_eq!(
        rows.rows[0][0].as_text(),
        Some("+07:00 latin1 NO_BACKSLASH_ESCAPES")
    );
}

#[test]
fn postgres_data_script_changes_the_rows_it_names_whatever_the_session_settings() {
    let writer = postgres();
    let (s, t) = ("raica_analyze_k_src", "raica_analyze_k_tgt");
    let columns = "(id text PRIMARY KEY, at timestamptz, span interval, note text)";
    let _scratch = postgres_schemas(
        &writer,
        s,
        t,
        &[
            format!("CREATE TABLE {s}.word {columns}"),
            format!("CREATE TABLE {t}.word {columns}"),
            format!(
                "INSERT INTO {s}.word VALUES ('é', '2026-01-02 03:00:00+00', \
                 '-1 day -02:00:00', 'ü'), ('Ã©', NULL, NULL, 'same'), (E'a\\\\b', NULL, NULL, 'new')"
            ),
            format!(
                "INSERT INTO {t}.word VALUES ('é', NULL, NULL, 'old'), \
                 ('Ã©', NULL, NULL, 'same'), (E'a\\\\b', NULL, NULL, 'old')"
            ),
        ],
    );
    for setting in [
        "SET client_encoding = 'latin1'",
        "SET standard_conforming_strings = off",
        "SET datestyle = 'German'",
        "SET intervalstyle = 'sql_standard'",
        "SET timezone = 'Asia/Kolkata'",
    ] {
        run(&writer, setting);
    }
    let source = reader(postgres());
    let target = reader(postgres());
    same_after_script(
        &source,
        &table(s, "word"),
        &target,
        &table(t, "word"),
        &writer,
        (0, 2, 0),
    );
    assert_eq!(session_settings(&writer), "LATIN1");
}

fn session_settings(session: &Db) -> String {
    let query = match session.engine().dialect() {
        Dialect::Postgres => "SHOW client_encoding",
        Dialect::Mysql => {
            "SELECT CONCAT_WS(' ', @@time_zone, @@sql_mode, @@character_set_client, \
             @@character_set_results, @@collation_connection)"
        }
        Dialect::Sqlite | Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
    };
    let Outcome::Rows(rows) = run(session, query) else {
        panic!("no rows");
    };
    rows.rows[0][0].as_text().unwrap_or_default().to_string()
}

fn script_that_fails_midway(
    source: &Db,
    target: &Db,
    source_schema: &str,
    target_schema: &str,
    writer: &Db,
) -> String {
    let (plan, comparison) = compare(
        source,
        &table(source_schema, "moment"),
        target,
        &table(target_schema, "moment"),
    );
    let script = data::script(&plan, &comparison, Ticks::default()).expect("script");
    run(
        writer,
        &format!(
            "INSERT INTO {target_schema}.moment SELECT * FROM {source_schema}.moment WHERE note = 'é added'"
        ),
    );
    script
}

fn fails_and_leaves_the_session_as_it_was(
    writer_profile: ConnectionProfile,
    owner: &Db,
    schemas: (&str, &str),
    settings: &[&str],
    reader_session: impl Fn() -> Db,
) {
    let (source_schema, target_schema) = schemas;
    let source = reader(reader_session());
    let target = reader(reader_session());
    for (environment, commit_mode) in [
        (Environment::Local, CommitMode::Auto),
        (Environment::Local, CommitMode::Manual),
        (Environment::Prod, CommitMode::Safe),
    ] {
        let writer = connect(
            ConnectionProfile {
                environment,
                ..writer_profile.clone()
            },
            Some("raica"),
        );
        for setting in settings {
            run(&writer, setting);
        }
        if commit_mode == CommitMode::Manual {
            block_on(writer.set_commit_mode(commit_mode)).expect("manual commit");
        }
        let began = session_settings(&writer);
        run(
            owner,
            &format!("DELETE FROM {target_schema}.moment WHERE note = 'é added'"),
        );
        run(
            owner,
            &format!("UPDATE {target_schema}.moment SET note = 'old'"),
        );
        let script =
            script_that_fails_midway(&source, &target, source_schema, target_schema, owner);
        let engine = writer.engine();
        if environment == Environment::Prod {
            let work = Work::Script(vec![script.clone()]);
            let opened = block_on(writer.safe_run_reporting(None, work, 100, SAFE_RUN_HOLD));
            assert!(opened.is_err(), "{script}");
        } else {
            let statements: Vec<&str> = script_statements(&script, engine.dialect())
                .into_iter()
                .map(|range| &script[range])
                .collect();
            let ran = statements
                .iter()
                .position(|statement| {
                    block_on(writer.execute_irreversible(None, statement, 0)).is_err()
                })
                .expect("a statement fails");
            for restore in left_changed(engine.dialect(), &statements, ran) {
                let restored = block_on(writer.execute(None, restore, 0));
                let aborted = engine == Engine::Postgres && commit_mode == CommitMode::Manual;
                assert_eq!(restored.is_err(), aborted, "{restore}: {restored:?}");
            }
        }
        if commit_mode == CommitMode::Manual {
            block_on(writer.rollback()).expect("rollback");
        }
        assert_eq!(
            session_settings(&writer),
            began,
            "{commit_mode:?}\n{script}"
        );
    }
}

#[test]
fn a_mysql_data_script_that_fails_midway_leaves_the_session_as_it_began() {
    let owner = mysql();
    let (s, t) = ("raica_analyze_w_src", "raica_analyze_w_tgt");
    let mut statements = vec!["SET time_zone = '+00:00'".to_string()];
    for database in [s, t] {
        statements.push(format!(
            "CREATE TABLE {database}.moment (at timestamp PRIMARY KEY, note text) \
             CHARACTER SET utf8mb4"
        ));
    }
    statements.push(format!(
        "INSERT INTO {s}.moment VALUES ('2026-01-01 07:00:00', 'é a\\\\b'), \
         ('2026-03-01 07:00:00', 'é added')"
    ));
    statements.push(format!(
        "INSERT INTO {t}.moment VALUES ('2026-01-01 07:00:00', 'old')"
    ));
    let _scratch = mysql_databases(&owner, s, t, &statements);
    fails_and_leaves_the_session_as_it_was(
        mysql_profile("root"),
        &owner,
        (s, t),
        &[
            "SET time_zone = '+07:00'",
            "SET NAMES latin1",
            "SET sql_mode = 'NO_BACKSLASH_ESCAPES'",
        ],
        mysql,
    );
}

#[test]
fn a_postgres_data_script_that_fails_midway_leaves_the_session_as_it_began() {
    let owner = postgres();
    let (s, t) = ("raica_analyze_w_src", "raica_analyze_w_tgt");
    let columns = "(at timestamptz PRIMARY KEY, note text)";
    let _scratch = postgres_schemas(
        &owner,
        s,
        t,
        &[
            format!("CREATE TABLE {s}.moment {columns}"),
            format!("CREATE TABLE {t}.moment {columns}"),
            format!(
                "INSERT INTO {s}.moment VALUES ('2026-01-01 07:00:00+00', 'é'), \
                 ('2026-03-01 07:00:00+00', 'é added')"
            ),
            format!("INSERT INTO {t}.moment VALUES ('2026-01-01 07:00:00+00', 'old')"),
        ],
    );
    fails_and_leaves_the_session_as_it_was(
        postgres_profile("raica", "postgres"),
        &owner,
        (s, t),
        &["SET client_encoding = 'latin1'"],
        postgres,
    );
}

#[test]
fn sqlite_data_compare_refuses_text_it_could_not_write_back() {
    let (source_file, target_file) = (File::new(), File::new());
    let source_writer = source_file.open();
    let writer = target_file.open();
    for (session, note) in [(&source_writer, "new"), (&writer, "old")] {
        run(
            session,
            "CREATE TABLE real (id text PRIMARY KEY, note text)",
        );
        run(
            session,
            &format!("INSERT INTO real VALUES (char(65533), '{note}'), ('é', 'same')"),
        );
        run(
            session,
            "CREATE TABLE broken (id text PRIMARY KEY, note text)",
        );
        run(
            session,
            &format!(
                "INSERT INTO broken VALUES (cast(x'ff' AS text), '{note}'), (char(65533), 'same')"
            ),
        );
    }
    let source = reader(source_file.open());
    let target = reader(target_file.open());
    let real = table("main", "real");
    same_after_script(&source, &real, &target, &real, &writer, (0, 1, 0));
    let broken = table("main", "broken");
    let plan = block_on(data::prepare(
        source.as_ref(),
        &broken,
        target.as_ref(),
        &broken,
    ))
    .expect("facts")
    .expect("plan");
    let outcome = data::compare(&source, &target, &plan, &Run::default());
    assert!(
        matches!(
            &outcome,
            Err(Problem::Server(Error::Refused(Refusal::UndecodedText(column)))) if column == "id"
        ),
        "{outcome:?}"
    );
}
