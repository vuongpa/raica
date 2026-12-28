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

const OPENS_A_QUERY: [&str; 4] = ["SELECT", "WITH", "VALUES", "TABLE"];

struct Planned {
    target: usize,
    analyzes: bool,
}

fn planned(statement: &str, tokens: &[Token]) -> Option<Planned> {
    let text = |index: usize| {
        tokens
            .get(index)
            .map_or("", |token| &statement[token.range.clone()])
    };
    let is = |index: usize, wanted: &str| text(index).eq_ignore_ascii_case(wanted);
    let mut at = 1;
    let mut analyzes = false;
    loop {
        if is(at, "(") && !opens_a_query(statement, &tokens[at..]) {
            let close = closing(tokens, at)?;
            analyzes |= lists_analyze(statement, &tokens[at + 1..close]);
            at = close + 1;
        } else if is(at, "ANALYZE") || is(at, "ANALYSE") {
            analyzes = true;
            at += 1;
        } else if is(at, "VERBOSE") || is(at, "EXTENDED") || is(at, "PARTITIONS") {
            at += 1;
        } else if is(at, "FORMAT") {
            at += if is(at + 1, "=") { 3 } else { 2 };
        } else if is(at, "FOR") && (is(at + 1, "SCHEMA") || is(at + 1, "DATABASE"))
            || is(at, "INTO") && is(at + 1, "@")
        {
            at += 3;
        } else {
            break;
        }
    }
    (at < tokens.len()).then_some(Planned {
        target: at,
        analyzes,
    })
}

fn opens_a_query(statement: &str, tokens: &[Token]) -> bool {
    tokens
        .iter()
        .find(|token| token.kind != Kind::Symbol('('))
        .is_some_and(|token| {
            OPENS_A_QUERY
                .iter()
                .any(|word| statement[token.range.clone()].eq_ignore_ascii_case(word))
        })
}

fn closing(tokens: &[Token], opening: usize) -> Option<usize> {
    let mut depth = 0usize;
    (opening..tokens.len()).find(|&index| {
        match tokens[index].kind {
            Kind::Symbol('(') => depth += 1,
            Kind::Symbol(')') => depth -= 1,
            _ => {}
        }
        depth == 0
    })
}

fn lists_analyze(statement: &str, list: &[Token]) -> bool {
    list.split(|token| token.kind == Kind::Symbol(','))
        .any(|option| {
            let bare = |token: &Token| {
                statement[token.range.clone()]
                    .trim_start_matches(['E', 'e'])
                    .trim_matches(['"', '\''])
                    .to_ascii_uppercase()
            };
            let Some(first) = option.first() else {
                return false;
            };
            let escaped = statement[first.range.clone()].eq_ignore_ascii_case("U")
                && option
                    .get(1)
                    .is_some_and(|next| next.kind == Kind::Symbol('&'));
            let named = escaped || matches!(bare(first).as_str(), "ANALYZE" | "ANALYSE");
            let off = option.len() > 1
                && option
                    .last()
                    .is_some_and(|value| matches!(bare(value).as_str(), "FALSE" | "OFF" | "0"));
            named && !off
        })
}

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
    if matches!(dialect, Dialect::Oracle | Dialect::Mongo | Dialect::Redis) {
        return None;
    }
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
        "EXPLAIN" | "DESCRIBE" | "DESC" => planned(statement, tokens)
            .filter(|plan| plan.analyzes)
            .map(|plan| (Shell::Explain, plan.target)),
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

pub fn returns_a_plan(statement: &str, dialect: Dialect) -> bool {
    unwrap(statement, dialect)
        .shells
        .iter()
        .any(|(shell, _)| matches!(shell, Shell::Explain | Shell::Analyze | Shell::Trace))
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
    fn plan_options_are_read_by_their_shape() {
        for (statement, run) in [
            (r#"explain ("analyze") delete from t"#, "delete from t"),
            (
                r#"explain (U&"\0061nalyze") delete from t"#,
                "delete from t",
            ),
            (
                "explain (analyze 1, serialize none, memory 'on') delete from t",
                "delete from t",
            ),
            (
                "explain (analyze, serialize binary) (select 1)",
                "(select 1)",
            ),
            ("explain analyze (debug) delete from t", "delete from t"),
        ] {
            assert_eq!(inner(statement, Dialect::Postgres), run, "{statement}");
        }
        for statement in [
            "explain (analyze 'off') delete from t",
            r#"explain ("analyze" false) delete from t"#,
            "explain (verbose) delete from t",
            "explain (select 1) union (select 2)",
        ] {
            assert_eq!(
                inner(statement, Dialect::Postgres),
                statement,
                "{statement}"
            );
        }
        for statement in [
            "explain analyze format=row delete from t",
            "explain analyze format = brief delete from t",
            "explain analyze for schema shop delete from t",
            "explain analyze format=json into @plan delete from t",
        ] {
            assert_eq!(
                inner(statement, Dialect::Mysql),
                "delete from t",
                "{statement}"
            );
        }
    }

    #[test]
    fn a_long_chain_of_wrappers_is_read_once() {
        let chain = "explain analyze ".repeat(20_000) + "delete from t";
        let started = std::time::Instant::now();
        assert_eq!(inner(&chain, Dialect::Postgres), "delete from t");
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn oracle_statements_are_not_unwrapped_as_another_engine_shell() {
        for statement in [
            "explain plan for select 1 from dual",
            "explain analyze select 1 from dual",
            "select 1 from dual",
            "begin delete from t; end;",
            "set transaction read only",
        ] {
            let wrapped = unwrap(statement, Dialect::Oracle);
            assert_eq!(wrapped.inner, statement);
            assert!(wrapped.shells.is_empty());
            assert!(!returns_a_plan(statement, Dialect::Oracle));
            assert_eq!(without_set_statement(statement, Dialect::Oracle), statement);
        }
    }

    #[test]
    fn mongo_and_redis_statements_are_never_unwrapped() {
        for (dialect, statement) in [
            (Dialect::Mongo, r#"{"collection":"users"}"#),
            (
                Dialect::Mongo,
                r#"{"collection":"users","pipeline":[{"$out":"x"}]}"#,
            ),
            (Dialect::Redis, "GET key"),
            (Dialect::Redis, "SET key value"),
            (Dialect::Redis, "explain analyze delete from t"),
        ] {
            let wrapped = unwrap(statement, dialect);
            assert_eq!(wrapped.inner, statement, "{dialect:?}");
            assert!(wrapped.shells.is_empty(), "{dialect:?}");
            assert!(!returns_a_plan(statement, dialect), "{dialect:?}");
            assert_eq!(
                without_set_statement(statement, dialect),
                statement,
                "{dialect:?}"
            );
        }
    }
}
