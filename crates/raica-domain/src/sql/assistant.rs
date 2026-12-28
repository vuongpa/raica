use thiserror::Error;

use super::{
    calls::{called_names, calls_into, escaped_names, oracle_reaches_outside, takes_next_value},
    lex::{Kind, readings, tokens},
    risk::{Risk, risk_of},
};
use crate::Dialect;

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
    #[error("MySQL executable comments (/*!, /*M! and /*T!) are not accepted, even inside text")]
    ExecutableComment,
}

pub fn assistant_gate(statement: &str, dialect: Dialect) -> Result<(), Blocked> {
    match dialect {
        Dialect::Mongo => return mongo_gate(statement),
        Dialect::Redis => return redis_gate(statement),
        _ => {}
    }
    if dialect.rules().version_comments && has_executable_comment(statement) {
        return Err(Blocked::ExecutableComment);
    }
    if !one_statement(statement, dialect) {
        return Err(Blocked::NotOneStatement);
    }
    if !opens_as_query(statement, dialect) {
        return Err(Blocked::NotAQuery);
    }
    if !reads_only(statement, dialect) {
        return Err(Blocked::NotARead);
    }
    if takes_row_locks(statement, dialect) {
        return Err(Blocked::TakesLocks);
    }
    match reaching_call(statement, dialect) {
        Some(name) => Err(Blocked::ReachesOutside(name)),
        None => Ok(()),
    }
}

fn mongo_gate(statement: &str) -> Result<(), Blocked> {
    if super::mongo::mongo_reads(statement) {
        return Ok(());
    }
    if !super::mongo::mongo_one_statement(statement) {
        return Err(Blocked::NotOneStatement);
    }
    if risk_of(statement, Dialect::Mongo) == Risk::Read {
        Err(Blocked::NotAQuery)
    } else {
        Err(Blocked::NotARead)
    }
}

fn redis_gate(statement: &str) -> Result<(), Blocked> {
    if super::redis::parse_line(statement).is_none() {
        return Err(Blocked::NotOneStatement);
    }
    if super::redis::redis_reads(statement) {
        return Ok(());
    }
    if risk_of(statement, Dialect::Redis) == Risk::Read {
        Err(Blocked::NotAQuery)
    } else {
        Err(Blocked::NotARead)
    }
}

const QUERY_WORDS: [&str; 8] = [
    "SELECT", "WITH", "VALUES", "TABLE", "SHOW", "EXPLAIN", "DESCRIBE", "DESC",
];

fn has_executable_comment(statement: &str) -> bool {
    ["/*!", "/*M!", "/*T!"]
        .iter()
        .any(|opener| statement.contains(opener))
}

pub fn switches_database(statement: &str, dialect: Dialect) -> bool {
    match dialect {
        Dialect::Mongo => return false,
        Dialect::Redis => return super::redis::redis_switches_database(statement),
        Dialect::Oracle => return false,
        _ => {}
    }
    if has_executable_comment(statement) {
        return false;
    }
    let found = tokens(statement, dialect);
    let [first, name, rest @ ..] = found.as_slice() else {
        return false;
    };
    let named = name.kind == Kind::Word || statement[name.range.clone()].starts_with('`');
    statement[first.range.clone()].eq_ignore_ascii_case("use")
        && named
        && rest.iter().all(|token| token.kind == Kind::Semicolon)
}

pub fn one_statement(statement: &str, dialect: Dialect) -> bool {
    match dialect {
        Dialect::Mongo => return super::mongo::mongo_one_statement(statement),
        Dialect::Redis => return super::redis::parse_line(statement).is_some(),
        _ => {}
    }
    !tokens(statement, dialect).is_empty()
        && readings(statement, dialect).iter().all(|reading| {
            tokens(reading, dialect)
                .into_iter()
                .skip_while(|token| token.kind != Kind::Semicolon)
                .all(|token| token.kind == Kind::Semicolon)
        })
}

pub fn opens_as_query(statement: &str, dialect: Dialect) -> bool {
    match dialect {
        Dialect::Mongo => return super::mongo::mongo_reads(statement),
        Dialect::Redis => return super::redis::redis_reads(statement),
        _ => {}
    }
    readings(statement, dialect).iter().all(|reading| {
        let tokens = tokens(reading, dialect);
        if dialect == Dialect::Oracle {
            return tokens.first().is_some_and(|token| {
                token.kind == Kind::Word
                    && (reading[token.range.clone()].eq_ignore_ascii_case("select")
                        || reading[token.range.clone()].eq_ignore_ascii_case("with"))
            });
        }
        let first = tokens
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

pub fn reads_only(statement: &str, dialect: Dialect) -> bool {
    match dialect {
        Dialect::Mongo => return super::mongo::mongo_reads(statement),
        Dialect::Redis => return super::redis::redis_reads(statement),
        _ => {}
    }
    risk_of(statement, dialect) == Risk::Read
}

pub fn takes_row_locks(statement: &str, dialect: Dialect) -> bool {
    if matches!(dialect, Dialect::Mongo | Dialect::Redis) {
        return false;
    }
    readings(statement, dialect).iter().any(|reading| {
        let words: Vec<String> = tokens(reading, dialect)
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

fn outside_reach(dialect: Dialect) -> Reach {
    match dialect {
        Dialect::Postgres => Reach {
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
                "BRIN_DESUMMARIZE_RANGE",
                "BRIN_SUMMARIZE_NEW_VALUES",
                "BRIN_SUMMARIZE_RANGE",
                "GIN_CLEAN_PENDING_LIST",
                "HEAP_FORCE_FREEZE",
                "HEAP_FORCE_KILL",
                "HTTP",
                "LOWRITE",
                "PG_LOGFILE_ROTATE",
                "PG_NEXTOID",
                "PG_STOP_MAKING_PINNED_OBJECTS",
                "PG_TRUNCATE_VISIBILITY_MAP",
            ],
            prefixes: &[
                "AUTOPREWARM_",
                "BINARY_UPGRADE_",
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
                "PG_BUFFERCACHE_EVICT",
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
        Dialect::Mysql => Reach {
            names: &[
                "GET_LOCK",
                "LOAD_FILE",
                "LOAD_REWRITE_RULES",
                "MYSQL_FIREWALL_FLUSH_STATUS",
                "NEXTVAL",
                "RELEASE_ALL_LOCKS",
                "RELEASE_LOCK",
                "SET_FIREWALL_GROUP_MODE",
                "SET_FIREWALL_MODE",
                "SETVAL",
                "SYS_BINEVAL",
                "SYS_EVAL",
                "SYS_EXEC",
                "SYS_GET",
                "SYS_SET",
            ],
            prefixes: &[
                "ASYNCHRONOUS_CONNECTION_FAILOVER_",
                "AUDIT_LOG_",
                "FIREWALL_GROUP_",
                "GROUP_REPLICATION_",
                "HTTP_",
                "KEYRING_",
                "SERVICE_GET_",
                "SERVICE_RELEASE_",
                "SPIDER_",
                "VERSION_TOKENS_",
            ],
        },
        Dialect::Sqlite => Reach {
            names: &[
                "EDIT",
                "FTS3_TOKENIZER",
                "LOAD_EXTENSION",
                "READFILE",
                "WRITEFILE",
            ],
            prefixes: &[],
        },
        Dialect::Oracle => Reach {
            names: &["NEXTVAL", "CURRVAL"],
            prefixes: &["DBMS_", "UTL_"],
        },
        Dialect::Mongo | Dialect::Redis => Reach {
            names: &[],
            prefixes: &[],
        },
    }
}

fn file_clause(statement: &str, dialect: Dialect) -> Option<&'static str> {
    if !dialect.rules().writes_files {
        return None;
    }
    let lowered = statement.to_ascii_lowercase();
    [("outfile", "INTO OUTFILE"), ("dumpfile", "INTO DUMPFILE")]
        .into_iter()
        .find_map(|(word, clause)| lowered.contains(word).then_some(clause))
}

pub fn reaching_call(statement: &str, dialect: Dialect) -> Option<String> {
    if matches!(dialect, Dialect::Mongo | Dialect::Redis) {
        return None;
    }
    if let Some(clause) = file_clause(statement, dialect) {
        return Some(clause.to_string());
    }
    if dialect == Dialect::Oracle
        && let Some(found) = oracle_reaches_outside(statement, dialect)
    {
        return Some(found);
    }
    let reach = outside_reach(dialect);
    readings(statement, dialect).iter().find_map(|reading| {
        if let Some(escaped) = escaped_names(reading, dialect).first() {
            return Some(format!("U&{}", escaped.written));
        }
        if dialect == Dialect::Postgres && calls_into(reading, dialect, "crdb_internal") {
            return Some("crdb_internal".to_string());
        }
        if takes_next_value(reading, dialect) {
            return Some("NEXT VALUE FOR".to_string());
        }
        called_names(reading, dialect)
            .into_iter()
            .find(|name| {
                reach.names.contains(&name.as_str())
                    || reach.prefixes.iter().any(|prefix| name.starts_with(prefix))
            })
            .map(|name| name.to_ascii_lowercase())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(dialect: Dialect, check: impl Fn(&str, Dialect) -> bool, statements: &[&str]) {
        for statement in statements {
            assert!(!check(statement, dialect), "{dialect:?}: {statement}");
        }
    }

    #[test]
    fn ordinary_reads_pass_on_every_engine() {
        for dialect in [
            Dialect::Postgres,
            Dialect::Mysql,
            Dialect::Sqlite,
            Dialect::Oracle,
        ] {
            for statement in [
                "select * from t",
                "select 1;",
                "  -- why\nselect 'a; delete from t' /* ; drop table t */",
                "with a as (select 1) select * from a",
                "select substring('abc' from 1 for 2), replace('a', 'a', 'b')",
                "select count(*), max(id) from t where name = 'for update'",
            ] {
                assert_eq!(
                    assistant_gate(statement, dialect),
                    Ok(()),
                    "{dialect:?}: {statement}"
                );
            }
        }
        for dialect in [Dialect::Postgres, Dialect::Mysql, Dialect::Sqlite] {
            assert_eq!(
                assistant_gate("(select 1) union (select 2)", dialect),
                Ok(()),
                "{dialect:?}"
            );
            assert_eq!(
                assistant_gate("explain select * from t", dialect),
                Ok(()),
                "{dialect:?}"
            );
        }
        assert_eq!(assistant_gate("show tables", Dialect::Mysql), Ok(()));
        assert_eq!(assistant_gate("describe t", Dialect::Mysql), Ok(()));
        assert_eq!(assistant_gate("table t", Dialect::Postgres), Ok(()));
    }

    #[test]
    fn a_second_statement_is_refused_wherever_it_hides() {
        for dialect in [
            Dialect::Postgres,
            Dialect::Mysql,
            Dialect::Sqlite,
            Dialect::Oracle,
        ] {
            refused(
                dialect,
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
            Dialect::Mysql,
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
            Dialect::Postgres,
            one_statement,
            &[
                r"select 'a\' ; '; delete from t; --'",
                "select 1 --\r; delete from t",
            ],
        );
    }

    #[test]
    fn only_query_statements_open_the_door() {
        for dialect in Dialect::ALL {
            refused(
                dialect,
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
            Dialect::Mysql,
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
            Dialect::Postgres,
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
            Dialect::Mysql,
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
            Dialect::Mysql,
            |statement, dialect| !takes_row_locks(statement, dialect),
            &[
                "select * from t for update",
                "select * from t for share",
                "select * from t lock in share mode",
                "select * from t /*! for update */",
            ],
        );
        refused(
            Dialect::Postgres,
            |statement, dialect| !takes_row_locks(statement, dialect),
            &[
                "select * from t for no key update",
                "select * from t for key share",
            ],
        );
    }

    #[test]
    fn functions_that_outlive_a_rollback_are_refused_however_they_are_written() {
        let reaches = |statement: &str, dialect| reaching_call(statement, dialect).is_none();
        refused(
            Dialect::Postgres,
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
            Dialect::Mysql,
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
            Dialect::Sqlite,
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
                reaching_call(statement, Dialect::Postgres),
                None,
                "{statement}"
            );
        }
    }

    fn blocked(dialect: Dialect, statements: &[&str]) {
        for statement in statements {
            assert!(
                assistant_gate(statement, dialect).is_err(),
                "{dialect:?}: {statement:?}"
            );
        }
    }

    #[test]
    fn a_comment_the_server_does_not_see_hides_nothing() {
        blocked(
            Dialect::Mysql,
            &[
                "select 1 --\u{1}'\n , get_lock('a', 0) -- '",
                "select 1 --\u{7f}'\n , load_file('/etc/passwd') -- '",
                "select 1 --\u{a0}a from (select 7 as \u{a0}a) t into outfile '/tmp/x'",
                "select 1 --\u{3000}a , get_lock('a', 0) from (select 7 as \u{3000}a) t",
            ],
        );
    }

    #[test]
    fn a_skipped_version_comment_ends_where_the_server_ends_it() {
        blocked(
            Dialect::Mysql,
            &[
                "select 1 /*!99999 ' */ , get_lock('a', 0) -- '",
                "select 1 /*!99999 /* */ ' */ , get_lock('a', 0) -- '",
                "select 1 /*!99999 ` */ , load_file('/etc/passwd') -- `",
                "select 1 /*!99999 \" */ into outfile '/tmp/x' -- \"",
                "select 1 /*!99999 -- */ , get_lock('a', 0)",
                "select 1 /*!99999 # */ , get_lock('a', 0)",
                "select 1 /*!80000 + 1 /*!99999 ' */ */ , get_lock('a', 0) -- '",
            ],
        );
    }

    #[test]
    fn a_postgres_escape_string_continued_on_the_next_line_hides_nothing() {
        blocked(
            Dialect::Postgres,
            &[
                "select '\\', e'a'\n'\\'', '\\', pg_switch_wal() --'",
                "select '\\', E'a' -- note\n  '\\'', '\\', pg_switch_wal() --'",
                "select '\\', e'a'\r'b'\n'\\'', '\\', pg_switch_wal() --'",
            ],
        );
    }

    #[test]
    fn functions_that_change_the_server_behind_a_rollback_are_refused() {
        for name in [
            "brin_desummarize_range",
            "brin_summarize_new_values",
            "brin_summarize_range",
            "gin_clean_pending_list",
            "lowrite",
            "heap_force_kill",
            "heap_force_freeze",
            "pg_truncate_visibility_map",
            "pg_buffercache_evict",
            "autoprewarm_dump_now",
            "pg_logfile_rotate",
            "pg_nextoid",
            "pg_stop_making_pinned_objects",
            "http",
        ] {
            blocked(Dialect::Postgres, &[&format!("select {name}('x')")]);
        }
        for name in [
            "keyring_key_remove",
            "group_replication_set_as_primary",
            "asynchronous_connection_failover_add_source",
            "version_tokens_set",
            "service_get_write_locks",
            "service_release_locks",
            "audit_log_filter_remove_user",
            "set_firewall_mode",
            "load_rewrite_rules",
            "spider_direct_sql",
            "sys_set",
            "sys_bineval",
            "http_post",
        ] {
            blocked(Dialect::Mysql, &[&format!("select {name}('x')")]);
        }
    }

    #[test]
    fn a_statement_built_to_make_the_check_slow_is_answered_at_once() {
        let many_versions: String = (0..9000).map(|n| format!("/*!{n:05} */")).collect();
        let many_gates = "/*!1 */".repeat(14_000);
        let backslashes = format!("select {}", "'\\\\', ".repeat(16_000));
        let brackets = "(delete ".repeat(12_000);
        for dialect in Dialect::ALL {
            for statement in [
                format!("select 1 {many_versions}"),
                format!("select 1 {many_gates}"),
                backslashes.clone(),
                format!("with a as {brackets}"),
            ] {
                let started = std::time::Instant::now();
                let _ = assistant_gate(&statement, dialect);
                assert!(
                    started.elapsed() < std::time::Duration::from_secs(30),
                    "{dialect:?}: {:?} for {}",
                    started.elapsed(),
                    &statement[..40]
                );
            }
        }
    }

    #[test]
    fn oracle_read_only_text_check_accepts_one_select_or_with_only() {
        for statement in [
            "select * from dual",
            "select 1;",
            "select q'[; delete from t]' from dual",
            "select N'x' from dual",
            "select /* drop table t */ 1 from dual -- ; delete from t",
            "with a as (select 1 from dual) select * from a",
            "select v from t where x = :bind",
            "select count(*), max(id) from t",
        ] {
            assert_eq!(
                assistant_gate(statement, Dialect::Oracle),
                Ok(()),
                "{statement}"
            );
        }
        blocked(
            Dialect::Oracle,
            &[
                "insert into t values (1)",
                "update t set a = 1 where id = 1",
                "delete from t where id = 1",
                "merge into t using u on (t.id = u.id) when matched then update set t.a = 1",
                "select * from t for update",
                "select * from t for update of a nowait",
                "select seq.nextval from dual",
                "select seq.currval from dual",
                "select nextval from t",
                "select * from t@dblink",
                "select 1 into x from dual",
                "execute immediate 'select 1 from dual'",
                "call p",
                "begin delete from t; end;",
                "declare v number; begin null; end;",
                "create or replace package p is procedure q; end;",
                "create or replace procedure p is begin delete from t; end;",
                "select dbms_output.put_line('x') from dual",
                "select sys.dbms_lock.sleep(1) from dual",
                "select utl_http.request('http://x') from dual",
                "select \"DBMS_OUTPUT\".put_line('x') from dual",
                "pragma autonomous_transaction",
                "commit",
                "rollback",
                "savepoint a",
                "alter session set nls_date_format = 'YYYY'",
                "create table t (id number)",
                "drop table t",
                "truncate table t",
                "grant select on t to u",
                "revoke select on t from u",
                "lock table t in exclusive mode",
                "analyze table t compute statistics",
                "audit select on t",
                "flashback table t to before drop",
                "purge recyclebin",
                "rename t to u",
                "comment on table t is 'x'",
                "set transaction read only",
                "explain plan for select 1 from dual",
                "with function f return number is begin return 1; end; select f from dual",
                "values (1)",
                "table t",
                "show tables",
                "describe t",
                "(select 1 from dual) union (select 2 from dual)",
                "select 1 from dual; select 2 from dual",
                "select 1 from dual; delete from t",
                "select 'x;' from dual; drop table t",
                "",
                "  -- only a comment",
                "select 1 /* ; delete from t */ from dual; delete from t",
                "select 1 -- ;\ndelete from t",
            ],
        );
    }

    #[test]
    fn oracle_reaches_outside_however_it_is_written() {
        let reaches = |statement: &str| reaching_call(statement, Dialect::Oracle);
        for statement in [
            "select dbms_output.put_line('x') from dual",
            "select \"dbms_output\".put_line('x') from dual",
            "select * from t@dblink",
            "select seq.nextval from dual",
            "select seq.currval from dual",
            "select utl_file.fopen('a', 'b', 'w') from dual",
            "select 1 /* dbms_output.put_line */ from dual@dblink",
        ] {
            assert!(reaches(statement).is_some(), "{statement}");
        }
        for statement in [
            "select lower(name) from t",
            "select 'dbms_output.put_line(x)' from dual",
            "select 1 from dual -- dbms_output.put_line(x)",
        ] {
            assert_eq!(reaches(statement), None, "{statement}");
        }
    }

    #[test]
    fn oracle_never_accepts_a_use_statement_as_a_database_switch() {
        for statement in ["use shop", "use shop;", "USE \"shop\""] {
            assert!(
                !switches_database(statement, Dialect::Oracle),
                "{statement}"
            );
        }
    }

    #[test]
    fn mongo_gate_accepts_only_one_read_shape() {
        for statement in [
            r#"{"collection":"users"}"#,
            r#"{"collection":"users","filter":{"a":1},"projection":{"_id":0},"sort":{"a":1},"limit":10,"skip":2}"#,
            r#"{"collection":"users","pipeline":[{"$match":{"a":1}},{"$project":{"a":1}}]}"#,
            r#"{"collection":"users","pipeline":[{"$facet":{"a":[{"$count":"n"}]}}]}"#,
            r#"{"collection":"users","pipeline":[{"$lookup":{"from":"u","as":"u","pipeline":[{"$match":{"a":1}}]}}]}"#,
        ] {
            assert_eq!(
                assistant_gate(statement, Dialect::Mongo),
                Ok(()),
                "{statement}"
            );
            assert!(opens_as_query(statement, Dialect::Mongo), "{statement}");
            assert!(reads_only(statement, Dialect::Mongo), "{statement}");
        }
        for statement in [
            "",
            "[]",
            r#"[{"collection":"users"}]"#,
            r#"{"collection":"users"} {"collection":"other"}"#,
            r#"{"find":"users","filter":{}}"#,
            r#"{"collection":"users","update":{"$set":{"a":1}}}"#,
            r#"{"collection":"users","delete":{}}"#,
            r#"{"collection":"users","command":"ping"}"#,
            r#"{"collection":"users","pipeline":[{"$out":"x"}]}"#,
            r#"{"collection":"users","pipeline":[{"$merge":{"into":"x"}}]}"#,
            r#"{"collection":"users","filter":{"$where":"true"}}"#,
            r#"{"collection":"users","filter":{"$expr":{"$function":{"body":"x"}}}}"#,
            r#"{"collection":"users","pipeline":[{"$group":{"_id":null,"x":{"$accumulator":{}}}}]}"#,
        ] {
            assert!(
                assistant_gate(statement, Dialect::Mongo).is_err(),
                "{statement}"
            );
        }
        for statement in ["", "use shop", "SELECT 0"] {
            assert!(!switches_database(statement, Dialect::Mongo), "{statement}");
        }
    }

    #[test]
    fn redis_gate_accepts_only_single_allowlisted_reads() {
        for statement in [
            "GET key",
            "  gEt key  ",
            "MGET a b c",
            "HGETALL hash",
            "LRANGE list 0 -1",
            "XREAD COUNT 1 STREAMS stream 0",
            "XINFO STREAM stream",
            "OBJECT ENCODING key",
            "MEMORY USAGE key",
            "BITCOUNT key",
            "GEOPOS key member",
            "TIME",
            "LASTSAVE",
        ] {
            assert_eq!(
                assistant_gate(statement, Dialect::Redis),
                Ok(()),
                "{statement}"
            );
            assert!(opens_as_query(statement, Dialect::Redis), "{statement}");
            assert!(reads_only(statement, Dialect::Redis), "{statement}");
            assert!(one_statement(statement, Dialect::Redis), "{statement}");
        }
        for statement in [
            "SET key value",
            "DEL key",
            "INCR key",
            "EXPIRE key 10",
            "PERSIST key",
            "RENAME a b",
            "MOVE a 1",
            "PING",
            "INFO",
            "COMMAND",
            "CONFIG GET *",
            "CLIENT LIST",
            "ACL LIST",
            "EVAL script 0",
            "FCALL fn 0",
            "SCRIPT FLUSH",
            "FUNCTION LOAD code",
            "MULTI",
            "EXEC",
            "DISCARD",
            "WATCH key",
            "SUBSCRIBE channel",
            "MONITOR",
            "DEBUG SLEEP 1",
            "KEYS *",
            "SORT key",
            "BITOP AND dest a b",
            "MSET a 1 b 2",
            "GETDEL key",
            "GETEX key",
            "FLUSHALL",
            "FLUSHDB",
            "SHUTDOWN",
            "MIGRATE host 6379 key 0 1",
            "RESTORE key 0 data",
            "COPY a b",
            "WAIT 1 1",
            "WAITAOF 1 1 1",
            "XADD stream * a 1",
            "XDEL stream id",
            "XTRIM stream MAXLEN 1",
            "XGROUP CREATE stream group $",
            "PFADD key a",
            "PFMERGE dest a",
            "GEOADD key 1 2 member",
            "SELECT 0",
            "SELECT 1; GET a",
            "GET a; SET b c",
            "GET a\nSET b c",
            "GET a\n",
            "GET a\rSET b c",
            "GET a # comment",
            "GET a -- comment",
        ] {
            assert!(
                assistant_gate(statement, Dialect::Redis).is_err(),
                "{statement:?}"
            );
        }
        assert_eq!(
            assistant_gate("GET a; SET b c", Dialect::Redis),
            Err(Blocked::NotOneStatement)
        );
        assert_eq!(
            assistant_gate("GET a\nSET b c", Dialect::Redis),
            Err(Blocked::NotOneStatement)
        );
        assert_eq!(
            assistant_gate("GET a\n", Dialect::Redis),
            Err(Blocked::NotOneStatement)
        );
        assert_eq!(
            assistant_gate("SET key value", Dialect::Redis),
            Err(Blocked::NotARead)
        );
        assert_eq!(
            assistant_gate("SELECT 0", Dialect::Redis),
            Err(Blocked::NotARead)
        );
    }

    #[test]
    fn redis_switches_database_only_for_one_select() {
        for statement in ["SELECT 0", "select 2", "SELECT 15"] {
            assert!(switches_database(statement, Dialect::Redis), "{statement}");
        }
        for statement in [
            "SELECT",
            "SELECT -1",
            "SELECT 1 2",
            "SELECT x",
            "SELECT \"1\"",
            "SELECT 1;",
            "SELECT 1; GET a",
            "SELECT 1\n",
            "GET key",
            "",
        ] {
            assert!(
                !switches_database(statement, Dialect::Redis),
                "{statement:?}"
            );
        }
    }
}
