use super::lex::{Kind, tokens};
use crate::Engine;

pub(super) struct Escaped {
    pub written: String,
    pub may_call: bool,
}

pub(super) fn escaped_names(statement: &str, engine: Engine) -> Vec<Escaped> {
    if engine != Engine::Postgres {
        return Vec::new();
    }
    let written = tokens(statement, engine);
    let text = |index: usize| {
        written
            .get(index)
            .map_or("", |token| &statement[token.range.clone()])
    };
    (2..written.len())
        .filter(|&name| {
            text(name - 2).eq_ignore_ascii_case("U")
                && text(name - 1) == "&"
                && text(name).starts_with('"')
        })
        .map(|name| Escaped {
            written: text(name).to_string(),
            may_call: text(name + 1) == "(" || text(name + 1).eq_ignore_ascii_case("UESCAPE"),
        })
        .collect()
}

pub(super) fn called_names(statement: &str, engine: Engine) -> Vec<String> {
    tokens(statement, engine)
        .windows(2)
        .filter(|pair| {
            matches!(pair[0].kind, Kind::Word | Kind::Quoted) && pair[1].kind == Kind::Symbol('(')
        })
        .map(|pair| {
            statement[pair[0].range.clone()]
                .trim_matches(['"', '\'', '`', '[', ']'])
                .to_ascii_uppercase()
        })
        .collect()
}

pub(super) fn calls_any(statement: &str, engine: Engine, names: &[&str]) -> bool {
    escaped_names(statement, engine)
        .iter()
        .any(|escaped| escaped.may_call)
        || called_names(statement, engine)
            .iter()
            .any(|name| names.contains(&name.as_str()))
}

pub(super) fn takes_next_value(statement: &str, engine: Engine) -> bool {
    tokens(statement, engine).windows(3).any(|three| {
        three
            .iter()
            .zip(["NEXT", "VALUE", "FOR"])
            .all(|(token, word)| statement[token.range.clone()].eq_ignore_ascii_case(word))
    })
}

pub(super) fn advances_mysql_sequence(statement: &str, engine: Engine) -> bool {
    engine == Engine::Mysql
        && (takes_next_value(statement, engine)
            || calls_any(statement, engine, &["NEXTVAL", "SETVAL"]))
}
