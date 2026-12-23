use super::{
    lex::{Kind, tokens},
    risk::{Risk, risk_of},
};
use crate::Engine;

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

pub fn effect_of(statement: &str, engine: Engine) -> Effect {
    let words: Vec<String> = tokens(statement, engine)
        .into_iter()
        .filter(|token| token.kind == Kind::Word)
        .map(|token| statement[token.range].to_ascii_uppercase())
        .collect();
    let has = |wanted: &str| words.iter().any(|word| word == wanted);
    let second = words.get(1).map(String::as_str);
    let chains = has("CHAIN") && !has("NO");
    let head = words.first().map(String::as_str).unwrap_or_default();
    match head {
        "BEGIN" => Effect::Begin,
        "START" if second == Some("TRANSACTION") => Effect::Begin,
        "COMMIT" | "END" if chains => Effect::Chain,
        "COMMIT" | "END" => Effect::Commit,
        "ROLLBACK" if has("TO") => Effect::Read,
        "ROLLBACK" | "ABORT" if chains => Effect::Chain,
        "ROLLBACK" | "ABORT" => Effect::Rollback,
        "PREPARE" if second == Some("TRANSACTION") => Effect::Commit,
        "SET" if engine == Engine::Mysql && has("AUTOCOMMIT") => Effect::ImplicitCommit,
        _ if engine == Engine::Mysql
            && MYSQL_COMMITTING.contains(&head)
            && second != Some("TEMPORARY") =>
        {
            Effect::ImplicitCommit
        }
        _ if risk_of(statement, engine) == Risk::Read => Effect::Read,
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
                effect_of(statement, Engine::Postgres),
                effect,
                "{statement}"
            );
        }
    }

    #[test]
    fn knows_which_mysql_statements_commit_on_their_own() {
        for statement in [
            "create table t (id int)",
            "drop table t",
            "truncate t",
            "set autocommit = 1",
            "lock tables t write",
        ] {
            assert_eq!(
                effect_of(statement, Engine::Mysql),
                Effect::ImplicitCommit,
                "{statement}"
            );
        }
        assert_eq!(
            effect_of("create temporary table t (id int)", Engine::Mysql),
            Effect::Write
        );
    }
}
