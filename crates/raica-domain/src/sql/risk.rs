use super::{
    calls::{
        advances_mysql_sequence, calls_any, calls_into, escaped_names, oracle_package_call,
        oracle_sequence_word, oracle_uses_dblink,
    },
    lex::{Kind, readings, tokens},
    split::statements,
    wrapped::{Shell, unwrap},
};
use crate::Dialect;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk {
    Read,
    Write,
    Destructive,
}

pub fn risk_of(statement: &str, dialect: Dialect) -> Risk {
    match dialect {
        Dialect::Mongo => return mongo_risk(statement),
        Dialect::Redis => return redis_risk(statement),
        _ => {}
    }
    readings(statement, dialect)
        .iter()
        .map(|reading| risk_as(reading, dialect))
        .max()
        .unwrap_or(Risk::Read)
}

pub(super) fn risk_as(reading: &str, dialect: Dialect) -> Risk {
    match dialect {
        Dialect::Mongo => return mongo_risk(reading),
        Dialect::Redis => return redis_risk(reading),
        _ => {}
    }
    statements(reading, dialect)
        .into_iter()
        .map(|range| risk_of_one(&reading[range], dialect))
        .max()
        .unwrap_or(Risk::Read)
}

fn mongo_risk(statement: &str) -> Risk {
    if statement.trim().is_empty() || super::mongo::mongo_reads(statement) {
        return Risk::Read;
    }
    if super::mongo::mongo_destructive(statement) {
        Risk::Destructive
    } else {
        Risk::Write
    }
}

fn redis_risk(script: &str) -> Risk {
    super::redis::redis_statements(script)
        .into_iter()
        .map(|range| redis_line_risk(&script[range]))
        .max()
        .unwrap_or(Risk::Read)
}

fn redis_line_risk(line: &str) -> Risk {
    if super::redis::redis_reads(line) {
        Risk::Read
    } else if super::redis::redis_destructive(line) {
        Risk::Destructive
    } else {
        Risk::Write
    }
}

fn risk_of_one(statement: &str, dialect: Dialect) -> Risk {
    let wrapped = unwrap(statement, dialect);
    wrapped
        .shells
        .iter()
        .map(|(shell, prefix)| match shell {
            Shell::SetStatement => Analysis::new(prefix, dialect).classify(),
            Shell::Block => Risk::Write,
            Shell::Analyze | Shell::Trace | Shell::Explain => Risk::Read,
        })
        .fold(Analysis::new(wrapped.inner, dialect).classify(), Risk::max)
}

const MUTATING_FUNCTIONS: [&str; 14] = [
    "NEXTVAL",
    "SETVAL",
    "SET_CONFIG",
    "PG_TERMINATE_BACKEND",
    "PG_CANCEL_BACKEND",
    "PG_RELOAD_CONF",
    "PG_ROTATE_LOGFILE",
    "PG_DROP_REPLICATION_SLOT",
    "LO_IMPORT",
    "LO_EXPORT",
    "LO_CREATE",
    "LO_UNLINK",
    "DBLINK_EXEC",
    "LOAD_EXTENSION",
];

const READING_PRAGMAS: [&str; 8] = [
    "TABLE_INFO",
    "TABLE_XINFO",
    "INDEX_LIST",
    "INDEX_INFO",
    "INDEX_XINFO",
    "FOREIGN_KEY_LIST",
    "FOREIGN_KEY_CHECK",
    "INTEGRITY_CHECK",
];

const WRITING_PRAGMAS: [&str; 4] = [
    "WAL_CHECKPOINT",
    "OPTIMIZE",
    "INCREMENTAL_VACUUM",
    "SHRINK_MEMORY",
];

struct Term {
    kind: Kind,
    text: String,
    depth: usize,
}

impl Term {
    fn is(&self, word: &str) -> bool {
        self.kind == Kind::Word && self.text == word
    }
}

struct Analysis<'a> {
    statement: &'a str,
    terms: Vec<Term>,
    dialect: Dialect,
}

const ORACLE_WRITE_WORDS: [&str; 34] = [
    "INSERT",
    "UPDATE",
    "DELETE",
    "MERGE",
    "INTO",
    "BEGIN",
    "DECLARE",
    "EXCEPTION",
    "PRAGMA",
    "CALL",
    "EXECUTE",
    "COMMIT",
    "ROLLBACK",
    "SAVEPOINT",
    "ALTER",
    "CREATE",
    "DROP",
    "TRUNCATE",
    "GRANT",
    "REVOKE",
    "LOCK",
    "ANALYZE",
    "AUDIT",
    "FLASHBACK",
    "PURGE",
    "RENAME",
    "COMMENT",
    "PACKAGE",
    "PROCEDURE",
    "FUNCTION",
    "TRIGGER",
    "EXPLAIN",
    "SET",
    "NEXTVAL",
];

impl<'a> Analysis<'a> {
    fn new(statement: &'a str, dialect: Dialect) -> Self {
        let mut depth = 0usize;
        let terms = tokens(statement, dialect)
            .into_iter()
            .map(|token| {
                if matches!(token.kind, Kind::Symbol(')' | ']')) {
                    depth = depth.saturating_sub(1);
                }
                let term = Term {
                    kind: token.kind,
                    text: statement[token.range].to_ascii_uppercase(),
                    depth,
                };
                if matches!(token.kind, Kind::Symbol('(' | '[')) {
                    depth += 1;
                }
                term
            })
            .collect();
        Self {
            statement,
            terms,
            dialect,
        }
    }

    fn classify(&self) -> Risk {
        let Some(head) = self.word_from(0) else {
            return Risk::Read;
        };
        if self.dialect == Dialect::Oracle {
            return match self.terms[head].text.as_str() {
                "SELECT" | "WITH" => self.query(head),
                "DELETE" | "UPDATE" => self.rows_change(head),
                "DROP" | "TRUNCATE" => Risk::Destructive,
                "ALTER" if self.alter_destroys() => Risk::Destructive,
                _ => Risk::Write,
            };
        }
        match self.terms[head].text.as_str() {
            "SELECT" | "VALUES" | "TABLE" | "WITH" | "DECLARE" => self.query(head),
            "SHOW" | "EXPLAIN" | "DESCRIBE" | "DESC" | "USE" | "HELP" | "FETCH" | "CLOSE"
            | "MOVE" | "LISTEN" | "UNLISTEN" | "DEALLOCATE" => Risk::Read,
            "BEGIN" | "COMMIT" | "END" | "ROLLBACK" | "SAVEPOINT" | "RELEASE" | "ABORT" => {
                write_if(self.lifts_read_only() || self.settles_prepared(head))
            }
            "START" => write_if(!self.has("TRANSACTION") || self.lifts_read_only()),
            "SET" => write_if(
                self.lifts_read_only()
                    || !escaped_names(self.statement, self.dialect).is_empty()
                    || advances_mysql_sequence(self.statement, self.dialect)
                    || self.sets_the_server(head)
                    || ["GLOBAL", "PERSIST", "PERSIST_ONLY", "PASSWORD"]
                        .iter()
                        .any(|word| self.has(word)),
            ),
            "RESET" => write_if(
                self.dialect.rules().reset_reaches_server
                    || self.has("ALL")
                    || self.lifts_read_only()
                    || self.sets_the_server(head),
            ),
            "PRAGMA" => self.pragma(),
            "DELETE" | "UPDATE" => self.rows_change(head),
            "DROP" | "TRUNCATE" => Risk::Destructive,
            "BATCH" if self.dialect == Dialect::Mysql => Risk::Destructive,
            "CREATE" if self.replaces_data(head) => Risk::Destructive,
            "ALTER" if self.alter_destroys() => Risk::Destructive,
            _ => Risk::Write,
        }
    }

    fn word_from(&self, from: usize) -> Option<usize> {
        (from..self.terms.len()).find(|&index| self.terms[index].kind == Kind::Word)
    }

    fn has(&self, word: &str) -> bool {
        self.terms.iter().any(|term| term.is(word))
    }

    fn names(&self, variable: &str) -> bool {
        self.terms.iter().any(|term| match term.kind {
            Kind::Quoted => term.text.trim_matches('`') == variable,
            _ => term.is(variable),
        })
    }

    fn sets_the_server(&self, head: usize) -> bool {
        let next = |offset: usize, word: &str| {
            self.terms
                .get(head + offset)
                .is_some_and(|term| term.is(word))
        };
        match self.dialect {
            Dialect::Postgres => next(1, "CLUSTER"),
            Dialect::Mysql => {
                next(1, "CONFIG")
                    || next(1, "BINDING")
                    || (next(1, "DEFAULT") && next(2, "ROLE"))
                    || self.names("TIDB_ENABLE_NOOP_FUNCTIONS")
                    || self.names("TIDB_ENABLE_LEGACY_INSTANCE_SCOPE")
            }
            Dialect::Sqlite | Dialect::Oracle | Dialect::Mongo | Dialect::Redis => false,
        }
    }

    fn replaces_data(&self, head: usize) -> bool {
        let is = |offset: usize, word: &str| {
            self.terms
                .get(head + offset)
                .is_some_and(|term| term.is(word))
        };
        self.dialect == Dialect::Mysql
            && is(1, "OR")
            && is(2, "REPLACE")
            && ["TABLE", "DATABASE", "SCHEMA", "SEQUENCE"]
                .iter()
                .any(|kind| is(3, kind))
    }

    fn settles_prepared(&self, head: usize) -> bool {
        self.terms
            .get(head + 1)
            .is_some_and(|term| term.is("PREPARED"))
    }

    fn lifts_read_only(&self) -> bool {
        self.terms
            .windows(2)
            .any(|pair| pair[0].is("READ") && pair[1].is("WRITE"))
            || self
                .terms
                .iter()
                .any(|term| term.text.contains("READ_ONLY"))
    }

    fn oracle_query_writes(&self) -> bool {
        let package = oracle_package_call(self.statement, self.dialect).is_some();
        self.terms.iter().any(|term| match term.kind {
            Kind::Symbol('@') => true,
            Kind::Word => {
                ORACLE_WRITE_WORDS.contains(&term.text.as_str())
                    || term.text.starts_with("DBMS_")
                    || term.text.starts_with("UTL_")
            }
            Kind::Quoted => {
                let bare = term.text.trim_matches('"');
                bare.starts_with("DBMS_") || bare.starts_with("UTL_")
            }
            _ => false,
        }) || package
            || oracle_uses_dblink(self.statement, self.dialect)
            || oracle_sequence_word(self.statement, self.dialect)
            || self
                .terms
                .iter()
                .any(|term| term.kind == Kind::Word && term.text == "CURRVAL")
    }

    fn query(&self, head: usize) -> Risk {
        if self.dialect == Dialect::Oracle && self.oracle_query_writes() {
            return Risk::Write;
        }
        let called = write_if(
            calls_any(self.statement, self.dialect, &MUTATING_FUNCTIONS)
                || (self.dialect == Dialect::Postgres
                    && calls_into(self.statement, self.dialect, "crdb_internal"))
                || advances_mysql_sequence(self.statement, self.dialect),
        );
        let inside = (head..self.terms.len())
            .map(|index| self.risk_inside_query(index))
            .fold(called, Risk::max);
        if self.terms[head].text == "WITH" {
            inside.max(self.risk_after_recursion(head))
        } else {
            inside
        }
    }

    fn risk_after_recursion(&self, head: usize) -> Risk {
        let clause = (head + 1..self.terms.len()).find(|&index| {
            let term = &self.terms[index];
            (term.is("SEARCH") || term.is("CYCLE"))
                && self.terms[index - 1].kind == Kind::Symbol(')')
        });
        let Some(clause) = clause else {
            return Risk::Read;
        };
        let depth = self.terms[clause].depth;
        (clause..self.terms.len())
            .filter(|&index| self.terms[index].depth == depth && self.starts_rows_change(index))
            .map(|index| self.rows_change(index))
            .max()
            .unwrap_or(Risk::Read)
    }

    fn starts_rows_change(&self, index: usize) -> bool {
        let term = &self.terms[index];
        if term.is("DELETE") {
            self.terms
                .get(index + 1)
                .is_some_and(|next| next.is("FROM"))
        } else {
            term.is("UPDATE") && !matches!(self.terms[index - 1].text.as_str(), "FOR" | "KEY")
        }
    }

    fn risk_inside_query(&self, index: usize) -> Risk {
        let term = &self.terms[index];
        if term.kind != Kind::Word {
            return Risk::Read;
        }
        let follows_bracket = index.checked_sub(1).is_some_and(|previous| {
            matches!(self.terms[previous].kind, Kind::Symbol('(' | ')' | '['))
        });
        let calls = self
            .terms
            .get(index + 1)
            .is_some_and(|next| next.kind == Kind::Symbol('('));
        match term.text.as_str() {
            "DELETE" | "UPDATE" if follows_bracket => self.rows_change(index),
            "INSERT" | "MERGE" if follows_bracket && !calls => Risk::Write,
            "INTO" => Risk::Write,
            _ => Risk::Read,
        }
    }

    fn rows_change(&self, index: usize) -> Risk {
        let depth = self.terms[index].depth;
        let filtered = self.terms[index + 1..]
            .iter()
            .take_while(|term| term.depth >= depth)
            .any(|term| term.depth == depth && term.is("WHERE"));
        if filtered {
            Risk::Write
        } else {
            Risk::Destructive
        }
    }

    fn pragma(&self) -> Risk {
        if self.terms.iter().any(|term| term.kind == Kind::Symbol('=')) {
            return Risk::Write;
        }
        let call = self
            .terms
            .iter()
            .position(|term| term.kind == Kind::Symbol('('));
        let name = self.terms[..call.unwrap_or(self.terms.len())]
            .iter()
            .rev()
            .find(|term| term.kind == Kind::Word)
            .map(|term| term.text.as_str())
            .unwrap_or_default();
        match call {
            Some(_) => write_if(!READING_PRAGMAS.contains(&name) && name != "QUICK_CHECK"),
            None => write_if(WRITING_PRAGMAS.contains(&name)),
        }
    }

    fn alter_destroys(&self) -> bool {
        self.terms.iter().enumerate().any(|(index, term)| {
            (term.is("DROP") || term.is("TRUNCATE"))
                && !self.terms.get(index + 1).is_some_and(|next| {
                    matches!(
                        next.text.as_str(),
                        "NOT" | "DEFAULT" | "EXPRESSION" | "IDENTITY"
                    )
                })
        })
    }
}

fn write_if(condition: bool) -> Risk {
    if condition { Risk::Write } else { Risk::Read }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Rollback, sql::Safety};

    fn safety_of(statement: &str, dialect: Dialect) -> Safety {
        let rollback = match dialect {
            Dialect::Mysql => Rollback::RowWritesOnly,
            Dialect::Postgres
            | Dialect::Sqlite
            | Dialect::Oracle
            | Dialect::Mongo
            | Dialect::Redis => Rollback::AllButListed,
        };
        crate::sql::safety_of(statement, dialect, rollback)
    }

    fn check(risk: Risk, dialect: Dialect, statements: &[&str]) {
        for statement in statements {
            assert_eq!(risk_of(statement, dialect), risk, "{statement}");
        }
    }

    #[test]
    fn reads() {
        check(
            Risk::Read,
            Dialect::Postgres,
            &[
                "select * from t",
                "  -- drop table x\nselect 'delete from t'",
                "(select 1) union (select 2)",
                "with a as (select 1) select * from a",
                "select * from t for update",
                "explain delete from t",
                "explain (analyze false) delete from t",
                "explain analyze select 1",
                "show search_path",
                "set search_path to public",
                "begin",
                "rollback",
                "values (1)",
                "",
            ],
        );
        check(
            Risk::Read,
            Dialect::Sqlite,
            &["pragma table_info(t)", "pragma main.user_version"],
        );
    }

    #[test]
    fn string_functions_named_like_statements_are_reads() {
        check(
            Risk::Read,
            Dialect::Mysql,
            &[
                "select (insert('abc', 1, 1, 'x'))",
                "select replace('a', 'a', 'b')",
            ],
        );
    }

    #[test]
    fn writes() {
        check(
            Risk::Write,
            Dialect::Postgres,
            &[
                "insert into t values (1)",
                "update t set a = 1 where id = 2",
                "delete from t where id = 1",
                "with a as (insert into t values (1) returning *) select * from a",
                "with a as (delete from t where id = 1 returning *) select * from a",
                "with a as (select 1) update t set x = 1 where y",
                "select * into u from t",
                "select nextval('s')",
                "select pg_catalog.set_config('a', 'b', false)",
                "create table t (id int)",
                "alter table t alter column a drop not null",
                "set default_transaction_read_only = off",
                "begin read write",
                "set session characteristics as transaction read write",
                "reset all",
                "explain analyze delete from t where id = 1",
                "grant select on t to u",
                "call p()",
                "do $$ begin end $$",
                "vacuum",
                "select 1; insert into t values (1)",
            ],
        );
        check(
            Risk::Write,
            Dialect::Mysql,
            &[
                "set global max_connections = 1",
                "set @@session.transaction_read_only = 0",
                "replace into t values (1)",
                "start replica",
            ],
        );
        check(
            Risk::Write,
            Dialect::Sqlite,
            &[
                "pragma query_only = off",
                "pragma journal_mode(wal)",
                "attach 'x.db' as x",
                "create trigger t after delete on a begin delete from b; end",
            ],
        );
    }

    #[test]
    fn a_function_that_writes_is_seen_however_its_name_is_written() {
        check(
            Risk::Write,
            Dialect::Postgres,
            &[
                r#"select "nextval"('s')"#,
                r#"select pg_catalog."nextval"('s')"#,
                r#"select "pg_catalog"."setval" /* x */ ('s', 1)"#,
                r#"with a as (select "set_config"('a', 'b', false)) select * from a"#,
                r#"explain analyze select "nextval"('s')"#,
                r#"select U&"n\0065xtval"('s')"#,
                r#"select U&"n!0065xtval" UESCAPE '!' ('s')"#,
            ],
        );
        check(
            Risk::Write,
            Dialect::Mysql,
            &[
                "select `nextval`(s)",
                "select shop.`setval`(s, 1)",
                r#"select "nextval"(s)"#,
            ],
        );
        check(
            Risk::Write,
            Dialect::Sqlite,
            &[
                r#"select "load_extension"('x')"#,
                "select [load_extension]('x')",
                "select `load_extension`('x')",
            ],
        );
        for dialect in [
            Dialect::Postgres,
            Dialect::Mysql,
            Dialect::Sqlite,
            Dialect::Oracle,
        ] {
            check(
                Risk::Read,
                dialect,
                &[
                    r#"select "nextval", 'nextval(' from t"#,
                    r#"select "lower"(a) from "setval""#,
                ],
            );
        }
    }

    #[test]
    fn a_carriage_return_ends_a_postgres_line_comment_only() {
        let statement = "-- note\rdelete from t";
        check(Risk::Destructive, Dialect::Postgres, &[statement]);
        check(Risk::Read, Dialect::Mysql, &[statement]);
        check(Risk::Read, Dialect::Sqlite, &[statement]);
    }

    #[test]
    fn dml_split_into_transactions_of_its_own_is_destructive() {
        check(
            Risk::Destructive,
            Dialect::Mysql,
            &[
                "batch on id limit 1 delete from t where id > 0",
                "BATCH LIMIT 2 update t set v = 0",
                "batch on id limit 1 insert into u select * from t",
            ],
        );
    }

    #[test]
    fn replacing_what_already_holds_rows_is_destructive() {
        check(
            Risk::Destructive,
            Dialect::Mysql,
            &[
                "create or replace table t (id int)",
                "CREATE OR REPLACE DATABASE shop",
                "create or replace schema shop",
                "create or replace sequence numbers",
                "select 1; create or replace table t like u",
            ],
        );
        check(
            Risk::Write,
            Dialect::Mysql,
            &[
                "create or replace view v as select 1",
                "create table t (id int)",
            ],
        );
    }

    #[test]
    fn code_a_mysql_server_may_skip_is_read_both_ways() {
        check(
            Risk::Destructive,
            Dialect::Mysql,
            &[
                "delete from t /*!99999 where id = 1 */",
                "delete from t /*M! where id = 1 */",
                "/*!99999 select */ delete from t",
                "/*!99999 select */ /*!1 delete from t */",
                "/*M! delete from t */",
                "select 1; /*M!100100 delete from t */",
            ],
        );
        check(
            Risk::Read,
            Dialect::Mysql,
            &[
                "/*!40101 set @old = @@sql_mode */",
                "/*M!100616 set @old = @@sql_mode */",
                "select /*!40001 sql_no_cache */ * from t",
                "select '/*!99999 delete from t */'",
            ],
        );
    }

    #[test]
    fn a_comment_only_tidb_runs_is_read_both_ways() {
        check(
            Risk::Destructive,
            Dialect::Mysql,
            &[
                "explain /*T! analyze */ delete from t",
                "desc /*T![clustered_index] analyze */ update t set v = 9",
                "select 1 /*T! ; delete from t */",
                "delete from t /*T! where id = 1 */",
                "delete from t /*T![nope] where id = 1 */",
                "delete from t /*T! */ /*M! where id = 1 */",
                "/*T! drop table t */",
            ],
        );
        check(
            Risk::Read,
            Dialect::Mysql,
            &[
                "select /*T! sql_no_cache */ * from t",
                "select 1 /*T![clustered_index] + 1 */",
                "select '/*T! ; delete from t */'",
            ],
        );
    }

    #[test]
    fn a_write_is_seen_whichever_tidb_features_a_server_knows() {
        check(
            Risk::Destructive,
            Dialect::Mysql,
            &[
                "show tables /*T![nope] ' */ /*T![auto_rand] ; delete from t */ -- '",
                "desc /*T![nope] t */ /*T![auto_rand] analyze */ delete from t",
                "desc /*T![a$] t */ analyze delete from t",
            ],
        );
    }

    #[test]
    fn a_write_exposed_by_an_executable_comment_is_seen() {
        check(
            Risk::Destructive,
            Dialect::Mysql,
            &[
                "/*!99999 ' */ delete from t",
                "/*M!100000 ' */ delete from t",
                "/*T![nope] ' */ delete from t",
                "select /*!80000 ' */ '/*!50000 ; delete from t */ -- '",
                "select /*T![auto_rand] ' */ '/*T![clustered_index] ; delete from t */ -- '",
                "select 1 --/*!00000 1*/; delete from t",
                "select 1 --/*M!100000 1*/; delete from t",
            ],
        );
    }

    #[test]
    fn tidb_features_past_what_can_be_tried_count_as_destructive() {
        check(
            Risk::Destructive,
            Dialect::Mysql,
            &["select 1 /*T![a,b,c,d,e,f,g] + 1 */"],
        );
        check(
            Risk::Read,
            Dialect::Mysql,
            &["select 1 /*T![a,b,c,d,e,f] + 1 */"],
        );
        check(
            Risk::Write,
            Dialect::Mysql,
            &[
                "create table t (id bigint /*T![auto_rand] auto_random(5) */ primary key \
               /*T![clustered_index] clustered */) /*T![ttl] ttl = c + interval 1 day */",
            ],
        );
    }

    #[test]
    fn a_version_comment_mariadb_ignores_is_read_as_mariadb_reads_it() {
        check(
            Risk::Write,
            Dialect::Mysql,
            &["/*!80000 select ' */ /*!100000 set @@global.max_connections = 151 */ -- '"],
        );
        check(
            Risk::Destructive,
            Dialect::Mysql,
            &["/*!80000 select ' */ /*!100000 delete from t */ -- '"],
        );
    }

    #[test]
    fn a_write_is_seen_under_every_quoting_rule_a_session_may_use() {
        check(
            Risk::Destructive,
            Dialect::Mysql,
            &[
                r"select 'a\'; delete from t; -- '",
                r#"select 1 as "a\"; delete from t; -- ""#,
                r"select 'a\''; select '; delete from t; -- '",
                r"select 'ế\'; delete from t; -- '",
                r"select 'ế\', 'a\''; delete from t; -- '",
                r"update t set a = 5, b = '\' ' where 1 -- '",
            ],
        );
        check(
            Risk::Destructive,
            Dialect::Postgres,
            &[
                r"select 'a\' ; '; delete from t; --'",
                r"select E'ế\'; delete from t; --'",
            ],
        );
    }

    #[test]
    fn ordinary_escaped_text_is_not_taken_for_a_hidden_write() {
        check(
            Risk::Read,
            Dialect::Mysql,
            &[
                r"select 'it\'s'",
                r"select * from t where name = 'O\'Brien'",
                r"select 'it\'s; delete from t'",
                r#"select "say \"hi\"; drop table t""#,
                r"select 'C:\\'",
            ],
        );
        check(
            Risk::Write,
            Dialect::Mysql,
            &[
                r"update t set a = 'it\'s' where id = 1",
                r"insert into t values ('it\'s; drop table t')",
                r"delete from t where path = 'C:\\'",
            ],
        );
        check(
            Risk::Read,
            Dialect::Postgres,
            &[
                r"select 'C:\'",
                r"select E'it\'s; delete from t'",
                r"select * from t where a ~ '\d+'",
            ],
        );
        check(
            Risk::Write,
            Dialect::Postgres,
            &[r"update t set path = 'C:\' where id = 1"],
        );
    }

    #[test]
    fn text_with_a_semicolon_between_escaped_quotes_stays_reversible() {
        for (dialect, statement) in [
            (
                Dialect::Mysql,
                r"insert into t values ('I can\'t go; it\'s late')",
            ),
            (
                Dialect::Postgres,
                r"insert into t values ('C:\', 'a; b', 'D:\')",
            ),
        ] {
            assert_eq!(
                safety_of(statement, dialect),
                Safety::Reversible,
                "{statement}"
            );
        }
    }

    #[test]
    fn a_statement_wrapped_in_another_is_judged_by_what_it_runs() {
        check(
            Risk::Destructive,
            Dialect::Mysql,
            &[
                "set statement max_statement_time=1 for drop table t",
                "set statement a=1 for set statement b=2 for delete from t",
                "analyze delete from t",
                "analyze format=json update t set a = 1",
                "desc analyze delete from t",
                "describe analyze update t set a = 1",
                "trace delete from t",
                "begin not atomic delete from t",
                "/*M!100100 begin not atomic drop table t; end */",
            ],
        );
        check(
            Risk::Write,
            Dialect::Mysql,
            &[
                "set statement max_statement_time=1 for insert into t values (1)",
                "set statement max_statement_time=nextval(s) for select 1",
                "analyze insert into t values (1)",
                "desc analyze replace into t values (1)",
                "begin not atomic select 1",
            ],
        );
        check(
            Risk::Read,
            Dialect::Mysql,
            &[
                "set statement max_statement_time=1 for select * from t",
                "analyze select * from t",
                "analyze format=json select * from t",
                "desc analyze select 1",
                "describe t",
                "explain format=json delete from t",
                "trace select 1",
            ],
        );
        check(
            Risk::Destructive,
            Dialect::Postgres,
            &[
                "explain analyze truncate t",
                "explain analyze alter table t drop column a",
                "explain analyse (verbose) delete from t",
                "select * from [delete from t returning a]",
                "select * from [update t set a = 1 returning a] where a > 0",
                "select 1 from t where id in (select id from [delete from t returning id])",
            ],
        );
        check(
            Risk::Write,
            Dialect::Postgres,
            &[
                "explain analyze upsert into t values (1)",
                "select * from [delete from t where a = 1 returning a]",
                "explain analyze set cluster setting a.b = 1",
                "explain analyze something_new t",
            ],
        );
        check(
            Risk::Read,
            Dialect::Postgres,
            &[
                "explain upsert into t values (1)",
                "explain analyze (select 1) union (select 2)",
                "select a[1], b[2:3] from t",
                "select array[1, 2] from t where a = any(array[3])",
            ],
        );
    }

    #[test]
    fn the_statement_after_a_search_or_cycle_clause_is_judged() {
        let walk = "with recursive a(x) as (select 1)";
        for (risk, main) in [
            (
                Risk::Destructive,
                "search depth first by x set o delete from t",
            ),
            (
                Risk::Destructive,
                "cycle x set c using p update t set v = 1",
            ),
            (
                Risk::Write,
                "search depth first by x set o delete from t where id = 1",
            ),
            (Risk::Read, "search depth first by x set o select * from a"),
            (
                Risk::Read,
                "cycle x set c using p select * from a for no key update",
            ),
        ] {
            let statement = format!("{walk} {main}");
            assert_eq!(risk_of(&statement, Dialect::Postgres), risk, "{statement}");
        }
    }

    #[test]
    fn a_set_that_reaches_past_the_session_is_a_write() {
        check(
            Risk::Write,
            Dialect::Postgres,
            &[
                "set cluster setting sql.defaults.distsql = 'off'",
                "SET /* x */ CLUSTER SETTING a.b = 1",
                "reset cluster setting a.b",
            ],
        );
        check(
            Risk::Write,
            Dialect::Mysql,
            &[
                "set config tikv `split.qps-threshold` = 1000",
                "set config pd log.level = 'info'",
                "set config '127.0.0.1:20160' a = 1",
                "set binding disabled for select * from t",
                "set default role all to u",
                "set @@tidb_enable_noop_functions = 1",
                "set session tidb_enable_legacy_instance_scope = on",
                "set @@`tidb_enable_legacy_instance_scope` = 1",
                "set @@session.`tidb_enable_noop_functions` = 1",
            ],
        );
        check(
            Risk::Read,
            Dialect::Mysql,
            &[
                "set @cluster = 1",
                "set @a = 'config'",
                "set role all",
                "set names utf8mb4 collate utf8mb4_bin",
            ],
        );
    }

    #[test]
    fn destructive() {
        check(
            Risk::Destructive,
            Dialect::Postgres,
            &[
                "drop table t",
                "TRUNCATE t",
                "delete from t",
                "update t set a = 1",
                "update t set a = (select b from u where u.id = 1)",
                "alter table t drop column a",
                "with a as (delete from t returning *) select * from a",
                "with a as (select 1 where true) delete from t",
                "explain analyze delete from t",
                "select 1; drop table t",
                "set a = 1; delete from t",
            ],
        );
        check(
            Risk::Destructive,
            Dialect::Mysql,
            &["/*!50000 drop table t */", "delete t from t join u"],
        );
    }

    #[test]
    fn oracle_never_reads_what_can_write_or_reach_outside() {
        check(
            Risk::Read,
            Dialect::Oracle,
            &[
                "select * from dual",
                "select 1 from t where name = 'for update'",
                "with a as (select 1 from dual) select * from a",
                "select q'[; delete from t]' from dual",
                "select 'dbms_output.put_line(x)' from dual",
                "select 1 /* delete from t */ from dual",
                "select 1 from dual -- ; drop table t",
                "select \"nextval\", 'nextval(' from t",
            ],
        );
        check(
            Risk::Write,
            Dialect::Oracle,
            &[
                "insert into t values (1)",
                "update t set a = 1 where id = 1",
                "delete from t where id = 1",
                "merge into t using u on (t.id = u.id) when matched then update set t.a = 1",
                "create table t (id number)",
                "alter table t add (b number)",
                "begin delete from t; end;",
                "declare v number; begin v := 1; end;",
                "create or replace package p is procedure q; end;",
                "create or replace procedure p is begin delete from t; end;",
                "call p",
                "execute immediate 'delete from t'",
                "explain plan for delete from t",
                "explain plan for select 1 from dual",
                "explain analyze select 1 from dual",
                "explain select 1 from dual",
                "select * from t for update",
                "select * from t for update nowait",
                "select seq.nextval from dual",
                "select seq.currval from dual",
                "select nextval from t",
                "select currval from t",
                "select * from t@dblink",
                "select * from t@dblink where a = 1",
                "select dbms_output.put_line('x') from dual",
                "select sys.dbms_lock.sleep(1) from dual",
                "select utl_http.request('http://x') from dual",
                "select \"DBMS_OUTPUT\".put_line('x') from dual",
                "select * into v from t",
                "with a as (select 1 from dual) select * into v from a",
                "with function f return number is begin return 1; end; select f from dual",
                "commit",
                "rollback",
                "savepoint a",
                "lock table t in exclusive mode",
                "grant select on t to u",
                "revoke select on t from u",
                "comment on table t is 'x'",
                "set transaction read only",
                "commit; select 1 from dual",
            ],
        );
    }

    #[test]
    fn oracle_destructive_statements_are_still_named() {
        check(
            Risk::Destructive,
            Dialect::Oracle,
            &[
                "delete from t",
                "update t set a = 1",
                "drop table t",
                "truncate table t",
                "select 1; delete from t",
            ],
        );
    }

    #[test]
    fn redis_classifies_only_allowlisted_reads_as_reads() {
        check(
            Risk::Read,
            Dialect::Redis,
            &[
                "GET key",
                "  gEt key  ",
                "MGET a b",
                "HGETALL hash",
                "LRANGE list 0 -1",
                "XINFO STREAM stream",
                "OBJECT ENCODING key",
                "MEMORY USAGE key",
                "GEOSEARCH key FROMLONLAT 1 2 BYRADIUS 3 km",
            ],
        );
        check(
            Risk::Write,
            Dialect::Redis,
            &[
                "SET key value",
                "INCR key",
                "EXPIRE key 10",
                "PERSIST key",
                "GETSET key value",
                "SETRANGE key 1 value",
                "APPEND key value",
                "SELECT 0",
                "PING",
                "INFO",
                "COMMAND",
                "XADD stream * a 1",
                "ZADD key 1 a",
                "PFADD key a",
                "GEOADD key 1 2 member",
                "GETEX key",
                "WAIT 1 1",
                "WAITAOF 1 1 1",
            ],
        );
        check(
            Risk::Destructive,
            Dialect::Redis,
            &[
                "DEL key",
                "UNLINK key",
                "FLUSHALL",
                "FLUSHDB",
                "SHUTDOWN",
                "EVAL script 0",
                "FCALL fn 0",
                "MULTI",
                "KEYS *",
                "SORT key",
                "BITOP AND dest a b",
                "GETDEL key",
                "MSET a 1 b 2",
                "XGROUP CREATE stream group $",
                "PFMERGE dest a",
                "GEOSEARCHSTORE dest src FROMLONLAT 1 2 BYRADIUS 3 km",
                "ZUNIONSTORE dest 1 src",
            ],
        );
        check(Risk::Write, Dialect::Redis, &["GET a\nSET b c"]);
        check(Risk::Destructive, Dialect::Redis, &["GET a\nDEL key"]);
        for statement in [
            "SET key value",
            "DEL key",
            "PING",
            "INFO",
            "COMMAND",
            "EVAL script 0",
            "GET a; SET b c",
            "GET a\nSET b c",
        ] {
            assert_ne!(
                risk_of(statement, Dialect::Redis),
                Risk::Read,
                "{statement}"
            );
        }
    }

    #[test]
    fn mongo_classifies_only_read_shapes_as_reads() {
        check(
            Risk::Read,
            Dialect::Mongo,
            &[
                "",
                r#"{"collection":"users"}"#,
                r#"{"collection":"users","filter":{"a":1},"limit":10}"#,
                r#"{"collection":"users","pipeline":[{"$match":{"a":1}},{"$sort":{"a":1}}]}"#,
                r#"{"collection":"users","pipeline":[{"$lookup":{"from":"u","as":"u","pipeline":[{"$match":{"a":1}}]}}]}"#,
            ],
        );
        check(
            Risk::Write,
            Dialect::Mongo,
            &[
                r#"{"collection":"users","update":{"$set":{"a":1}}}"#,
                r#"{"collection":"users","insert":{"a":1}}"#,
                r#"{"collection":"users","filter":{"$where":"true"}}"#,
                r#"{"find":"users","filter":{}}"#,
                "not json",
            ],
        );
        check(
            Risk::Destructive,
            Dialect::Mongo,
            &[
                r#"{"collection":"users","delete":{}}"#,
                r#"{"collection":"users","pipeline":[{"$out":"x"}]}"#,
                r#"{"collection":"users","pipeline":[{"$merge":{"into":"x"}}]}"#,
                r#"{"collection":"users","pipeline":[{"$facet":{"a":[{"$out":"x"}]}}]}"#,
                r#"{"delete":"users"}"#,
            ],
        );
        for statement in [
            r#"{"collection":"users","update":{"$set":{"a":1}}}"#,
            r#"{"collection":"users","delete":{}}"#,
            r#"{"collection":"users","pipeline":[{"$merge":"x"}]}"#,
            r#"{"find":"users","filter":{}}"#,
            r#"{"collection":"users","filter":{"$where":"true"}}"#,
        ] {
            assert_ne!(
                risk_of(statement, Dialect::Mongo),
                Risk::Read,
                "{statement}"
            );
        }
    }
}
