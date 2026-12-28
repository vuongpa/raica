use super::{
    lex::{Kind, readings, tokens},
    risk::{Risk, risk_as, risk_of},
    split::statements,
    wrapped::{Shell, unwrap},
};
use crate::Dialect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Read,
    Write,
    Begin,
    Commit,
    Rollback,
    Chain,
    ImplicitCommit,
}

const MYSQL_COMMITTING: [&str; 17] = [
    "ALTER",
    "CREATE",
    "DROP",
    "RENAME",
    "TRUNCATE",
    "GRANT",
    "REVOKE",
    "ANALYZE",
    "CACHE",
    "CHECK",
    "OPTIMIZE",
    "REPAIR",
    "FLUSH",
    "LOCK",
    "UNLOCK",
    "INSTALL",
    "UNINSTALL",
];

const MYSQL_KEEPS_PENDING: [&str; 27] = [
    "SELECT",
    "WITH",
    "VALUES",
    "TABLE",
    "INSERT",
    "UPDATE",
    "DELETE",
    "REPLACE",
    "DO",
    "CALL",
    "SHOW",
    "EXPLAIN",
    "DESCRIBE",
    "DESC",
    "USE",
    "HELP",
    "SET",
    "SAVEPOINT",
    "RELEASE",
    "ROLLBACK",
    "PREPARE",
    "DEALLOCATE",
    "HANDLER",
    "CHECKSUM",
    "SIGNAL",
    "GET",
    "KILL",
];

fn keeps_pending(words: &[String]) -> bool {
    let word = |index: usize| words.get(index).map(String::as_str).unwrap_or_default();
    match word(0) {
        "" | "CREATE" | "DROP" | "RESET" => true,
        "LOAD" => matches!(word(1), "DATA" | "XML"),
        "ADMIN" => matches!(word(1), "SHOW" | "CHECK"),
        head => MYSQL_KEEPS_PENDING.contains(&head),
    }
}

pub fn may_end_transaction(statement: &str, dialect: Dialect) -> bool {
    if matches!(dialect, Dialect::Mongo | Dialect::Redis) {
        return risk_of(statement, dialect) != Risk::Read;
    }
    if dialect == Dialect::Oracle {
        return readings(statement, dialect).iter().any(|reading| {
            statements(reading, dialect)
                .into_iter()
                .any(|range| effect_of(&reading[range], dialect) != Effect::Read)
        });
    }
    dialect.rules().implicit_commits
        && readings(statement, dialect).iter().any(|reading| {
            statements(reading, dialect).into_iter().any(|range| {
                !keeps_pending(&words(unwrap(&reading[range], dialect).inner, dialect))
            })
        })
}

pub(super) fn words(statement: &str, dialect: Dialect) -> Vec<String> {
    tokens(statement, dialect)
        .into_iter()
        .filter(|token| token.kind == Kind::Word)
        .map(|token| statement[token.range].to_ascii_uppercase())
        .collect()
}

fn mysql_commits(head: &str, second: Option<&str>, third: Option<&str>) -> bool {
    match head {
        "SET" => second == Some("PASSWORD") || (second, third) == (Some("DEFAULT"), Some("ROLE")),
        "LOAD" => second == Some("INDEX"),
        "RESET" => second != Some("PERSIST"),
        "START" | "STOP" => matches!(second, Some("REPLICA" | "SLAVE")),
        "CHANGE" => matches!(second, Some("REPLICATION" | "MASTER")),
        _ => MYSQL_COMMITTING.contains(&head) && second != Some("TEMPORARY"),
    }
}

pub fn effect_of(statement: &str, dialect: Dialect) -> Effect {
    if matches!(dialect, Dialect::Mongo | Dialect::Redis) {
        return if risk_of(statement, dialect) == Risk::Read {
            Effect::Read
        } else {
            Effect::Write
        };
    }
    let found: Vec<Effect> = readings(statement, dialect)
        .iter()
        .map(|reading| {
            let each: Vec<Effect> = statements(reading, dialect)
                .into_iter()
                .map(|range| read_as(&reading[range], dialect))
                .collect();
            agreed(&each)
        })
        .collect();
    agreed(&found)
}

fn agreed(found: &[Effect]) -> Effect {
    let commits = |effect: &Effect| {
        matches!(
            effect,
            Effect::Commit | Effect::Chain | Effect::ImplicitCommit
        )
    };
    match found {
        [] => Effect::Read,
        [first, rest @ ..] if rest.iter().all(|other| other == first) => *first,
        _ if found.iter().any(commits) => Effect::ImplicitCommit,
        _ => Effect::Write,
    }
}

pub(super) fn read_as(statement: &str, dialect: Dialect) -> Effect {
    let wrapped = unwrap(statement, dialect);
    if wrapped.has(Shell::Block) {
        return Effect::Begin;
    }
    let effect = read_bare(wrapped.inner, dialect);
    let writes_around = wrapped.shells.iter().any(|(shell, prefix)| {
        *shell == Shell::SetStatement && risk_as(prefix, dialect) != Risk::Read
    });
    match effect {
        Effect::Read if writes_around => Effect::Write,
        effect => effect,
    }
}

fn read_bare(statement: &str, dialect: Dialect) -> Effect {
    if matches!(dialect, Dialect::Mongo | Dialect::Redis) {
        return if risk_as(statement, dialect) == Risk::Read {
            Effect::Read
        } else {
            Effect::Write
        };
    }
    let words = words(statement, dialect);
    let has = |wanted: &str| words.iter().any(|word| word == wanted);
    let second = words.get(1).map(String::as_str);
    let chains = has("CHAIN") && !has("NO");
    let head = words.first().map(String::as_str).unwrap_or_default();
    match head {
        "BEGIN" if dialect == Dialect::Oracle => Effect::Write,
        "BEGIN" => Effect::Begin,
        "START" if second == Some("TRANSACTION") => Effect::Begin,
        "SHOW" if second == Some("COMMIT") && has("TIMESTAMP") => Effect::Commit,
        "COMMIT" | "ROLLBACK" if second == Some("PREPARED") => Effect::Write,
        "END" if dialect == Dialect::Oracle => Effect::Write,
        "COMMIT" | "END" if chains => Effect::Chain,
        "COMMIT" | "END" => Effect::Commit,
        "ROLLBACK" if has("TO") => Effect::Read,
        "ROLLBACK" | "ABORT" if chains => Effect::Chain,
        "ROLLBACK" | "ABORT" => Effect::Rollback,
        "PREPARE" if second == Some("TRANSACTION") => Effect::Commit,
        "SET" if dialect.rules().implicit_commits && has("AUTOCOMMIT") => Effect::ImplicitCommit,
        _ if dialect.rules().implicit_commits
            && mysql_commits(head, second, words.get(2).map(String::as_str)) =>
        {
            Effect::ImplicitCommit
        }
        _ if risk_as(statement, dialect) == Risk::Read => Effect::Read,
        _ => Effect::Write,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_transaction_control() {
        let cases = [
            ("begin", Effect::Begin),
            ("BEGIN READ WRITE", Effect::Begin),
            ("start transaction", Effect::Begin),
            ("commit", Effect::Commit),
            ("end", Effect::Commit),
            ("commit and chain", Effect::Chain),
            ("commit and no chain", Effect::Commit),
            ("rollback", Effect::Rollback),
            ("abort", Effect::Rollback),
            ("rollback to savepoint a", Effect::Read),
            ("-- x\ncommit", Effect::Commit),
            ("select 'commit'", Effect::Read),
            ("insert into t values (1)", Effect::Write),
            ("create table t (id int)", Effect::Write),
        ];
        for (statement, effect) in cases {
            assert_eq!(
                effect_of(statement, Dialect::Postgres),
                effect,
                "{statement}"
            );
        }
    }

    #[test]
    fn knows_which_mysql_statements_leave_a_transaction_open() {
        for statement in [
            "(select 1)",
            "insert into t values (1)",
            "set @a = 1",
            "analyze delete from t",
            "set statement max_statement_time = 1 for select 1",
            "load data infile 'x' into table t",
            "create temporary table t (id int)",
            "admin show ddl",
            "-- nothing",
        ] {
            assert!(
                !may_end_transaction(statement, Dialect::Mysql),
                "{statement}"
            );
        }
        for statement in [
            "execute s",
            "execute immediate 'drop table t'",
            "set statement a = 1 for execute s",
            "backup stage start",
            "flashback table t",
            "recover table t",
            "batch on id limit 1 delete from t",
            "load stats 'x'",
            "/*T! flashback table t */",
            "something new",
        ] {
            assert!(
                may_end_transaction(statement, Dialect::Mysql),
                "{statement}"
            );
        }
        assert!(!may_end_transaction("execute s", Dialect::Postgres));
    }

    #[test]
    fn knows_which_mysql_statements_commit_on_their_own() {
        for statement in [
            "create table t (id int)",
            "drop table t",
            "truncate t",
            "set autocommit = 1",
            "lock tables t write",
            "set password = 'x'",
            "load index into cache t",
            "reset replica",
            "set default role none",
            "set statement max_statement_time = 1 for drop table t",
            "start replica",
            "stop slave",
            "change replication source to source_delay = 1",
            "change master to master_delay = 1",
        ] {
            assert_eq!(
                effect_of(statement, Dialect::Mysql),
                Effect::ImplicitCommit,
                "{statement}"
            );
        }
        for statement in [
            "analyze delete from t",
            "analyze format=json update t set a = 1",
            "set statement max_statement_time = 1 for delete from t",
            "set config tikv a.b = 1",
            "create temporary table t (id int)",
            "reset persist max_connections",
            "load data infile 'x' into table t",
            "start slave_like_thing",
        ] {
            assert_eq!(
                effect_of(statement, Dialect::Mysql),
                Effect::Write,
                "{statement}"
            );
        }
    }

    #[test]
    fn oracle_plsql_and_writes_are_never_reads() {
        for statement in [
            "insert into t values (1)",
            "update t set a = 1",
            "delete from t where id = 1",
            "merge into t using u on (t.id = u.id) when matched then update set t.a = 1",
            "begin delete from t; end;",
            "declare v number; begin null; end;",
            "call p",
            "execute immediate 'delete from t'",
            "select dbms_output.put_line('x') from dual",
            "select * from t for update",
            "select seq.nextval from dual",
            "select * from t@dblink",
            "explain plan for select 1 from dual",
            "explain analyze select 1 from dual",
            "end",
            "create or replace procedure p is begin delete from t; end;",
        ] {
            let effect = effect_of(statement, Dialect::Oracle);
            assert!(
                !matches!(
                    effect,
                    Effect::Read | Effect::Begin | Effect::Commit | Effect::Chain
                ),
                "{statement}: {effect:?}"
            );
        }
        assert_eq!(
            effect_of("create table t (id number)", Dialect::Oracle),
            Effect::ImplicitCommit
        );
        assert_eq!(
            effect_of("select 1 from dual", Dialect::Oracle),
            Effect::Read
        );
        assert_eq!(effect_of("commit", Dialect::Oracle), Effect::Commit);
        assert_eq!(effect_of("rollback", Dialect::Oracle), Effect::Rollback);
        assert!(!may_end_transaction("select 1 from dual", Dialect::Oracle));
        assert!(!may_end_transaction(
            "rollback to savepoint a",
            Dialect::Oracle
        ));
        for statement in [
            "create table t (id number)",
            "begin delete from t; end;",
            "call p",
            "commit",
            "execute immediate 'delete from t'",
            "explain plan for select 1 from dual",
        ] {
            assert!(
                may_end_transaction(statement, Dialect::Oracle),
                "{statement}"
            );
        }
    }

    #[test]
    fn redis_effect_is_read_only_only_for_allowlisted_reads() {
        for statement in ["GET key", "gEt key", "HGETALL hash", "XINFO STREAM s"] {
            assert_eq!(
                effect_of(statement, Dialect::Redis),
                Effect::Read,
                "{statement}"
            );
            assert!(
                !may_end_transaction(statement, Dialect::Redis),
                "{statement}"
            );
        }
        for statement in [
            "SET key value",
            "DEL key",
            "INCR key",
            "FLUSHALL",
            "EVAL script 0",
            "GET a\nSET b c",
        ] {
            assert_eq!(
                effect_of(statement, Dialect::Redis),
                Effect::Write,
                "{statement}"
            );
            assert!(
                may_end_transaction(statement, Dialect::Redis),
                "{statement}"
            );
        }
        assert_eq!(effect_of("PING", Dialect::Redis), Effect::Write);
        assert_eq!(effect_of("SELECT 0", Dialect::Redis), Effect::Write);
    }

    #[test]
    fn mongo_effect_is_read_only_only_for_read_shapes() {
        for statement in [
            r#"{"collection":"users"}"#,
            r#"{"collection":"users","filter":{"a":1},"limit":10}"#,
            r#"{"collection":"users","pipeline":[{"$match":{"a":1}}]}"#,
        ] {
            assert_eq!(
                effect_of(statement, Dialect::Mongo),
                Effect::Read,
                "{statement}"
            );
            assert!(
                !may_end_transaction(statement, Dialect::Mongo),
                "{statement}"
            );
        }
        for statement in [
            r#"{"collection":"users","update":{"$set":{"a":1}}}"#,
            r#"{"collection":"users","delete":{}}"#,
            r#"{"collection":"users","pipeline":[{"$out":"x"}]}"#,
            r#"{"collection":"users","pipeline":[{"$merge":{"into":"x"}}]}"#,
            r#"{"find":"users","filter":{}}"#,
            r#"{"collection":"users","filter":{"$where":"true"}}"#,
        ] {
            assert_eq!(
                effect_of(statement, Dialect::Mongo),
                Effect::Write,
                "{statement}"
            );
            assert!(
                may_end_transaction(statement, Dialect::Mongo),
                "{statement}"
            );
        }
    }
}
