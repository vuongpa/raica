use super::{
    calls::{advances_mysql_sequence, calls_any},
    effect::{Effect, effect_of, read_as},
    hazard::Reader,
    lex::{Kind, readings, tokens},
    risk::{Risk, risk_as},
    split::statements,
    wrapped::{Shell, unwrap},
};
use crate::{Engine, TableRef};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Safety {
    Read,
    Reversible,
    Irreversible,
    Control,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Direct,
    SafeRun,
    Irreversible,
    Mixed,
    Control,
}

const POSTGRES_OUTSIDE_TRANSACTIONS: [&str; 6] = [
    "VACUUM",
    "REINDEX",
    "CLUSTER",
    "CHECKPOINT",
    "DISCARD",
    "LOAD",
];

const POSTGRES_LASTING_FUNCTIONS: [&str; 9] = [
    "NEXTVAL",
    "SETVAL",
    "PG_TERMINATE_BACKEND",
    "PG_CANCEL_BACKEND",
    "PG_RELOAD_CONF",
    "PG_ROTATE_LOGFILE",
    "PG_DROP_REPLICATION_SLOT",
    "LO_EXPORT",
    "DBLINK_EXEC",
];

const MAY_ONLY_CALL: [&str; 6] = ["SELECT", "VALUES", "WITH", "TABLE", "EXPLAIN", "DECLARE"];

const MYSQL_REVERSIBLE: [&str; 8] = [
    "INSERT", "UPDATE", "DELETE", "REPLACE", "WITH", "SELECT", "DO", "EXPLAIN",
];

fn words(statement: &str, engine: Engine) -> Vec<String> {
    tokens(statement, engine)
        .into_iter()
        .filter(|token| token.kind == Kind::Word)
        .map(|token| statement[token.range].to_ascii_uppercase())
        .collect()
}

pub fn safety_of(statement: &str, engine: Engine) -> Safety {
    let sent = statements(statement, engine).len();
    readings(statement, engine)
        .iter()
        .map(|reading| {
            let found = statements(reading, engine);
            let uncountable = engine == Engine::Mysql && found.len() > sent;
            let worst = found
                .into_iter()
                .map(|range| safety_as(&reading[range], engine))
                .max()
                .unwrap_or(Safety::Read);
            match worst {
                Safety::Reversible if uncountable => Safety::Irreversible,
                worst => worst,
            }
        })
        .max()
        .unwrap_or(Safety::Read)
}

fn safety_as(statement: &str, engine: Engine) -> Safety {
    let looked_through = match engine {
        Engine::Mysql => Some(Shell::SetStatement),
        Engine::Postgres => Some(Shell::Explain),
        Engine::Sqlite => None,
    };
    let wrapped = unwrap(statement, engine);
    let skipped: Vec<&str> = wrapped
        .shells
        .iter()
        .take_while(|(shell, _)| Some(*shell) == looked_through)
        .map(|(_, prefix)| *prefix)
        .collect();
    let start = skipped.iter().map(|prefix| prefix.len()).sum::<usize>();
    let writes_around = looked_through == Some(Shell::SetStatement)
        && skipped
            .iter()
            .any(|prefix| risk_as(prefix, engine) != Risk::Read);
    match bare_safety(&statement[start..], engine) {
        Safety::Read | Safety::Reversible if writes_around => Safety::Irreversible,
        safety => safety,
    }
}

fn bare_safety(statement: &str, engine: Engine) -> Safety {
    let words = words(statement, engine);
    let head = words.first().map(String::as_str).unwrap_or_default();
    let has = |wanted: &str| words.iter().any(|word| word == wanted);
    let controls = matches!(head, "SAVEPOINT" | "RELEASE" | "XA")
        || (head == "ROLLBACK" && has("TO"))
        || (head == "SET" && engine == Engine::Mysql && has("AUTOCOMMIT"));
    if controls {
        return Safety::Control;
    }
    match read_as(statement, engine) {
        Effect::Begin | Effect::Commit | Effect::Chain => Safety::Control,
        Effect::Read | Effect::Rollback => Safety::Read,
        Effect::Write | Effect::ImplicitCommit if reversible(statement, &words, engine) => {
            Safety::Reversible
        }
        Effect::Write | Effect::ImplicitCommit => Safety::Irreversible,
    }
}

fn reversible(statement: &str, words: &[String], engine: Engine) -> bool {
    let word = |index: usize| words.get(index).map(String::as_str).unwrap_or_default();
    let has = |wanted: &str| words.iter().any(|word| word == wanted);
    let head = word(0);
    match engine {
        Engine::Sqlite => !matches!(head, "PRAGMA" | "VACUUM" | "ATTACH" | "DETACH"),
        Engine::Postgres => {
            let server_wide = match head {
                "ALTER" => matches!(word(1), "SYSTEM" | "SUBSCRIPTION"),
                "CREATE" | "DROP" => {
                    matches!(word(1), "DATABASE" | "TABLESPACE" | "SUBSCRIPTION")
                }
                "COMMIT" | "ROLLBACK" => word(1) == "PREPARED",
                "COPY" => {
                    has("TO")
                        || words
                            .windows(2)
                            .any(|pair| pair[0] == "FROM" && pair[1] == "PROGRAM")
                }
                "SET" | "RESET" => word(1) == "CLUSTER",
                _ => false,
            };
            let lasting_call = MAY_ONLY_CALL.contains(&head)
                && !changes_data(words)
                && calls_any(statement, engine, &POSTGRES_LASTING_FUNCTIONS);
            !(POSTGRES_OUTSIDE_TRANSACTIONS.contains(&head)
                || server_wide
                || lasting_call
                || has("CONCURRENTLY"))
        }
        Engine::Mysql => {
            let loads_rows = head == "LOAD" && matches!(word(1), "DATA" | "XML");
            let only_advances = (MAY_ONLY_CALL.contains(&head) || head == "DO")
                && !changes_data(words)
                && advances_mysql_sequence(statement, engine);
            (MYSQL_REVERSIBLE.contains(&head) || loads_rows)
                && !only_advances
                && !has("OUTFILE")
                && !has("DUMPFILE")
        }
    }
}

fn changes_data(words: &[String]) -> bool {
    words
        .iter()
        .enumerate()
        .any(|(index, word)| match word.as_str() {
            "INSERT" | "DELETE" | "INTO" | "MERGE" | "CREATE" => true,
            "UPDATE" => !matches!(
                index.checked_sub(1).map(|before| words[before].as_str()),
                Some("FOR" | "KEY")
            ),
            _ => false,
        })
}

pub fn route<'a>(scripts: impl IntoIterator<Item = &'a str>, engine: Engine) -> Route {
    let mut found = Vec::new();
    let mut rolls_back = false;
    for script in scripts {
        for range in statements(script, engine) {
            let statement = &script[range];
            rolls_back |= effect_of(statement, engine) == Effect::Rollback;
            found.push(safety_of(statement, engine));
        }
    }
    let has = |safety| found.contains(&safety);
    let writes = has(Safety::Reversible) || has(Safety::Irreversible);
    if has(Safety::Control) || (rolls_back && writes) {
        Route::Control
    } else {
        match (has(Safety::Reversible), has(Safety::Irreversible)) {
            (true, true) => Route::Mixed,
            (true, false) => Route::SafeRun,
            (false, true) => Route::Irreversible,
            (false, false) => Route::Direct,
        }
    }
}

pub fn write_targets(statement: &str, engine: Engine) -> Vec<TableRef> {
    let mut targets = Vec::new();
    for reading in readings(statement, engine) {
        for range in statements(&reading, engine) {
            for target in targets_of(&reading[range], engine) {
                if !targets.contains(&target) {
                    targets.push(target);
                }
            }
        }
    }
    targets
}

fn targets_of(statement: &str, engine: Engine) -> Vec<TableRef> {
    let mut depth = 0usize;
    let terms: Vec<(String, usize)> = tokens(statement, engine)
        .into_iter()
        .map(|token| {
            if token.kind == Kind::Symbol(')') {
                depth = depth.saturating_sub(1);
            }
            let term = (statement[token.range].to_ascii_uppercase(), depth);
            if token.kind == Kind::Symbol('(') {
                depth += 1;
            }
            term
        })
        .collect();
    let top = |from: usize, wanted: &[&str]| {
        (from..terms.len())
            .find(|&index| terms[index].1 == 0 && wanted.contains(&terms[index].0.as_str()))
    };
    let Some(head) = top(0, &["INSERT", "REPLACE", "UPDATE", "DELETE", "LOAD"]) else {
        return Vec::new();
    };
    let mut reader = Reader::new(statement, engine);
    let mut named = |index: usize| {
        reader.seek(index);
        for modifier in [
            "LOW_PRIORITY",
            "DELAYED",
            "HIGH_PRIORITY",
            "QUICK",
            "IGNORE",
            "INTO",
            "ONLY",
        ] {
            reader.skip(modifier);
        }
        let name = reader.name()?;
        Some(match name.split_once('.') {
            Some((schema, table)) => TableRef {
                schema: schema.into(),
                name: table.into(),
            },
            None => TableRef {
                schema: String::new(),
                name: name.clone(),
            },
        })
    };
    let listed = |start: usize, stops: &[&str]| {
        let end = top(start, stops).unwrap_or(terms.len());
        std::iter::once(start)
            .chain((start..end).filter_map(|index| {
                let (term, level) = &terms[index];
                (*level == 0 && matches!(term.as_str(), "JOIN" | "STRAIGHT_JOIN" | ","))
                    .then_some(index + 1)
            }))
            .collect::<Vec<_>>()
    };
    let starts = match terms[head].0.as_str() {
        "UPDATE" => {
            let mut first = head + 1;
            while terms
                .get(first)
                .is_some_and(|(term, _)| matches!(term.as_str(), "LOW_PRIORITY" | "IGNORE"))
            {
                first += 1;
            }
            listed(first, &["SET"])
        }
        "DELETE" => match top(head, &["USING"]).or_else(|| top(head, &["FROM"])) {
            Some(from) => listed(from + 1, &["WHERE", "ORDER", "LIMIT"]),
            None => Vec::new(),
        },
        "LOAD" => top(head, &["TABLE"]).map(|at| at + 1).into_iter().collect(),
        _ => vec![head + 1],
    };
    starts.into_iter().filter_map(&mut named).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(engine: Engine, safety: Safety, statements: &[&str]) {
        for statement in statements {
            assert_eq!(safety_of(statement, engine), safety, "{statement}");
        }
    }

    #[test]
    fn a_lasting_function_is_seen_however_its_name_is_written() {
        check(
            Engine::Postgres,
            Safety::Irreversible,
            &[
                r#"select "nextval"('s')"#,
                r#"select pg_catalog."setval"('s', 1)"#,
                r#"select "pg_terminate_backend"(1)"#,
                r#"select U&"n\0065xtval"('s')"#,
            ],
        );
        check(
            Engine::Postgres,
            Safety::Reversible,
            &[
                r#"select "set_config"('a', 'b', false)"#,
                r#"select "lo_unlink"(1)"#,
            ],
        );
    }

    #[test]
    fn separates_what_a_rollback_can_undo_from_what_it_cannot() {
        use Safety::{Control, Irreversible, Read, Reversible};
        check(
            Engine::Postgres,
            Reversible,
            &[
                "update t set a = 1",
                "delete from t where id = 1",
                "drop table t",
                "truncate t",
                "alter table t add column b int",
                "create index i on t (a)",
                "with a as (delete from t returning nextval('s')) select * from a",
                "insert into t values (nextval('s'))",
                "select set_config('a.b', 'c', false)",
                "copy t from '/tmp/in.csv'",
                "call p()",
            ],
        );
        check(
            Engine::Postgres,
            Irreversible,
            &[
                "vacuum t",
                "create database d",
                "create index concurrently i on t (a)",
                "alter system set work_mem = '1MB'",
                "copy t to '/tmp/out.csv'",
                "select pg_terminate_backend(1)",
                "select setval('s', 1)",
            ],
        );
        check(
            Engine::Mysql,
            Reversible,
            &[
                "insert into t values (1)",
                "update t set a = 1",
                "with a as (select 1) delete from t",
                "replace into t values (1)",
                "load data infile 'x' into table t",
            ],
        );
        check(
            Engine::Mysql,
            Irreversible,
            &[
                "drop table t",
                "truncate t",
                "alter table t add column b int",
                "create temporary table x (id int)",
                "call p()",
                "set global max_connections = 1",
                "select * from t into outfile '/tmp/x'",
            ],
        );
        check(
            Engine::Sqlite,
            Reversible,
            &["drop table t", "update t set a = 1"],
        );
        check(
            Engine::Sqlite,
            Irreversible,
            &["vacuum", "pragma journal_mode = wal", "attach 'x.db' as x"],
        );
        check(
            Engine::Postgres,
            Control,
            &[
                "begin",
                "commit",
                "savepoint a",
                "release a",
                "rollback to a",
            ],
        );
        check(
            Engine::Mysql,
            Control,
            &["set autocommit = 1", "start transaction", "xa start 'x'"],
        );
        check(Engine::Postgres, Read, &["select 1", "rollback", "show x"]);
    }

    #[test]
    fn a_statement_that_only_advances_a_sequence_offers_no_rollback() {
        check(
            Engine::Postgres,
            Safety::Irreversible,
            &[
                "with a as (select nextval('s')) select * from a",
                "explain analyze select setval('s', 1)",
                "select nextval('s') from t for update",
                "select nextval('s') from t for no key update",
            ],
        );
        check(
            Engine::Postgres,
            Safety::Reversible,
            &[
                "with a as (select nextval('s')) insert into t select * from a",
                "with a as (select nextval('s')) update t set b = 1",
                "explain analyze delete from t where id = nextval('s')",
                "explain analyze create table u as select nextval('s')",
            ],
        );
        check(
            Engine::Mysql,
            Safety::Irreversible,
            &[
                "select nextval(s)",
                "select setval(s, 10)",
                "select next value for s",
                "select /*M! next value for s */ 1",
                "with a as (select nextval(s)) select * from a",
                "do nextval(s)",
                "set @a = nextval(s)",
                "set @a = next value for s",
            ],
        );
        check(
            Engine::Mysql,
            Safety::Reversible,
            &[
                "insert into t values (next value for s)",
                "update t set a = nextval(s) where id = 1",
                "do sleep(1)",
            ],
        );
        check(
            Engine::Mysql,
            Safety::Read,
            &[
                "select previous value for s",
                "select lastval(s)",
                "select next, value from t",
                "select 'next value for s'",
            ],
        );
    }

    #[test]
    fn a_wrapper_does_not_change_what_a_rollback_can_undo() {
        use Safety::{Control, Irreversible, Read, Reversible};
        check(
            Engine::Mysql,
            Reversible,
            &[
                "set statement max_statement_time = 1 for delete from t",
                "set statement max_statement_time = 1 for insert into t values (1)",
            ],
        );
        check(
            Engine::Mysql,
            Irreversible,
            &[
                "set statement max_statement_time = 1 for drop table t",
                "set statement max_statement_time = 1 for set global a = 1",
                "set statement max_statement_time = nextval(s) for delete from t",
                "analyze delete from t",
                "desc analyze delete from t",
                "trace delete from t",
                "set config tikv a.b = 1",
                "set binding disabled for select 1",
                "set default role all to u",
            ],
        );
        check(
            Engine::Mysql,
            Control,
            &[
                "set statement max_statement_time = 1 for commit",
                "begin not atomic delete from t",
            ],
        );
        check(
            Engine::Mysql,
            Read,
            &["set statement max_statement_time = 1 for select 1"],
        );
        check(
            Engine::Postgres,
            Irreversible,
            &[
                "set cluster setting a.b = 1",
                "reset cluster setting a.b",
                "explain analyze set cluster setting a.b = 1",
                "explain analyze vacuum t",
            ],
        );
        check(
            Engine::Postgres,
            Reversible,
            &[
                "explain analyze upsert into t values (1)",
                "select * from [delete from t returning a]",
            ],
        );
    }

    #[test]
    fn a_script_takes_one_route() {
        let route = |script| route([script], Engine::Mysql);
        assert_eq!(route("select 1; show tables"), Route::Direct);
        assert_eq!(route("select 1; delete from t"), Route::SafeRun);
        assert_eq!(route("truncate t; drop table u"), Route::Irreversible);
        assert_eq!(route("delete from t; truncate u"), Route::Mixed);
        assert_eq!(route("begin; delete from t"), Route::Control);
        assert_eq!(route("delete from t; rollback"), Route::Control);
        assert_eq!(route("rollback; truncate t"), Route::Control);
        assert_eq!(route("select 1; rollback"), Route::Direct);
    }

    #[test]
    fn names_the_tables_a_mysql_write_goes_to() {
        let targets = |statement| {
            write_targets(statement, Engine::Mysql)
                .into_iter()
                .map(|table| match table.schema.as_str() {
                    "" => table.name,
                    schema => format!("{schema}.{}", table.name),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            targets("insert ignore into `shop`.t (a) values (1)"),
            ["shop.t"]
        );
        assert_eq!(targets("replace t set a = 1"), ["t"]);
        assert_eq!(
            targets("update low_priority a, b set a.x = b.x"),
            ["a", "b"]
        );
        assert_eq!(
            targets("update a as x join b on x.id = b.id set x.n = (select 1 from c)"),
            ["a", "b"]
        );
        assert_eq!(
            targets("delete from t where id in (select id from u)"),
            ["t"]
        );
        assert_eq!(
            targets("delete x from a x left join b on 1 where 1"),
            ["a", "b"]
        );
        assert_eq!(targets("delete from x using a x, b where 1"), ["a", "b"]);
        assert_eq!(
            targets("with c as (select id from u) delete from t where id in (select id from c)"),
            ["t"]
        );
        assert_eq!(targets("select 1"), Vec::<String>::new());
    }
}
