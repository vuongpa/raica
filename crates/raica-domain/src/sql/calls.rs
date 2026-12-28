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
            || calls_any(statement, dialect, &["NEXTVAL", "SETVAL"])
            || oracle_sequence_word(statement, dialect))
}

pub(super) fn oracle_sequence_word(statement: &str, dialect: Dialect) -> bool {
    dialect == Dialect::Oracle
        && tokens(statement, dialect).iter().any(|token| {
            token.kind == Kind::Word
                && matches!(
                    statement[token.range.clone()].to_ascii_uppercase().as_str(),
                    "NEXTVAL" | "CURRVAL"
                )
        })
}

pub(super) fn oracle_uses_dblink(statement: &str, dialect: Dialect) -> bool {
    dialect == Dialect::Oracle
        && tokens(statement, dialect)
            .iter()
            .any(|token| token.kind == Kind::Symbol('@'))
}

pub(super) fn oracle_package_call(statement: &str, dialect: Dialect) -> Option<String> {
    if dialect != Dialect::Oracle {
        return None;
    }
    tokens(statement, dialect).into_iter().find_map(|token| {
        let is_name = matches!(token.kind, Kind::Word | Kind::Quoted);
        if !is_name {
            return None;
        }
        let bare = statement[token.range.clone()]
            .trim_matches(['"', '`', '[', ']'])
            .to_ascii_uppercase();
        (bare.starts_with("DBMS_") || bare.starts_with("UTL_")).then(|| bare.to_ascii_lowercase())
    })
}

pub(super) fn oracle_reaches_outside(statement: &str, dialect: Dialect) -> Option<String> {
    if dialect != Dialect::Oracle {
        return None;
    }
    if oracle_uses_dblink(statement, dialect) {
        return Some("@".into());
    }
    if let Some(package) = oracle_package_call(statement, dialect) {
        return Some(package);
    }
    oracle_sequence_word(statement, dialect).then(|| {
        tokens(statement, dialect)
            .into_iter()
            .find_map(|token| {
                (token.kind == Kind::Word
                    && matches!(
                        statement[token.range.clone()].to_ascii_uppercase().as_str(),
                        "NEXTVAL" | "CURRVAL"
                    ))
                .then(|| statement[token.range].to_ascii_lowercase())
            })
            .unwrap_or_else(|| "nextval".into())
    })
}
