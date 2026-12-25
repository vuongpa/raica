use super::lex::{Kind, tokens};
use crate::Dialect;

pub(super) struct Escaped {
    pub written: String,
    pub may_call: bool,
}

pub(super) fn escaped_names(statement: &str, dialect: Dialect) -> Vec<Escaped> {
    if !dialect.rules().unicode_names {
        return Vec::new();
    }
    let written = tokens(statement, dialect);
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

pub(super) fn called_names(statement: &str, dialect: Dialect) -> Vec<String> {
    tokens(statement, dialect)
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

pub(super) fn calls_any(statement: &str, dialect: Dialect, names: &[&str]) -> bool {
    escaped_names(statement, dialect)
        .iter()
        .any(|escaped| escaped.may_call)
        || called_names(statement, dialect)
            .iter()
            .any(|name| names.contains(&name.as_str()))
}

pub(super) fn calls_into(statement: &str, dialect: Dialect, schema: &str) -> bool {
    tokens(statement, dialect).windows(4).any(|four| {
        let name = |index: usize| statement[four[index].range.clone()].trim_matches('"');
        name(0).eq_ignore_ascii_case(schema)
            && four[1].kind == Kind::Symbol('.')
            && four[3].kind == Kind::Symbol('(')
    })
}

pub(super) fn takes_next_value(statement: &str, dialect: Dialect) -> bool {
    tokens(statement, dialect).windows(3).any(|three| {
        three
            .iter()
            .zip(["NEXT", "VALUE", "FOR"])
            .all(|(token, word)| statement[token.range.clone()].eq_ignore_ascii_case(word))
    })
}

pub(super) fn advances_mysql_sequence(statement: &str, dialect: Dialect) -> bool {
    dialect.rules().next_value_writes
        && (takes_next_value(statement, dialect)
            || calls_any(statement, dialect, &["NEXTVAL", "SETVAL"]))
}
