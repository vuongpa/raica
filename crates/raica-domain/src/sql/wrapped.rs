use super::lex::{Kind, Token, tokens};
use crate::Dialect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shell {
    SetStatement,
    Analyze,
    Trace,
    Explain,
    Block,
}

pub(super) struct Wrapped<'a> {
    pub shells: Vec<(Shell, &'a str)>,
    pub inner: &'a str,
}

impl Wrapped<'_> {
    pub fn has(&self, wanted: Shell) -> bool {
        self.shells.iter().any(|(shell, _)| *shell == wanted)
    }
}

const PLAN_OPTIONS: [&str; 28] = [
    "ANALYZE",
    "ANALYSE",
    "VERBOSE",
    "FORMAT",
    "JSON",
    "TEXT",
    "XML",
    "YAML",
    "TREE",
    "TRADITIONAL",
    "PLAN",
    "DISTSQL",
    "DEBUG",
    "REDACT",
    "TYPES",
    "BUFFERS",
    "COSTS",
    "SETTINGS",
    "TIMING",
    "WAL",
    "SUMMARY",
    "MEMORY",
    "SERIALIZE",
    "GENERIC_PLAN",
    "TRUE",
    "FALSE",
    "ON",
    "OFF",
];

pub(super) fn unwrap(statement: &str, dialect: Dialect) -> Wrapped<'_> {
    let tokens = tokens(statement, dialect);
    let mut shells = Vec::new();
    let mut at = 0;
    let mut start = 0;
    while let Some((shell, skipped)) = shell_of(statement, &tokens[at..], dialect) {
        at += skipped;
        let next = tokens[at].range.start;
        shells.push((shell, &statement[start..next]));
        start = next;
    }
    Wrapped {
        shells,
        inner: &statement[start..],
    }
}

fn shell_of(statement: &str, tokens: &[Token], dialect: Dialect) -> Option<(Shell, usize)> {
    let word = |index: usize| {
        tokens
            .get(index)
            .filter(|token| token.kind == Kind::Word)
            .map(|token| statement[token.range.clone()].to_ascii_uppercase())
            .unwrap_or_default()
    };
    let first_word_after = |from: usize, skipped: &[&str]| {
        (from..tokens.len()).find(|&index| {
            tokens[index].kind == Kind::Word && !skipped.contains(&word(index).as_str())
        })
    };
    let mysql = dialect.rules().wrapper_statements;
    match word(0).as_str() {
        "EXPLAIN" | "DESCRIBE" | "DESC" => {
            let target = first_word_after(1, &PLAN_OPTIONS)?;
            let analyzes = (1..target).any(|index| {
                matches!(word(index).as_str(), "ANALYZE" | "ANALYSE")
                    && !matches!(word(index + 1).as_str(), "FALSE" | "OFF")
                    && tokens
                        .get(index + 1)
                        .is_none_or(|next| &statement[next.range.clone()] != "0")
            });
            analyzes.then_some((Shell::Explain, target))
        }
        "SET" if mysql && word(1) == "STATEMENT" => {
            let mut depth = 0usize;
            let clause = tokens.iter().position(|token| {
                match token.kind {
                    Kind::Symbol('(') => depth += 1,
                    Kind::Symbol(')') => depth = depth.saturating_sub(1),
                    _ => {}
                }
                depth == 0
                    && token.kind == Kind::Word
                    && statement[token.range.clone()].eq_ignore_ascii_case("FOR")
            })?;
            (clause + 1 < tokens.len()).then_some((Shell::SetStatement, clause + 1))
        }
        "ANALYZE"
            if mysql
                && !matches!(
                    word(1).as_str(),
                    "TABLE" | "TABLES" | "NO_WRITE_TO_BINLOG" | "LOCAL"
                ) =>
        {
            first_word_after(1, &["FORMAT", "JSON"]).map(|target| (Shell::Analyze, target))
        }
        "TRACE" if mysql => first_word_after(1, &["FORMAT"]).map(|target| (Shell::Trace, target)),
        "BEGIN" if mysql && word(1) == "NOT" && word(2) == "ATOMIC" => {
            (tokens.len() > 3).then_some((Shell::Block, 3))
        }
        _ => None,
    }
}

pub fn without_set_statement(statement: &str, dialect: Dialect) -> &str {
    let wrapped = unwrap(statement, dialect);
    let skipped = wrapped
        .shells
        .iter()
        .take_while(|(shell, _)| *shell == Shell::SetStatement)
        .map(|(_, prefix)| prefix.len())
        .sum::<usize>();
    &statement[skipped..]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inner(statement: &str, dialect: Dialect) -> &str {
        unwrap(statement, dialect).inner
    }

    #[test]
    fn finds_the_statement_that_runs() {
        for (statement, run) in [
            (
                "set statement max_statement_time=1 for delete from t",
                "delete from t",
            ),
            (
                "SET STATEMENT a = (select 1 for update), b = 2 FOR drop table t",
                "drop table t",
            ),
            ("analyze format=json delete from t", "delete from t"),
            ("desc analyze delete from t", "delete from t"),
            (
                "explain analyze format='brief' update t set a = 1",
                "update t set a = 1",
            ),
            ("trace format='row' delete from t", "delete from t"),
            ("begin not atomic drop table t", "drop table t"),
            (
                "set statement a=1 for set statement b=2 for analyze delete from t",
                "delete from t",
            ),
            ("analyze table t", "analyze table t"),
            ("explain delete from t", "explain delete from t"),
            ("describe analyze", "describe analyze"),
            ("set names utf8mb4", "set names utf8mb4"),
        ] {
            assert_eq!(inner(statement, Dialect::Mysql), run, "{statement}");
        }
        assert_eq!(
            inner(
                "explain (analyze, buffers off) delete from t",
                Dialect::Postgres
            ),
            "delete from t"
        );
        assert_eq!(
            inner("explain (analyze 0) delete from t", Dialect::Postgres),
            "explain (analyze 0) delete from t"
        );
    }

    #[test]
    fn a_long_chain_of_wrappers_is_read_once() {
        let chain = "explain analyze ".repeat(20_000) + "delete from t";
        let started = std::time::Instant::now();
        assert_eq!(inner(&chain, Dialect::Postgres), "delete from t");
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }
}
