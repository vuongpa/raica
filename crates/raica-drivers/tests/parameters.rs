mod support;

use std::{collections::HashMap, fs, path::PathBuf, sync::Arc};

use raica_domain::{
    ConnectionId, ConnectionProfile, Engine, Outcome, Session,
    sql::Dialect,
    sql::{ParameterValue, Risk, bind, risk_of},
};
use support::*;

const ENGINES: [Engine; 3] = [Engine::Postgres, Engine::Mysql, Engine::Sqlite];

const PASSWORD: Option<&str> = Some("raica");

const HOSTILE: &[&str] = &[
    "",
    "'",
    "''",
    "\"",
    "`",
    "\\",
    "\\\\",
    "\\'",
    "a\\",
    "é\\",
    "ạ\\",
    "ạ\\' or 1=1 -- ",
    "'; drop table raica_sentinel; --",
    "\\'; drop table raica_sentinel; --",
    "\\\\'; drop table raica_sentinel; #",
    "*/ drop table raica_sentinel; /*",
    "$$",
    "$$; drop table raica_sentinel; $$",
    "$a$ $$ $",
    "a\0b",
    "\0",
    "\0'; drop table raica_sentinel; --",
    "😀",
    "😀'😀\\😀",
    "\u{bf}'",
    "\u{bf}\\'",
    "line\nbreak\r\n\ttab",
    "a\n\nb",
    "\u{1a}",
    "%_ ? :v ::text",
    "--",
    "#",
    "/*",
    "E'x'",
    "U&'x'",
    "NULL",
];

const ALPHABET: &[char] = &[
    '\'', '\\', '"', '$', '`', ';', '-', '/', '*', '#', ' ', '\n', '\r', '\0', '\u{1a}', 'a', 'é',
    'ạ', '😀', '%', '_', '(', ')', ':', 'E', 'N', 'U', '&', '{', '\u{85}', '\u{2028}',
];

fn fuzzed(count: usize) -> Vec<String> {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move |bound: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % bound as u64) as usize
    };
    (0..count)
        .map(|_| {
            (0..next(12))
                .map(|_| ALPHABET[next(ALPHABET.len())])
                .collect()
        })
        .collect()
}

struct Server {
    engine: Engine,
    session: Arc<dyn Session>,
    file: Option<PathBuf>,
}

impl Server {
    fn new(engine: Engine) -> Self {
        let mut file = None;
        let profile = match engine.dialect() {
            Dialect::Sqlite => {
                let path = std::env::temp_dir().join(format!("raica-{}.db", ConnectionId::new().0));
                fs::File::create(&path).unwrap();
                file = Some(path.clone());
                ConnectionProfile {
                    engine,
                    database: path.display().to_string(),
                    ..Default::default()
                }
            }
            _ => ConnectionProfile {
                engine,
                host: "127.0.0.1".into(),
                port: Some(if engine == Engine::Postgres {
                    55433
                } else {
                    53306
                }),
                user: if engine == Engine::Postgres {
                    "postgres"
                } else {
                    "root"
                }
                .into(),
                database: "raica".into(),
                ..Default::default()
            },
        };
        let password = file.is_none().then_some("raica").and(PASSWORD);
        Self {
            engine,
            session: connect(&profile, password).unwrap(),
            file,
        }
    }

    fn bound(&self, statement: &str, value: &str) -> String {
        let values = HashMap::from([("v".to_string(), ParameterValue::Text(value.into()))]);
        bind(statement, self.engine.dialect(), &values)
            .unwrap_or_else(|refusal| panic!("{:?} {value:?}: {refusal}", self.engine))
    }

    fn holds(&self, value: &str) -> bool {
        self.engine != Engine::Postgres || !value.contains('\0')
    }

    fn comes_back(&self, value: &str) {
        let statement = self.bound("select :v as v, 7 as tail", value);
        assert_eq!(
            risk_of(&statement, self.engine.dialect()),
            Risk::Read,
            "{:?} {statement:?}",
            self.engine
        );
        let result = rows(&self.session, &statement);
        assert_eq!(result.rows.len(), 1, "{:?} {statement:?}", self.engine);
        assert_eq!(result.columns.len(), 2, "{:?} {statement:?}", self.engine);
        assert_eq!(
            texts(&result, 0),
            [value],
            "{:?} {statement:?}",
            self.engine
        );
        assert_eq!(texts(&result, 1), ["7"]);
    }

    fn comes_back_as_bytes(&self, value: &str) {
        let function = match self.engine.dialect() {
            Dialect::Postgres => "encode(convert_to(:v, 'UTF8'), 'hex')",
            Dialect::Mysql => "lower(hex(:v))",
            Dialect::Sqlite => "lower(hex(:v))",
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
        };
        let statement = self.bound(&format!("select {function}"), value);
        let hex: String = value.bytes().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(
            texts(&rows(&self.session, &statement), 0),
            [hex],
            "{:?} {statement:?}",
            self.engine
        );
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(file) = &self.file {
            let _ = fs::remove_file(file);
        }
    }
}

fn every_value_stays_in_its_literal(engine: Engine) {
    let server = Server::new(engine);
    let sentinel = format!("it_{}", ConnectionId::new().0.simple());
    exec(
        &server.session,
        &format!("create table {sentinel} (name text)"),
    );
    let fuzz = fuzzed(600);
    let values: Vec<&str> = HOSTILE
        .iter()
        .copied()
        .chain(fuzz.iter().map(String::as_str))
        .filter(|value| server.holds(value))
        .collect();
    for value in &values {
        let value = value.replace("raica_sentinel", &sentinel);
        server.comes_back(&value);
    }
    let left = rows(&server.session, &format!("select count(*) from {sentinel}"));
    assert_eq!(texts(&left, 0), ["0"]);
    exec(&server.session, &format!("drop table {sentinel}"));
}

#[test]
fn postgres_values_never_leave_their_literal() {
    every_value_stays_in_its_literal(Engine::Postgres);
}

#[test]
fn mysql_values_never_leave_their_literal() {
    every_value_stays_in_its_literal(Engine::Mysql);
}

#[test]
fn sqlite_values_never_leave_their_literal() {
    every_value_stays_in_its_literal(Engine::Sqlite);
}

#[test]
fn a_session_that_reads_quotes_differently_changes_nothing() {
    for (engine, settings) in [
        (
            Engine::Postgres,
            vec![
                "set standard_conforming_strings = off",
                "set escape_string_warning = off",
            ],
        ),
        (
            Engine::Mysql,
            vec!["set session sql_mode = 'NO_BACKSLASH_ESCAPES'"],
        ),
        (
            Engine::Mysql,
            vec!["set session sql_mode = 'ANSI_QUOTES,PIPES_AS_CONCAT'"],
        ),
        (Engine::Mysql, vec!["set names latin1"]),
        (Engine::Mysql, vec!["set names gbk"]),
        (Engine::Mysql, vec!["set names sjis"]),
        (Engine::Mysql, vec!["set names big5"]),
        (Engine::Postgres, vec!["set client_encoding = 'LATIN1'"]),
    ] {
        let server = Server::new(engine);
        for setting in &settings {
            exec(&server.session, setting);
        }
        let converts = settings[0].contains("names") || settings[0].contains("client_encoding");
        let fuzz = fuzzed(300);
        for value in HOSTILE
            .iter()
            .copied()
            .chain(fuzz.iter().map(String::as_str))
        {
            if !server.holds(value) {
                continue;
            }
            let survives_conversion =
                !converts || value.is_ascii() || value.contains(['\\', '\0', '\u{1a}']);
            match engine.dialect() {
                Dialect::Mysql if survives_conversion => server.comes_back_as_bytes(value),
                Dialect::Postgres if !converts => server.comes_back(value),
                _ => {
                    let statement = server.bound("select :v as v, 7 as tail", value);
                    match block_on(server.session.execute(None, &statement, 10)) {
                        Ok(execution) => {
                            let Outcome::Rows(result) = execution.outcome else {
                                panic!("{statement:?}");
                            };
                            assert_eq!(result.rows.len(), 1, "{statement:?}");
                            assert_eq!(result.columns.len(), 2, "{statement:?}");
                        }
                        Err(error) => {
                            let said = error.to_string();
                            assert!(
                                said.contains("encoding") || said.contains("character"),
                                "{statement:?}: {said}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_hostile_value_selects_only_its_own_row() {
    for engine in ENGINES {
        let server = Server::new(engine);
        let table = format!("it_{}", ConnectionId::new().0.simple());
        exec(
            &server.session,
            &format!("create table {table} (id int, name varchar(100))"),
        );
        let hostile = "x\\' or 1=1; drop table t; --";
        let insert = |id: u32, value: &str| {
            let statement = server.bound(&format!("insert into {table} values ({id}, :v)"), value);
            assert_eq!(exec(&server.session, &statement), Outcome::Affected(1));
        };
        insert(1, hostile);
        insert(2, "plain");
        let found = server.bound(&format!("select id from {table} where name = :v"), hostile);
        assert_eq!(texts(&rows(&server.session, &found), 0), ["1"], "{found}");
        let removed = server.bound(&format!("delete from {table} where name = :v"), hostile);
        assert_eq!(exec(&server.session, &removed), Outcome::Affected(1));
        exec(&server.session, &format!("drop table {table}"));
    }
}
