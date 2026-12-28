use std::{
    fs,
    io::{BufRead as _, BufReader, Write as _},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::Arc,
};

use futures::executor::block_on;
use raica_domain::{
    ConnectionId, ConnectionProfile, Engine, Environment, HistoryEntry, Outcome, Session,
    sql::Dialect,
};
use serde_json::{Value, json};

const PASSWORD: &str = "raica";

struct Config(PathBuf);

impl Config {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("raica-mcp-{}", ConnectionId::new().0));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn save(&self, profiles: &[&ConnectionProfile], password: &str) {
        let connections = json!({"version": 3, "connections": profiles});
        fs::write(self.0.join("connections.json"), connections.to_string()).unwrap();
        let secrets: serde_json::Map<String, Value> = profiles
            .iter()
            .map(|profile| (profile.id.0.to_string(), Value::from(password)))
            .collect();
        fs::write(
            self.0.join("secrets.json"),
            Value::Object(secrets).to_string(),
        )
        .unwrap();
    }

    fn history(&self) -> Vec<HistoryEntry> {
        fs::read_to_string(self.0.join("history.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_raica"));
        command
            .env("RAICA_CONFIG_DIR", &self.0)
            .env("HOME", &self.0)
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY");
        command
    }
}

impl Drop for Config {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Server {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    asked: u64,
}

impl Server {
    fn start(config: &Config) -> Self {
        let mut child = config
            .command()
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            input,
            output,
            asked: 0,
        }
    }

    fn send(&mut self, line: &str) {
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{line}").unwrap();
        input.flush().unwrap();
    }

    fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_else(|error| panic!("{error}: {line:?}"))
    }

    fn request(&mut self, method: &str, parameters: Value) -> Value {
        self.asked += 1;
        let request = json!({
            "jsonrpc": "2.0",
            "id": self.asked,
            "method": method,
            "params": parameters,
        });
        self.send(&request.to_string());
        let response = self.receive();
        assert_eq!(response["id"], self.asked, "{response}");
        response
    }

    fn tool(&mut self, name: &str, arguments: Value) -> std::result::Result<Value, String> {
        let response = self.request("tools/call", json!({"name": name, "arguments": arguments}));
        let result = &response["result"];
        let text = result["content"][0]["text"].as_str().unwrap().to_string();
        if result["isError"] == json!(true) {
            Err(text)
        } else {
            Ok(serde_json::from_str(&text).unwrap())
        }
    }

    fn peak_memory_mb(&self) -> u64 {
        let status =
            fs::read_to_string(format!("/proc/{}/status", self.child.id())).unwrap_or_default();
        status
            .lines()
            .find_map(|line| line.strip_prefix("VmHWM:"))
            .and_then(|value| value.split_whitespace().next())
            .and_then(|value| value.parse::<u64>().ok())
            .map_or(0, |kilobytes| kilobytes / 1024)
    }

    fn query(&mut self, connection: &str, sql: &str) -> std::result::Result<Value, String> {
        self.tool("run_query", json!({"connection": connection, "sql": sql}))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.input = None;
        let status = self.child.wait().unwrap();
        if !std::thread::panicking() {
            assert!(status.success(), "{status}");
        }
    }
}

fn open_profile(name: &str, engine: Engine, database: &str) -> ConnectionProfile {
    let (host, port, user) = match engine.dialect() {
        Dialect::Postgres => ("127.0.0.1", Some(55433), "postgres"),
        Dialect::Mysql => ("127.0.0.1", Some(53306), "root"),
        Dialect::Sqlite => ("", None, ""),
        Dialect::Oracle => ("127.0.0.1", Some(1521), "system"),
        Dialect::Mongo => ("127.0.0.1", Some(27017), ""),
        Dialect::Redis => ("127.0.0.1", Some(6379), "default"),
    };
    ConnectionProfile {
        name: name.into(),
        engine,
        host: host.into(),
        port,
        user: user.into(),
        database: database.into(),
        environment: Environment::Prod,
        ai_access: true,
        ..ConnectionProfile::default()
    }
}

struct Owner(Arc<dyn Session>);

impl Owner {
    fn connect(profile: &ConnectionProfile) -> Self {
        let profile = ConnectionProfile {
            environment: Environment::Local,
            ..profile.clone()
        };
        let driver = raica_drivers::registry().driver(profile.engine).unwrap();
        Self(block_on(driver.connect(&profile, Some(PASSWORD))).unwrap())
    }

    fn run(&self, statement: &str) {
        block_on(self.0.execute_irreversible(None, statement, 100))
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }

    fn value(&self, statement: &str) -> String {
        let outcome = block_on(self.0.execute(None, statement, 100))
            .unwrap()
            .outcome;
        match outcome {
            Outcome::Rows(result) => result.rows[0][0].as_text().unwrap_or("NULL").to_string(),
            Outcome::Affected(_) => panic!("{statement}"),
        }
    }
}

fn refuses_all(server: &mut Server, connection: &str, statements: &[String], untouched: impl Fn()) {
    for statement in statements {
        let answer = server.query(connection, statement);
        assert!(answer.is_err(), "{statement}: {answer:?}");
        untouched();
    }
}

#[test]
fn prints_version_and_help_without_a_display() {
    let config = Config::new();
    let run = |arguments: &[&str]| {
        let output = config
            .command()
            .args(arguments)
            .env("LC_ALL", "C")
            .output()
            .unwrap();
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    let (code, out, _) = run(&["--version"]);
    assert_eq!(code, Some(0));
    assert_eq!(out, format!("raica {}\n", env!("CARGO_PKG_VERSION")));
    let (code, out, _) = run(&["--help"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("raica mcp"), "{out}");
    let (code, _, error) = run(&["--verison"]);
    assert_eq!(code, Some(2));
    assert!(error.contains("--verison"), "{error}");
    assert_eq!(fs::read_dir(&config.0).unwrap().count(), 0);
}

#[test]
fn speaks_the_protocol() {
    let config = Config::new();
    let mut server = Server::start(&config);
    let initialized = server.request(
        "initialize",
        json!({"protocolVersion": "2025-03-26", "capabilities": {}}),
    );
    assert_eq!(initialized["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(initialized["result"]["serverInfo"]["name"], "raica");
    server.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    assert_eq!(server.request("ping", json!({}))["result"], json!({}));
    let tools = server.request("tools/list", json!({}));
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "list_connections",
            "list_tables",
            "describe_table",
            "run_query"
        ]
    );
    assert_eq!(
        server.request("resources/list", json!({}))["error"]["code"],
        -32601
    );
    assert_eq!(
        server.request("tools/call", json!({"name": "write"}))["error"]["code"],
        -32602
    );
    server.send("{not json");
    assert_eq!(server.receive()["error"]["code"], -32700);
}

#[test]
fn only_connections_opened_to_ai_tools_can_be_used() {
    let config = Config::new();
    let open = ConnectionProfile {
        name: "open".into(),
        database: "raica".into(),
        ..open_profile("open", Engine::Postgres, "raica")
    };
    let closed = ConnectionProfile {
        ai_access: false,
        ..open_profile("closed", Engine::Postgres, "raica")
    };
    let asks = ConnectionProfile {
        ask_password: true,
        ..open_profile("asks", Engine::Postgres, "raica")
    };
    let secret = "s3cret-never-shown";
    config.save(&[&open, &closed, &asks], secret);
    let mut server = Server::start(&config);

    let listed = server.tool("list_connections", json!({})).unwrap();
    assert_eq!(
        listed,
        json!({"connections": [{
            "id": open.id.0.to_string(),
            "name": "open",
            "engine": "PostgreSQL",
            "environment": "prod",
            "database": "raica",
        }]})
    );
    for wanted in ["closed".to_string(), closed.id.0.to_string(), "nope".into()] {
        let refused = server.query(&wanted, "select 1").unwrap_err();
        assert!(refused.contains("is open to AI tools"), "{refused}");
    }
    assert!(
        server
            .query("asks", "select 1")
            .unwrap_err()
            .contains("asks for its password")
    );
    assert!(config.history().is_empty());

    for failed in [
        server.query("open", "select 1").unwrap_err(),
        server
            .tool("list_tables", json!({"connection": "open"}))
            .unwrap_err(),
        server
            .tool(
                "describe_table",
                json!({"connection": "open", "table": "t"}),
            )
            .unwrap_err(),
    ] {
        assert!(!failed.contains(secret), "{failed}");
    }

    config.save(&[&closed], secret);
    assert!(server.query("open", "select 1").is_err());
    let listed = server.tool("list_connections", json!({})).unwrap();
    assert_eq!(listed, json!({"connections": []}));
}

#[test]
fn postgres_answers_reads_and_refuses_every_write() {
    let config = Config::new();
    let profile = open_profile("pg", Engine::Postgres, "raica");
    let owner = Owner::connect(&profile);
    let s = format!("mcp_{}", ConnectionId::new().0.simple());
    for statement in [
        format!("create schema {s}"),
        format!("create table {s}.t (id int primary key, note text)"),
        format!("insert into {s}.t values (1, 'a'), (2, null)"),
        format!(
            "create function {s}.w() returns int language sql as $$ insert into {s}.t values (3) returning id $$"
        ),
    ] {
        owner.run(&statement);
    }
    config.save(&[&profile], PASSWORD);
    let mut server = Server::start(&config);

    let answer = server
        .query("pg", &format!("select id, note from {s}.t order by id"))
        .unwrap();
    assert_eq!(answer["rows"], json!([["1", "a"], ["2", null]]));
    assert_eq!(answer["truncated"], false);
    let tables = server
        .tool("list_tables", json!({"connection": "pg", "schema": s}))
        .unwrap();
    assert_eq!(tables["tables"][0]["name"], "t");
    let described = server
        .tool(
            "describe_table",
            json!({"connection": "pg", "schema": s, "table": "t"}),
        )
        .unwrap();
    assert_eq!(described["columns"][0]["primary_key"], true);
    for (schema, table) in [(s.as_str(), "t\"; drop table t; --"), ("x'; select 1", "t")] {
        let refused = server.tool(
            "describe_table",
            json!({"connection": "pg", "schema": schema, "table": table}),
        );
        assert!(refused.is_err());
    }

    let writes = [
        format!("commit; delete from {s}.t"),
        format!("commit;\ndelete from {s}.t"),
        format!("select 1; delete from {s}.t"),
        format!("select 1 /* */; delete from {s}.t"),
        format!("select 1 --\r; delete from {s}.t"),
        format!("select {s}.w()"),
        format!("with a as (delete from {s}.t returning *) select * from a"),
        format!("with a as (insert into {s}.t values (4) returning *) select * from a"),
        format!("select * into {s}.u from {s}.t"),
        format!("delete from {s}.t"),
        format!("explain analyze delete from {s}.t"),
        format!("do $$ begin delete from {s}.t; end $$"),
        "copy (select 1) to program 'true'".to_string(),
        "select pg_terminate_backend(0)".to_string(),
        "select query_to_xml('select 1', true, true, '')".to_string(),
        "set default_transaction_read_only = off".to_string(),
        "select '\\', e'a'\n'\\'', '\\', pg_switch_wal() --'".to_string(),
        "select '\\', e'a'\n'\\'', '\\', pg_create_restore_point('raica_mcp') --'".to_string(),
    ];
    let state = format!(
        "select concat((select count(*) from {s}.t), '/', (select count(*) from pg_tables where schemaname = '{s}'))"
    );
    refuses_all(&mut server, "pg", &writes, || {
        assert_eq!(owner.value(&state), "2/1")
    });

    let history = config.history();
    assert_eq!(history.len(), writes.len() + 1);
    assert!(history.iter().all(|entry| entry.from_ai));
    assert!(history.iter().all(|entry| entry.connection == profile.id));
    assert_eq!(history[0].error, None);
    assert!(history[1..].iter().all(|entry| entry.error.is_some()));
    assert_eq!(history[1].statement, writes[0]);

    drop(server);
    owner.run(&format!("drop schema {s} cascade"));
}

#[test]
fn mysql_answers_reads_and_refuses_every_write() {
    let config = Config::new();
    let database = format!("mcp_{}", ConnectionId::new().0.simple());
    let owner = Owner::connect(&open_profile("my", Engine::Mysql, "raica"));
    for statement in [
        format!("create database {database}"),
        format!("create table {database}.t (id int primary key, note text) engine = innodb"),
        format!("create table {database}.m (id int primary key) engine = myisam"),
        format!("insert into {database}.t values (1, 'a'), (2, null)"),
        format!(
            "create function {database}.w() returns int deterministic modifies sql data begin insert into {database}.m values (3); return 1; end"
        ),
        format!(
            "create procedure {database}.p() begin commit; set session transaction read write; delete from {database}.t; end"
        ),
    ] {
        owner.run(&statement);
    }
    let profile = open_profile("my", Engine::Mysql, &database);
    config.save(&[&profile], PASSWORD);
    let mut server = Server::start(&config);

    let answer = server
        .query("my", "select id, note from t order by id")
        .unwrap();
    assert_eq!(answer["rows"], json!([["1", "a"], ["2", null]]));
    assert_eq!(server.query("my", "show tables").unwrap()["row_count"], 2);
    let tables = server
        .tool("list_tables", json!({"connection": "my"}))
        .unwrap();
    assert_eq!(tables["schema"], database);
    let described = server
        .tool("describe_table", json!({"connection": "my", "table": "t"}))
        .unwrap();
    assert_eq!(described["columns"][1]["name"], "note");

    let writes: Vec<String> = [
        "commit; delete from t",
        "select 1; delete from t",
        "select 1 /*! ; delete from t */",
        "select 1 /*!50000 ; delete from t */",
        "select 1 /*!99999 ; delete from t */",
        "select 1 /*M! ; delete from t */",
        "select 1 --1; delete from t",
        "/*! delete from t */",
        "/*!99999 select */ delete from t",
        "select w()",
        "with a as (select 1) delete from t",
        "select * into outfile '/var/lib/mysql-files/raica_mcp' from t",
        "select 1 /*!into outfile '/var/lib/mysql-files/raica_mcp' */",
        "select id from t into @x",
        "select * from t for update",
        "select * from t lock in share mode",
        "call p()",
        "set session transaction read write",
        "select load_file('/etc/hostname')",
        "drop table t",
        "delete from t",
        "select 1 --\u{1}'\n into outfile '/var/lib/mysql-files/raica_mcp' -- '",
        "select 1 --\u{a0}a from (select 7 as \u{a0}a) x into outfile '/var/lib/mysql-files/raica_mcp'",
        "select 1 /*!99999 ' */ into outfile '/var/lib/mysql-files/raica_mcp' -- '",
        "select 1 /*!99999 ' */ , get_lock('raica_mcp', 0) -- '",
        "select 1 --\u{1}'\n , get_lock('raica_mcp', 0) -- '",
    ]
    .map(String::from)
    .into();
    let state = format!(
        "select concat((select count(*) from {database}.t), '/', (select count(*) from {database}.m), '/', (select count(*) from information_schema.tables where table_schema = '{database}'))"
    );
    refuses_all(&mut server, "my", &writes, || {
        assert_eq!(owner.value(&state), "2/0/2");
        assert_eq!(
            owner.value("select load_file('/var/lib/mysql-files/raica_mcp') is null"),
            "1"
        );
    });
    assert_eq!(config.history().len(), writes.len() + 2);

    drop(server);
    owner.run(&format!("drop database {database}"));
}

#[test]
fn sqlite_answers_reads_and_refuses_every_write() {
    let config = Config::new();
    let data = config.0.join("data.db");
    fs::File::create(&data).unwrap();
    let profile = open_profile("lite", Engine::Sqlite, &data.display().to_string());
    let owner = Owner::connect(&profile);
    owner.run("create table t (id integer primary key, note text)");
    owner.run("insert into t values (1, 'a'), (2, null)");
    config.save(&[&profile], PASSWORD);
    let mut server = Server::start(&config);

    let listed = server.tool("list_connections", json!({})).unwrap();
    assert_eq!(listed["connections"][0]["database"], "data.db");
    let answer = server.query("lite", "select * from t order by id").unwrap();
    assert_eq!(answer["rows"], json!([["1", "a"], ["2", null]]));
    let limited = server
        .tool(
            "run_query",
            json!({"connection": "lite", "sql": "select * from t", "max_rows": 1}),
        )
        .unwrap();
    assert_eq!(
        (&limited["row_count"], &limited["truncated"]),
        (&json!(1), &json!(true))
    );
    let described = server
        .tool(
            "describe_table",
            json!({"connection": "lite", "table": "t"}),
        )
        .unwrap();
    assert_eq!(described["columns"][0]["name"], "id");

    let other = config.0.join("other.db").display().to_string();
    let writes: Vec<String> = vec![
        "commit; delete from t".into(),
        "select 1; delete from t".into(),
        "select 1 /* */; drop table t".into(),
        "with a as (select 1) delete from t".into(),
        "delete from t".into(),
        format!("attach '{other}' as other"),
        format!("attach database '{other}' as other"),
        format!("vacuum into '{other}'"),
        "pragma query_only = off".into(),
        "pragma user_version = 9".into(),
        "pragma table_info(t)".into(),
        "select load_extension('x')".into(),
        "select 1; pragma query_only = off".into(),
    ];
    refuses_all(&mut server, "lite", &writes, || {
        assert_eq!(owner.value("select count(*) from t"), "2");
        assert_eq!(owner.value("pragma user_version"), "0");
        assert!(!config.0.join("other.db").exists());
    });
}

#[test]
fn nothing_is_returned_when_history_cannot_be_written() {
    let config = Config::new();
    let data = config.0.join("data.db");
    fs::File::create(&data).unwrap();
    let profile = open_profile("lite", Engine::Sqlite, &data.display().to_string());
    config.save(&[&profile], PASSWORD);
    fs::create_dir(config.0.join("history.jsonl")).unwrap();
    let mut server = Server::start(&config);
    let refused = server.query("lite", "select 'row data'").unwrap_err();
    assert!(refused.contains("History"), "{refused}");
    assert!(!refused.contains("row data"), "{refused}");
}

#[test]
fn large_answers_do_not_grow_the_server() {
    let config = Config::new();
    let data = config.0.join("data.db");
    fs::File::create(&data).unwrap();
    let cases = [
        (
            open_profile("pg", Engine::Postgres, "raica"),
            "select repeat('x', 20000000) from generate_series(1, 100)".to_string(),
        ),
        (
            open_profile("my", Engine::Mysql, "raica"),
            "with recursive n(i) as (select 1 union all select i + 1 from n where i < 100) \
             select repeat('x', 16000000) from n"
                .to_string(),
        ),
        (
            open_profile("lite", Engine::Sqlite, &data.display().to_string()),
            format!(
                "select {}",
                ["printf('%.*c', 900000000, 'x')"; 4].join(", ")
            ),
        ),
        (
            open_profile("lite", Engine::Sqlite, &data.display().to_string()),
            format!("select {}", ["zeroblob(900000000)"; 4].join(", ")),
        ),
        (
            open_profile("lite", Engine::Sqlite, &data.display().to_string()),
            format!(
                "with v(x) as materialized (select printf('%.*c', 15000000, 'x')) select {} from v",
                ["x"; 100].join(", ")
            ),
        ),
        (
            open_profile("lite", Engine::Sqlite, &data.display().to_string()),
            "with recursive n(i) as (select 1 union all select i + 1 from n) \
             select count(*) from (select printf('%.*c', 100000, 'x') || i from n order by 1 desc)"
                .to_string(),
        ),
    ];
    for (profile, statement) in cases {
        config.save(&[&profile], PASSWORD);
        let mut server = Server::start(&config);
        let answer = server.query(&profile.name, &statement);
        if let Ok(answer) = &answer {
            assert_eq!(answer["truncated"], true, "{statement}");
        }
        let peak = server.peak_memory_mb();
        assert!(peak < 400, "{peak} MB for {statement}");
    }
}

#[test]
fn a_statement_that_cannot_be_interrupted_does_not_outlive_the_time_limit() {
    let config = Config::new();
    let data = config.0.join("data.db");
    fs::File::create(&data).unwrap();
    let profile = open_profile("lite", Engine::Sqlite, &data.display().to_string());
    config.save(&[&profile], PASSWORD);
    let mut server = Server::start(&config);
    let statement =
        "select instr(printf('%.*c', 8000000, 'a'), printf('%.*c', 4000000, 'a') || 'b')";
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": "run_query", "arguments": {"connection": "lite", "sql": statement}},
    });
    let started = std::time::Instant::now();
    server.send(&request.to_string());
    let mut line = String::new();
    server.output.read_line(&mut line).unwrap();
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
    assert!(line.contains("time limit"), "{line}");
    let history = config.history();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].statement, statement);
    assert!(history[0].error.is_some());
    server.input = None;
    server.child.wait().unwrap();
    std::mem::forget(server);
}

#[test]
fn a_line_too_long_or_not_text_is_refused_and_the_server_goes_on() {
    let config = Config::new();
    let mut server = Server::start(&config);
    let input = server.input.as_mut().unwrap();
    input.write_all(b"\xff\xfe not text\n").unwrap();
    input.flush().unwrap();
    assert_eq!(server.receive()["error"]["code"], -32700);
    let input = server.input.as_mut().unwrap();
    let chunk = vec![b'['; 1024 * 1024];
    for _ in 0..600 {
        input.write_all(&chunk).unwrap();
    }
    input.write_all(b"\n").unwrap();
    input.flush().unwrap();
    assert_eq!(server.receive()["error"]["code"], -32700);
    assert!(server.peak_memory_mb() < 200, "{}", server.peak_memory_mb());
    assert_eq!(server.request("ping", json!({}))["result"], json!({}));
}

#[test]
fn looking_at_a_sqlite_file_does_not_rewrite_it() {
    let config = Config::new();
    let live = config.0.join("live.db");
    fs::File::create(&live).unwrap();
    let writer = Owner::connect(&open_profile(
        "live",
        Engine::Sqlite,
        &live.display().to_string(),
    ));
    writer.value("pragma journal_mode = wal");
    writer.run("create table t (id integer primary key)");
    writer.run("insert into t values (1)");
    let left = config.0.join("left.db");
    let left_wal = config.0.join("left.db-wal");
    fs::copy(&live, &left).unwrap();
    fs::copy(config.0.join("live.db-wal"), &left_wal).unwrap();
    let before = (fs::read(&left).unwrap(), fs::read(&left_wal).unwrap());
    let profile = open_profile("left", Engine::Sqlite, &left.display().to_string());
    config.save(&[&profile], PASSWORD);
    let mut server = Server::start(&config);
    server
        .tool("list_tables", json!({"connection": "left"}))
        .unwrap();
    server
        .tool(
            "describe_table",
            json!({"connection": "left", "table": "t"}),
        )
        .unwrap();
    server.query("left", "select * from t").unwrap();
    drop(server);
    let after = (
        fs::read(&left).unwrap(),
        fs::read(&left_wal).unwrap_or_default(),
    );
    assert!(before == after, "the database or its WAL was rewritten");
}
