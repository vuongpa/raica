use thiserror::Error;

use super::{
    lex::{Kind, readings, tokens},
    risk::{Risk, risk_of},
};
use crate::Engine;

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum Blocked {
    #[error("Send exactly one statement")]
    NotOneStatement,
    #[error("Only SELECT, WITH, VALUES, TABLE, SHOW, EXPLAIN and DESCRIBE statements are accepted")]
    NotAQuery,
    #[error("Raica classifies this statement as one that writes")]
    NotARead,
    #[error("Row locks (FOR UPDATE, FOR SHARE, LOCK IN SHARE MODE) are not accepted")]
    TakesLocks,
    #[error("{0} can act outside a read-only transaction and is not accepted")]
    ReachesOutside(String),
}

pub fn assistant_gate(statement: &str, engine: Engine) -> Result<(), Blocked> {
    if !one_statement(statement, engine) {
        return Err(Blocked::NotOneStatement);
    }
    if !opens_as_query(statement, engine) {
        return Err(Blocked::NotAQuery);
    }
    if !reads_only(statement, engine) {
        return Err(Blocked::NotARead);
    }
    if takes_row_locks(statement, engine) {
        return Err(Blocked::TakesLocks);
    }
    match reaching_call(statement, engine) {
        Some(name) => Err(Blocked::ReachesOutside(name)),
        None => Ok(()),
    }
}

const QUERY_WORDS: [&str; 8] = [
    "SELECT", "WITH", "VALUES", "TABLE", "SHOW", "EXPLAIN", "DESCRIBE", "DESC",
];

pub fn one_statement(statement: &str, engine: Engine) -> bool {
    !tokens(statement, engine).is_empty()
        && readings(statement, engine).iter().all(|reading| {
            tokens(reading, engine)
                .into_iter()
                .skip_while(|token| token.kind != Kind::Semicolon)
                .all(|token| token.kind == Kind::Semicolon)
        })
}

pub fn opens_as_query(statement: &str, engine: Engine) -> bool {
    readings(statement, engine).iter().all(|reading| {
        let first = tokens(reading, engine)
            .into_iter()
            .find(|token| token.kind != Kind::Symbol('('));
        first.is_none_or(|token| {
            let word = &reading[token.range];
            QUERY_WORDS
                .iter()
                .any(|query| word.eq_ignore_ascii_case(query))
        })
    })
}

pub fn reads_only(statement: &str, engine: Engine) -> bool {
    risk_of(statement, engine) == Risk::Read
}

pub fn takes_row_locks(statement: &str, engine: Engine) -> bool {
    readings(statement, engine).iter().any(|reading| {
        let words: Vec<String> = tokens(reading, engine)
            .into_iter()
            .map(|token| reading[token.range].to_ascii_uppercase())
            .collect();
        words.windows(2).any(|pair| {
            matches!(
                (pair[0].as_str(), pair[1].as_str()),
                ("FOR", "UPDATE" | "SHARE" | "NO" | "KEY") | ("LOCK", "IN")
            )
        })
    })
}

struct Reach {
    names: &'static [&'static str],
    prefixes: &'static [&'static str],
}

fn outside_reach(engine: Engine) -> Reach {
    match engine {
        Engine::Postgres => Reach {
            names: &[
                "NEXTVAL",
                "SETVAL",
                "SET_CONFIG",
                "PG_RELOAD_CONF",
                "PG_ROTATE_LOGFILE",
                "PG_PROMOTE",
                "PG_NOTIFY",
                "PG_READ_FILE",
                "PG_READ_BINARY_FILE",
                "PG_STAT_FILE",
                "PG_SWITCH_WAL",
                "PG_CREATE_RESTORE_POINT",
                "PG_LOG_BACKEND_MEMORY_CONTEXTS",
                "PG_LOG_STANDBY_SNAPSHOT",
                "TS_STAT",
                "TS_REWRITE",
                "CONNECTBY",
                "XPATH_TABLE",
            ],
            prefixes: &[
                "DBLINK",
                "LO_",
                "HTTP_",
                "CROSSTAB",
                "QUERY_TO_XML",
                "CURSOR_TO_XML",
                "PG_ADVISORY_",
                "PG_TRY_ADVISORY_",
                "PG_BACKGROUND_",
                "PG_BACKUP_",
                "PG_START_BACKUP",
                "PG_STOP_BACKUP",
                "PG_CANCEL_",
                "PG_TERMINATE_",
                "PG_CLEAR_",
                "PG_COPY_",
                "PG_CREATE_",
                "PG_DROP_",
                "PG_FILE_",
                "PG_IMPORT_",
                "PG_LOGICAL_",
                "PG_LS_",
                "PG_REPLICATION_",
                "PG_RESTORE_",
                "PG_SET_",
                "PG_SLOT_",
                "PG_STAT_RESET",
                "PG_STAT_STATEMENTS_RESET",
                "PG_SYNC_REPLICATION",
                "PG_WAL_REPLAY_",
            ],
        },
        Engine::Mysql => Reach {
            names: &[
                "GET_LOCK",
                "LOAD_FILE",
                "NEXTVAL",
                "RELEASE_ALL_LOCKS",
                "RELEASE_LOCK",
                "SETVAL",
                "SYS_EVAL",
                "SYS_EXEC",
            ],
            prefixes: &[],
        },
        Engine::Sqlite => Reach {
            names: &[
                "EDIT",
                "FTS3_TOKENIZER",
                "LOAD_EXTENSION",
                "READFILE",
                "WRITEFILE",
            ],
            prefixes: &[],
        },
    }
}

fn bare_name(written: &str) -> String {
    written
        .trim_matches(['"', '\'', '`', '[', ']'])
        .to_ascii_uppercase()
}

pub fn reaching_call(statement: &str, engine: Engine) -> Option<String> {
    let reach = outside_reach(engine);
    readings(statement, engine).iter().find_map(|reading| {
        let written: Vec<(Kind, &str)> = tokens(reading, engine)
            .into_iter()
            .map(|token| (token.kind, &reading[token.range]))
            .collect();
        let escaped = written.windows(3).find(|three| {
            engine == Engine::Postgres
                && three[0].1.eq_ignore_ascii_case("U")
                && three[1].0 == Kind::Symbol('&')
                && three[2].1.starts_with('"')
        });
        if let Some(three) = escaped {
            return Some(format!("U&{}", three[2].1));
        }
        let sequence = written.windows(3).any(|three| {
            three[0].1.eq_ignore_ascii_case("NEXT")
                && three[1].1.eq_ignore_ascii_case("VALUE")
                && three[2].1.eq_ignore_ascii_case("FOR")
        });
        if sequence {
            return Some("NEXT VALUE FOR".to_string());
        }
        let file = written.iter().find(|(kind, word)| {
            engine == Engine::Mysql
                && *kind == Kind::Word
                && ["OUTFILE", "DUMPFILE"]
                    .iter()
                    .any(|writes| word.eq_ignore_ascii_case(writes))
        });
        if let Some((_, word)) = file {
            return Some(format!("INTO {}", word.to_ascii_uppercase()));
        }
        written.windows(2).find_map(|pair| {
            let called =
                matches!(pair[0].0, Kind::Word | Kind::Quoted) && pair[1].0 == Kind::Symbol('(');
            let name = bare_name(pair[0].1);
            let listed = reach.names.contains(&name.as_str())
                || reach.prefixes.iter().any(|prefix| name.starts_with(prefix));
            (called && listed).then(|| name.to_ascii_lowercase())
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(engine: Engine, check: impl Fn(&str, Engine) -> bool, statements: &[&str]) {
        for statement in statements {
            assert!(!check(statement, engine), "{engine:?}: {statement}");
        }
    }

    #[test]
    fn ordinary_reads_pass_on_every_engine() {
        for engine in Engine::ALL {
            for statement in [
                "select * from t",
                "select 1;",
                "  -- why\nselect 'a; delete from t' /* ; drop table t */",
                "(select 1) union (select 2)",
                "with a as (select 1) select * from a",
                "select substring('abc' from 1 for 2), replace('a', 'a', 'b')",
                "select count(*), max(id) from t where name = 'for update'",
                "explain select * from t",
            ] {
                assert_eq!(
                    assistant_gate(statement, engine),
                    Ok(()),
                    "{engine:?}: {statement}"
                );
            }
        }
        assert_eq!(assistant_gate("show tables", Engine::Mysql), Ok(()));
        assert_eq!(assistant_gate("describe t", Engine::Mysql), Ok(()));
        assert_eq!(assistant_gate("table t", Engine::Postgres), Ok(()));
    }

    #[test]
    fn a_second_statement_is_refused_wherever_it_hides() {
        for engine in Engine::ALL {
            refused(
                engine,
                one_statement,
                &[
                    "select 1; select 2",
                    "commit; delete from t",
                    "select 1;\n\ndelete from t",
                    "select 1 /* */; drop table t",
                    "rollback; insert into t values (1);",
                    "",
                    "  -- nothing",
                ],
            );
        }
        refused(
            Engine::Mysql,
            one_statement,
            &[
                "select 1 /*! ; delete from t */",
                "select 1 /*!50000 ; delete from t */",
                "select 1 /*!99999 ; delete from t */",
                "select 1 /*M! ; delete from t */",
                "/*M!100100 select 1; delete from t */ select 2",
                "select 1 --1; delete from t",
                r"select 'a\'; delete from t; -- '",
            ],
        );
        refused(
            Engine::Postgres,
            one_statement,
            &[
                r"select 'a\' ; '; delete from t; --'",
                "select 1 --\r; delete from t",
            ],
        );
    }

    #[test]
    fn only_query_statements_open_the_door() {
        for engine in Engine::ALL {
            refused(
                engine,
                opens_as_query,
                &[
                    "commit",
                    "begin",
                    "rollback",
                    "start transaction read write",
                    "set transaction read write",
                    "call p()",
                    "do $$ begin end $$",
                    "use other",
                    "pragma query_only = off",
                    "pragma table_info(t)",
                    "attach 'x.db' as x",
                    "prepare s from 'delete from t'",
                    "execute s",
                    "declare c cursor for select 1",
                    "listen x",
                    "kill 1",
                    "flush privileges",
                    "copy t to '/tmp/x'",
                    "vacuum into '/tmp/x'",
                    "delete from t",
                ],
            );
        }
        refused(
            Engine::Mysql,
            opens_as_query,
            &[
                "/*!99999 select 1 */ delete from t",
                "/*! set */ global x = 1",
            ],
        );
    }

    #[test]
    fn the_classifier_refuses_every_way_to_write_from_a_query() {
        refused(
            Engine::Postgres,
            reads_only,
            &[
                "with a as (delete from t returning *) select * from a",
                "with a as (update t set x = 1 returning *) select * from a",
                "with a as (insert into t values (1) returning *) select * from a",
                "with a as materialized (delete from t returning *) select * from a",
                "with a as (select 1) delete from t",
                "select * into u from t",
                "select nextval('s')",
                "select set_config('transaction_read_only', 'off', true)",
                "explain analyze delete from t",
                "explain (analyze) insert into t values (1)",
                "explain analyze create table u as select 1",
            ],
        );
        refused(
            Engine::Mysql,
            reads_only,
            &[
                "select 1 into outfile '/tmp/x'",
                "select 1 /*!into outfile '/tmp/x' */",
                "select 1 /*!99999 into dumpfile '/tmp/x' */",
                "select id from t into @x",
                "with a as (select 1) update t set x = 1",
            ],
        );
    }

    #[test]
    fn row_locks_are_refused() {
        refused(
            Engine::Mysql,
            |statement, engine| !takes_row_locks(statement, engine),
            &[
                "select * from t for update",
                "select * from t for share",
                "select * from t lock in share mode",
                "select * from t /*! for update */",
            ],
        );
        refused(
            Engine::Postgres,
            |statement, engine| !takes_row_locks(statement, engine),
            &[
                "select * from t for no key update",
                "select * from t for key share",
            ],
        );
    }

    #[test]
    fn functions_that_outlive_a_rollback_are_refused_however_they_are_written() {
        let reaches = |statement: &str, engine| reaching_call(statement, engine).is_none();
        refused(
            Engine::Postgres,
            reaches,
            &[
                "select pg_terminate_backend(1)",
                "select pg_cancel_backend(pid) from pg_stat_activity",
                "select pg_catalog.\"pg_terminate_backend\"(1)",
                "select \"pg_terminate_backend\" /* x */ (1)",
                "select U&\"pg\\005fterminate_backend\"(1)",
                "select pg_create_physical_replication_slot('s')",
                "select pg_logical_emit_message(false, 'a', 'b')",
                "select * from dblink('dbname=x', 'delete from t returning 1') as d(x int)",
                "select dblink_exec('dbname=x', 'delete from t')",
                "select query_to_xml('select pg_terminate_backend(1)', true, true, '')",
                "select * from ts_stat('select pg_terminate_backend(1)')",
                "select lo_export(1, '/tmp/x')",
                "select pg_read_file('secrets.json')",
                "select pg_reload_conf()",
                "select pg_stat_reset()",
                "select pg_advisory_lock(1)",
                "select http_post('http://example.invalid', 'x', 'y')",
            ],
        );
        refused(
            Engine::Mysql,
            reaches,
            &[
                "select load_file('/etc/passwd')",
                "select `load_file`('/etc/passwd')",
                "select /*! load_file */ ('/etc/passwd')",
                "select get_lock('a', 10)",
                "select nextval(s)",
                "select next value for s",
                "select 1 into outfile '/tmp/x'",
                "select 1 /*!50000 into dumpfile '/tmp/x' */",
            ],
        );
        refused(
            Engine::Sqlite,
            reaches,
            &[
                "select load_extension('x')",
                "select [load_extension]('x')",
                "select writefile('x', 'y')",
            ],
        );
        for statement in [
            "select lower(name), log(2), loads from t",
            "select nextval, dblink from t",
            "select 'pg_terminate_backend(1)'",
        ] {
            assert_eq!(
                reaching_call(statement, Engine::Postgres),
                None,
                "{statement}"
            );
        }
    }
}
