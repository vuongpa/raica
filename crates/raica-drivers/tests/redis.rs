mod support;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use raica_domain::{
    Cell, Column, CommitMode, ConnectionProfile, Engine, Error, Feature, Outcome, PageRequest,
    ReadLimits, Refusal, RowSink, SslMode, TableRef, TransactionState, Transport, Work,
};
use raica_drivers::registry;
use support::*;

fn profile(ssl: SslMode, host: &str, database: &str) -> ConnectionProfile {
    ConnectionProfile {
        engine: Engine::Redis,
        host: host.into(),
        port: Some(1),
        user: "default".into(),
        database: database.into(),
        ssl,
        ..Default::default()
    }
}

fn local(ssl: SslMode, database: &str) -> ConnectionProfile {
    ConnectionProfile {
        engine: Engine::Redis,
        host: "127.0.0.1".into(),
        port: Some(6379),
        user: "default".into(),
        database: database.into(),
        ssl,
        ..Default::default()
    }
}

fn limits() -> ReadLimits {
    ReadLimits {
        rows: 100,
        bytes: 64 * 1024,
        cell_bytes: 1024,
        time: Duration::from_secs(5),
    }
}

fn page(schema: &str, name: &str, offset: u64, limit: u64) -> PageRequest {
    PageRequest {
        table: TableRef {
            schema: schema.into(),
            name: name.into(),
        },
        filter: None,
        sort: Vec::new(),
        offset,
        limit,
    }
}

#[test]
fn the_registry_has_a_redis_driver() {
    let driver = registry().driver(Engine::Redis).expect("redis driver");
    assert_eq!(driver.engine(), Engine::Redis);
}

#[test]
fn tools_cannot_run_queries_on_redis() {
    let driver = registry().driver(Engine::Redis).unwrap();
    let profile = profile(SslMode::Disable, "127.0.0.1", "0");
    let outcome = block_on(driver.read_only_query(&profile, None, "GET key", limits()));
    assert!(matches!(
        outcome,
        Err(Error::Refused(Refusal::Unsupported(
            Engine::Redis,
            Feature::AiTools
        )))
    ));
}

#[test]
fn tls_modes_that_were_not_checked_are_refused() {
    let driver = registry().driver(Engine::Redis).unwrap();
    for ssl in [SslMode::Require, SslMode::VerifyCa, SslMode::VerifyFull] {
        let profile = profile(ssl, "127.0.0.1", "0");
        let outcome = block_on(driver.connect(&profile, None));
        assert!(
            matches!(outcome, Err(Error::Refused(Refusal::Driver(_)))),
            "{ssl:?}: {:?}",
            outcome.err()
        );
    }
}

#[test]
fn plain_modes_pass_tls_validation() {
    let driver = registry().driver(Engine::Redis).unwrap();
    for ssl in [SslMode::Disable, SslMode::Prefer] {
        let profile = profile(ssl, "127.0.0.1", "0");
        let outcome = block_on(driver.connect(&profile, None));
        assert!(outcome.is_err());
        assert!(
            !matches!(
                outcome,
                Err(Error::Refused(Refusal::Driver(ref message))) if message.contains("TLS")
            ),
            "{ssl:?}: {:?}",
            outcome.err()
        );
    }
}

#[test]
fn bad_hosts_and_database_indices_are_refused() {
    let driver = registry().driver(Engine::Redis).unwrap();
    for (host, database) in [
        ("/tmp/redis.sock", "0"),
        ("127.0.0.1", "abc"),
        ("127.0.0.1", "-1"),
        ("bad host", "0"),
    ] {
        let profile = profile(SslMode::Disable, host, database);
        let outcome = block_on(driver.connect(&profile, Some("pw")));
        assert!(
            matches!(outcome, Err(Error::Refused(Refusal::Driver(_)))),
            "{host:?} {database:?}: {:?}",
            outcome.err()
        );
    }
}

struct Sink {
    rows: Arc<Mutex<Vec<Vec<Cell>>>>,
    columns: Arc<Mutex<Vec<Column>>>,
}

impl RowSink for Sink {
    fn row(&mut self, _columns: &[Column], cells: Vec<Cell>) -> raica_domain::Result<()> {
        self.rows.lock().unwrap().push(cells);
        Ok(())
    }

    fn finish(&mut self, columns: &[Column]) -> raica_domain::Result<()> {
        *self.columns.lock().unwrap() = columns.to_vec();
        Ok(())
    }
}

struct Cleanup {
    client: Option<redis::Client>,
    keys: Vec<String>,
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        let Some(client) = &self.client else {
            return;
        };
        let Ok(mut conn) = client.get_connection() else {
            return;
        };
        for key in &self.keys {
            let _ = redis::cmd("DEL").arg(key).query::<redis::Value>(&mut conn);
        }
    }
}

fn seed(conn: &mut redis::Connection, args: &[&str]) {
    let mut cmd = redis::cmd(args[0]);
    for arg in &args[1..] {
        cmd.arg(*arg);
    }
    cmd.query::<redis::Value>(conn)
        .unwrap_or_else(|error| panic!("seed {args:?}: {error}"));
}

#[test]
#[ignore = "needs Redis on 127.0.0.1:6379, see docs/develop.md"]
fn redis_lists_every_key_of_a_database_with_a_few_thousand() {
    let client = redis::Client::open("redis://127.0.0.1:6379/2").unwrap();
    let mut conn = client.get_connection().unwrap();
    let prefix = format!("raica:scan:{}", std::process::id());
    let keys: Vec<String> = (0..3000).map(|index| format!("{prefix}:{index}")).collect();
    let _cleanup = Cleanup {
        client: Some(client),
        keys: keys.clone(),
    };
    for key in &keys {
        seed(&mut conn, &["SET", key, "1"]);
    }

    let session = connect(&local(SslMode::Disable, "2"), None).unwrap();
    let listed = block_on(session.tables("db2"))
        .unwrap()
        .into_iter()
        .filter(|table| table.table.name.starts_with(&prefix))
        .count();
    assert_eq!(listed, keys.len());
}

#[test]
#[ignore = "needs Redis on 127.0.0.1:6379, see docs/develop.md"]
fn redis_reads_and_refuses_writes() {
    let client = redis::Client::open("redis://127.0.0.1:6379/0").unwrap();
    let mut conn = client.get_connection().unwrap();
    let prefix = format!("raica:test:{}", std::process::id());
    let string = format!("{prefix}:str");
    let binary = format!("{prefix}:bin");
    let hash = format!("{prefix}:hash");
    let list = format!("{prefix}:list");
    let set = format!("{prefix}:set");
    let zset = format!("{prefix}:zset");
    let stream = format!("{prefix}:stream");
    let keys = vec![
        string.clone(),
        binary.clone(),
        hash.clone(),
        list.clone(),
        set.clone(),
        zset.clone(),
        stream.clone(),
    ];
    let _cleanup = Cleanup {
        client: Some(client.clone()),
        keys: keys.clone(),
    };
    seed(&mut conn, &["SET", &string, "hello"]);
    redis::cmd("SET")
        .arg(&binary)
        .arg(&[0xffu8, 0xfe, 0x00][..])
        .query::<redis::Value>(&mut conn)
        .unwrap();
    seed(&mut conn, &["HSET", &hash, "a", "1", "b", "2"]);
    seed(&mut conn, &["RPUSH", &list, "x", "y", "z"]);
    seed(&mut conn, &["SADD", &set, "m1", "m2"]);
    seed(&mut conn, &["ZADD", &zset, "1.5", "one", "2", "two"]);
    seed(&mut conn, &["XADD", &stream, "*", "f", "v"]);

    let db1_client = redis::Client::open("redis://127.0.0.1:6379/1").unwrap();
    let mut conn1 = db1_client.get_connection().unwrap();
    let db1_key = format!("{prefix}:db1");
    seed(&mut conn1, &["SET", &db1_key, "one"]);
    let _db1_cleanup = Cleanup {
        client: Some(db1_client),
        keys: vec![db1_key.clone()],
    };

    let session = connect(&local(SslMode::Disable, "0"), None).unwrap();
    assert!(session.state().read_only);
    assert_eq!(session.state().commit_mode, CommitMode::Auto);
    assert_eq!(session.state().transaction, TransactionState::Idle);
    assert_eq!(session.transport(), Some(Transport::Plain));
    assert_eq!(session.current_schema().as_deref(), Some("db0"));

    let schemas = block_on(session.schemas()).unwrap();
    assert!(schemas.iter().any(|name| name == "db0"), "{schemas:?}");
    let databases = block_on(session.databases()).unwrap();
    assert!(databases.iter().any(|name| name == "db0"), "{databases:?}");

    let tables = block_on(session.tables("db0")).unwrap();
    let names: Vec<String> = tables
        .iter()
        .map(|table| table.table.name.clone())
        .collect();
    for key in &keys {
        assert!(names.contains(key), "{key} missing from {names:?}");
    }

    let string_structure = block_on(session.structure(&TableRef {
        schema: "db0".into(),
        name: string.clone(),
    }))
    .unwrap();
    assert_eq!(string_structure.columns.len(), 1);
    assert_eq!(string_structure.columns[0].name, "value");
    assert_eq!(string_structure.columns[0].type_name, "string");
    assert!(string_structure.ddl.is_none());
    assert!(string_structure.indexes.is_empty());

    let hash_structure = block_on(session.structure(&TableRef {
        schema: "db0".into(),
        name: hash.clone(),
    }))
    .unwrap();
    assert_eq!(
        hash_structure
            .columns
            .iter()
            .map(|column| column.name.as_str())
            .collect::<Vec<_>>(),
        vec!["field", "value"]
    );

    let list_structure = block_on(session.structure(&TableRef {
        schema: "db0".into(),
        name: list.clone(),
    }))
    .unwrap();
    assert_eq!(
        list_structure
            .columns
            .iter()
            .map(|column| column.name.as_str())
            .collect::<Vec<_>>(),
        vec!["index", "value"]
    );

    let zset_structure = block_on(session.structure(&TableRef {
        schema: "db0".into(),
        name: zset.clone(),
    }))
    .unwrap();
    assert_eq!(
        zset_structure
            .columns
            .iter()
            .map(|column| column.name.as_str())
            .collect::<Vec<_>>(),
        vec!["member", "score"]
    );

    let stream_structure = block_on(session.structure(&TableRef {
        schema: "db0".into(),
        name: stream.clone(),
    }))
    .unwrap();
    assert_eq!(
        stream_structure
            .columns
            .iter()
            .map(|column| column.name.as_str())
            .collect::<Vec<_>>(),
        vec!["id", "value"]
    );

    let missing = block_on(session.structure(&TableRef {
        schema: "db0".into(),
        name: format!("{prefix}:missing"),
    }))
    .unwrap();
    assert_eq!(missing.columns.len(), 1);

    let string_page = block_on(session.fetch_page(&page("db0", &string, 0, 10))).unwrap();
    assert_eq!(string_page.rows, vec![vec![Cell::text("hello")]]);
    assert_eq!(
        block_on(session.count_rows(&page("db0", &string, 0, 10))).unwrap(),
        1
    );

    let binary_page = block_on(session.fetch_page(&page("db0", &binary, 0, 10))).unwrap();
    assert!(matches!(binary_page.rows[0][0], Cell::Binary(3)));

    let hash_page = block_on(session.fetch_page(&page("db0", &hash, 0, 10))).unwrap();
    assert_eq!(hash_page.rows.len(), 2);
    let mut fields: Vec<String> = hash_page
        .rows
        .iter()
        .map(|row| row[0].as_text().unwrap().to_string())
        .collect();
    fields.sort();
    assert_eq!(fields, vec!["a", "b"]);
    assert_eq!(
        block_on(session.count_rows(&page("db0", &hash, 0, 10))).unwrap(),
        2
    );

    let list_page = block_on(session.fetch_page(&page("db0", &list, 0, 10))).unwrap();
    assert_eq!(
        list_page.rows,
        vec![
            vec![Cell::text("0"), Cell::text("x")],
            vec![Cell::text("1"), Cell::text("y")],
            vec![Cell::text("2"), Cell::text("z")]
        ]
    );
    let list_slice = block_on(session.fetch_page(&page("db0", &list, 1, 1))).unwrap();
    assert_eq!(
        list_slice.rows,
        vec![vec![Cell::text("1"), Cell::text("y")]]
    );
    assert!(list_slice.truncated);

    let set_page = block_on(session.fetch_page(&page("db0", &set, 0, 10))).unwrap();
    assert_eq!(set_page.rows.len(), 2);

    let zset_page = block_on(session.fetch_page(&page("db0", &zset, 0, 10))).unwrap();
    assert_eq!(
        zset_page.rows,
        vec![
            vec![Cell::text("one"), Cell::text("1.5")],
            vec![Cell::text("two"), Cell::text("2")]
        ]
    );

    let stream_page = block_on(session.fetch_page(&page("db0", &stream, 0, 10))).unwrap();
    assert_eq!(stream_page.rows.len(), 1);
    assert_eq!(stream_page.rows[0][1].as_text(), Some("{\"f\":\"v\"}"));

    let get = block_on(session.execute(None, &format!("GET {string}"), 10)).unwrap();
    let Outcome::Rows(get) = get.outcome else {
        panic!("expected rows");
    };
    assert_eq!(get.rows, vec![vec![Cell::text("hello")]]);

    let hgetall = block_on(session.execute(None, &format!("HGETALL {hash}"), 10)).unwrap();
    let Outcome::Rows(hgetall) = hgetall.outcome else {
        panic!("expected rows");
    };
    assert_eq!(hgetall.rows.len(), 2);
    assert_eq!(hgetall.columns[0].name, "field");

    let lrange = block_on(session.execute(None, &format!("LRANGE {list} 0 -1"), 2)).unwrap();
    let Outcome::Rows(lrange) = lrange.outcome else {
        panic!("expected rows");
    };
    assert_eq!(lrange.rows.len(), 2);
    assert!(lrange.truncated);

    let scan = block_on(session.execute(None, "SCAN 0", 1000)).unwrap();
    let Outcome::Rows(scan) = scan.outcome else {
        panic!("expected rows");
    };
    assert_eq!(scan.columns[0].name, "value");

    let mget =
        block_on(session.execute(None, &format!("MGET {string} {prefix}:missing"), 10)).unwrap();
    let Outcome::Rows(mget) = mget.outcome else {
        panic!("expected rows");
    };
    assert_eq!(mget.rows, vec![vec![Cell::text("hello")], vec![Cell::Null]]);

    let zrange =
        block_on(session.execute(None, &format!("ZRANGE {zset} 0 -1 WITHSCORES"), 10)).unwrap();
    let Outcome::Rows(zrange) = zrange.outcome else {
        panic!("expected rows");
    };
    assert_eq!(zrange.columns.len(), 2);
    assert_eq!(zrange.rows.len(), 2);

    let rows = Arc::new(Mutex::new(Vec::new()));
    let columns = Arc::new(Mutex::new(Vec::new()));
    let sink = Sink {
        rows: rows.clone(),
        columns: columns.clone(),
    };
    block_on(session.stream(None, &format!("LRANGE {list} 0 -1"), Box::new(sink))).unwrap();
    assert_eq!(rows.lock().unwrap().len(), 3);
    assert_eq!(columns.lock().unwrap()[0].name, "value");

    for statement in [
        format!("SET {string} changed"),
        format!("DEL {string}"),
        "EVAL \"return 1\" 0".to_string(),
        "CONFIG GET *".to_string(),
        "FLUSHALL".to_string(),
        "KEYS *".to_string(),
        format!("HSET {hash} c 3"),
        format!("EXPIRE {string} 10"),
        "UNLINK key".to_string(),
        "MULTI".to_string(),
    ] {
        let outcome = block_on(session.execute(None, &statement, 10));
        assert!(
            matches!(outcome, Err(Error::ReadOnly) | Err(Error::Refused(_))),
            "{statement}: {outcome:?}"
        );
        let confirmed = block_on(session.execute_irreversible(None, &statement, 10));
        assert!(
            matches!(confirmed, Err(Error::ReadOnly) | Err(Error::Refused(_))),
            "{statement} confirmed: {confirmed:?}"
        );
    }

    let still = block_on(session.execute(None, &format!("GET {string}"), 10)).unwrap();
    let Outcome::Rows(still) = still.outcome else {
        panic!("expected rows");
    };
    assert_eq!(still.rows, vec![vec![Cell::text("hello")]]);

    block_on(session.use_schema("db1")).unwrap();
    assert_eq!(session.current_schema().as_deref(), Some("db1"));
    let db1_tables = block_on(session.tables("db1")).unwrap();
    assert!(
        db1_tables.iter().any(|table| table.table.name == db1_key),
        "{db1_tables:?}"
    );
    let db1_page = block_on(session.fetch_page(&page("db1", &db1_key, 0, 10))).unwrap();
    assert_eq!(db1_page.rows, vec![vec![Cell::text("one")]]);
    block_on(session.use_schema("0")).unwrap();
    assert_eq!(session.current_schema().as_deref(), Some("db0"));
    assert!(block_on(session.use_schema("nope")).is_err());

    block_on(session.cancel()).unwrap();
    let after_cancel = block_on(session.execute(None, &format!("GET {string}"), 10)).unwrap();
    let Outcome::Rows(after_cancel) = after_cancel.outcome else {
        panic!("expected rows");
    };
    assert_eq!(after_cancel.rows, vec![vec![Cell::text("hello")]]);

    block_on(session.set_read_only(true)).unwrap();
    assert!(matches!(
        block_on(session.set_read_only(false)),
        Err(Error::Refused(Refusal::Unsupported(
            Engine::Redis,
            Feature::Writes
        )))
    ));
    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
    block_on(session.commit()).unwrap();
    block_on(session.rollback()).unwrap();
    assert_eq!(
        block_on(session.expire_idle(Duration::from_secs(1))).unwrap(),
        None
    );
    assert!(matches!(
        block_on(session.apply(&page("db0", &string, 0, 1).table, &[])),
        Err(Error::Refused(Refusal::Unsupported(
            Engine::Redis,
            Feature::Editing
        )))
    ));
    assert!(matches!(
        block_on(session.server_sessions()),
        Err(Error::Refused(Refusal::Unsupported(
            Engine::Redis,
            Feature::Sessions
        )))
    ));
    assert!(matches!(
        block_on(session.safe_run(
            None,
            Work::Script(vec!["SET a b".into()]),
            0,
            Duration::ZERO
        )),
        Err(Error::Refused(Refusal::Unsupported(
            Engine::Redis,
            Feature::Writes
        )))
    ));
    assert!(block_on(session.objects("db0")).unwrap().is_empty());
    assert!(
        block_on(session.definition(&raica_domain::SchemaObject {
            kind: raica_domain::ObjectKind::Function,
            schema: "db0".into(),
            name: "none".into(),
            detail: None,
            oid: None,
        }))
        .unwrap()
        .is_none()
    );
    session.close_tunnel();
    drop(session);
}
