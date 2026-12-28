use std::{collections::HashMap, ops::Range};

use super::{
    dialect::text_literal,
    lex::{Kind, Token, other_scans, scan},
};
use crate::{Dialect, Refusal};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParameterValue {
    Text(String),
    Null,
    Raw(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    pub range: Range<usize>,
}

pub fn parameters(statement: &str, dialect: Dialect) -> Result<Vec<Parameter>, Refusal> {
    let found = find(statement, dialect, &scan(statement, dialect));
    for reading in other_scans(statement, dialect) {
        let other = find(statement, dialect, &reading);
        if let Some(doubtful) = found.iter().find(|parameter| !other.contains(parameter)) {
            return Err(Refusal::AmbiguousParameter(doubtful.name.clone()));
        }
    }
    Ok(found)
}

pub fn bind(
    statement: &str,
    dialect: Dialect,
    values: &HashMap<String, ParameterValue>,
) -> Result<String, Refusal> {
    let mut bound = String::new();
    let mut copied = 0;
    let mut literals = Vec::new();
    for parameter in parameters(statement, dialect)? {
        let Some(value) = values.get(&parameter.name) else {
            continue;
        };
        bound.push_str(&statement[copied..parameter.range.start]);
        let start = bound.len();
        bound.push_str(&literal(dialect, &parameter.name, value)?);
        if !matches!(value, ParameterValue::Raw(_)) {
            literals.push((parameter.name, start..bound.len()));
        }
        copied = parameter.range.end;
    }
    bound.push_str(&statement[copied..]);
    let tokens = scan(&bound, dialect);
    for (name, range) in literals {
        if !stands_alone(&bound, dialect, &tokens, range) {
            return Err(Refusal::AmbiguousParameter(name));
        }
    }
    Ok(bound)
}

fn stands_alone(bound: &str, dialect: Dialect, tokens: &[Token], range: Range<usize>) -> bool {
    let inside = tokens
        .iter()
        .filter(|token| token.range.end > range.start && token.range.start < range.end)
        .map(|token| (token.kind, token.range.clone()));
    let alone = scan(&bound[range.clone()], dialect);
    inside.eq(alone.iter().map(|token| {
        let shifted = range.start + token.range.start..range.start + token.range.end;
        (token.kind, shifted)
    }))
}

fn literal(dialect: Dialect, name: &str, value: &ParameterValue) -> Result<String, Refusal> {
    Ok(match value {
        ParameterValue::Null => "NULL".to_string(),
        ParameterValue::Raw(raw) => raw.clone(),
        ParameterValue::Text(text) => match dialect {
            Dialect::Postgres if text.contains('\0') => {
                return Err(Refusal::NulParameter(name.to_string()));
            }
            Dialect::Mysql if text.contains(['\\', '\0', '\u{1a}']) => {
                let hex: String = text.bytes().map(|byte| format!("{byte:02x}")).collect();
                format!("_utf8mb4 X'{hex}'")
            }
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis if text.contains('\0') => {
                return Err(Refusal::NulParameter(name.to_string()));
            }
            Dialect::Postgres
            | Dialect::Mysql
            | Dialect::Sqlite
            | Dialect::Oracle
            | Dialect::Mongo
            | Dialect::Redis => text_literal(dialect, text),
        },
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Nest {
    Group,
    Array,
    Subscript,
}

const BEFORE_A_VALUE: [&str; 9] = [
    "AND", "CASE", "ELSE", "IN", "NOT", "OR", "SELECT", "THEN", "WHEN",
];

fn find(statement: &str, dialect: Dialect, tokens: &[Token]) -> Vec<Parameter> {
    let mut found = Vec::new();
    let mut open = Vec::new();
    let mut previous: Option<&Token> = None;
    let mut executable_comment = false;
    for (index, token) in tokens.iter().enumerate() {
        if token.kind == Kind::Comment {
            let text = &statement[token.range.clone()];
            if dialect.rules().version_comments && text.starts_with("/*!") {
                executable_comment = true;
            } else if text == "*/" {
                executable_comment = false;
            }
            continue;
        }
        match token.kind {
            Kind::Symbol('(') => open.push(Nest::Group),
            Kind::Symbol('[') => open.push(bracket(statement, previous, open.last())),
            Kind::Symbol(')' | ']') => {
                open.pop();
            }
            Kind::Symbol(':') if !executable_comment => {
                let slices = open.last() == Some(&Nest::Subscript)
                    && previous.is_some_and(|previous| ends_a_bound(statement, previous));
                if !slices {
                    found.extend(parameter(statement, token, tokens.get(index + 1)));
                }
            }
            _ => {}
        }
        previous = Some(token);
    }
    found
}

fn bracket(statement: &str, previous: Option<&Token>, outer: Option<&Nest>) -> Nest {
    let Some(previous) = previous else {
        return Nest::Subscript;
    };
    let array = statement[previous.range.clone()].eq_ignore_ascii_case("ARRAY");
    let nested = outer == Some(&Nest::Array) && matches!(previous.kind, Kind::Symbol('[' | ','));
    if array || nested {
        Nest::Array
    } else {
        Nest::Subscript
    }
}

fn ends_a_bound(statement: &str, previous: &Token) -> bool {
    match previous.kind {
        Kind::Quoted | Kind::Symbol(')' | ']' | '[') => true,
        Kind::Word => {
            let word = &statement[previous.range.clone()];
            !BEFORE_A_VALUE
                .iter()
                .any(|keyword| word.eq_ignore_ascii_case(keyword))
        }
        Kind::Comment | Kind::Semicolon | Kind::Symbol(_) => false,
    }
}

fn parameter(statement: &str, colon: &Token, next: Option<&Token>) -> Option<Parameter> {
    let apart = statement[..colon.range.start]
        .chars()
        .next_back()
        .is_none_or(|before| before.is_whitespace() || "(,=<>!+*|%^~?[;".contains(before));
    let word =
        next.filter(|next| next.kind == Kind::Word && next.range.start == colon.range.end)?;
    let name = &statement[word.range.clone()];
    let plain = name.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !name.starts_with(|c: char| c.is_ascii_digit());
    let quote_follows = statement[word.range.end..].starts_with(['\'', '"', '`']);
    (apart && plain && !quote_follows).then(|| Parameter {
        name: name.to_string(),
        range: colon.range.start..word.range.end,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(statement: &str, dialect: Dialect) -> Vec<String> {
        parameters(statement, dialect)
            .unwrap_or_else(|refusal| panic!("{statement}: {refusal}"))
            .into_iter()
            .map(|parameter| {
                assert_eq!(
                    statement[parameter.range.clone()],
                    format!(":{}", parameter.name)
                );
                parameter.name
            })
            .collect()
    }

    fn with(pairs: &[(&str, ParameterValue)]) -> HashMap<String, ParameterValue> {
        pairs
            .iter()
            .map(|(name, value)| (name.to_string(), value.clone()))
            .collect()
    }

    fn text(value: &str) -> ParameterValue {
        ParameterValue::Text(value.into())
    }

    #[test]
    fn finds_named_parameters_where_a_value_can_stand() {
        for dialect in [
            Dialect::Postgres,
            Dialect::Mysql,
            Dialect::Sqlite,
            Dialect::Oracle,
        ] {
            assert_eq!(
                names(
                    "select :a, (:b_2), :tên from t where x=:c and y in(:d,:e) and z <> :a",
                    dialect
                ),
                ["a", "b_2", "tên", "c", "d", "e", "a"],
                "{dialect:?}"
            );
            assert_eq!(names("select 1 - :a || :b", dialect), ["a", "b"]);
        }
    }

    #[test]
    fn leaves_quoted_text_and_comments_alone() {
        for dialect in [
            Dialect::Postgres,
            Dialect::Mysql,
            Dialect::Sqlite,
            Dialect::Oracle,
        ] {
            for statement in [
                "select ':a', 'it''s :a', \":a\"",
                "select 1 -- :a",
                "select 1 /* :a\n :b */",
                "select 'unterminated :a",
                "select 1 /* unterminated :a",
            ] {
                assert!(
                    names(statement, dialect).is_empty(),
                    "{dialect:?} {statement}"
                );
            }
        }
        assert!(names("select `:a` # :b", Dialect::Mysql).is_empty());
        assert!(names("select `:a`, [:b]", Dialect::Sqlite).is_empty());
        assert!(names(r"select 'a\' :a'", Dialect::Mysql).is_empty());
        assert!(names("select 1 /*! , :a */", Dialect::Mysql).is_empty());
        assert!(names("select 1 /*!99999 , :a */", Dialect::Mysql).is_empty());
        assert!(names("select 1 /*M! , :a */", Dialect::Mysql).is_empty());
        assert_eq!(names("select 1 /*! , 2 */, :a", Dialect::Mysql), ["a"]);
        for statement in [
            "select $$ :a $$",
            "do $body$ begin perform ':a', :b; end $body$",
            r"select E'\' :a'",
            "select /* /* */ :a */ 1",
            "select 1 -- x\r/* :a */",
        ] {
            assert!(
                names(statement, Dialect::Postgres).is_empty(),
                "{statement}"
            );
        }
    }

    #[test]
    fn leaves_casts_assignments_labels_and_slices_alone() {
        for statement in [
            "select x::text, 'a' :: text, (1)::int",
            "select f(a := 1)",
            "select arr[1:2], arr[lo:hi], arr[:hi], arr[lo:], arr[f(x):n], arr[\"a\":b]",
            "select (array[1,2])[1:n], m[1:2][lo:hi]",
            "select a:b, 1:a",
        ] {
            assert!(
                names(statement, Dialect::Postgres).is_empty(),
                "{statement}"
            );
        }
        assert!(names("set @x := 1", Dialect::Mysql).is_empty());
        assert!(names("begin lbl:loop leave lbl; end loop; end", Dialect::Mysql).is_empty());
        assert!(names("select @:a, x.:a, -:a, /:a, &:a, $:a", Dialect::Mysql).is_empty());
        assert!(names("select : a, :1, :a$b, :a'x'", Dialect::Postgres).is_empty());
    }

    #[test]
    fn finds_parameters_inside_arrays_and_subscript_expressions() {
        assert_eq!(
            names(
                "select array[:a, :b], array[[:c], [:d]], arr[f(:e)], arr[i + :f], x = any(array[:g])",
                Dialect::Postgres
            ),
            ["a", "b", "c", "d", "e", "f", "g"]
        );
    }

    #[test]
    fn a_quote_that_depends_on_a_server_setting_is_not_guessed() {
        for (statement, dialect) in [
            (r"select 'it\'s', :a", Dialect::Mysql),
            (r"select 'a\'' , :a", Dialect::Mysql),
            (r"select 'C:\', :a", Dialect::Postgres),
        ] {
            assert_eq!(
                parameters(statement, dialect),
                Err(Refusal::AmbiguousParameter("a".into())),
                "{statement}"
            );
        }
        assert_eq!(names(r"select 'C:\\', :a", Dialect::Mysql), ["a"]);
        assert_eq!(names(r"select 'C:\temp', :a", Dialect::Postgres), ["a"]);
        assert_eq!(names(r"select 'C:\', :a", Dialect::Sqlite), ["a"]);
    }

    #[test]
    fn binds_each_kind_of_value() {
        let values = with(&[
            ("name", text("O'Brien")),
            ("gone", ParameterValue::Null),
            ("limit", ParameterValue::Raw("10".into())),
        ]);
        assert_eq!(
            bind(
                "select :name, :gone, ':name' from t where a = :name limit :limit",
                Dialect::Postgres,
                &values
            )
            .unwrap(),
            "select 'O''Brien', NULL, ':name' from t where a = 'O''Brien' limit 10"
        );
    }

    #[test]
    fn writes_values_so_no_server_setting_can_change_them() {
        let bound = |dialect, value: &str| {
            bind("select :v", dialect, &with(&[("v", text(value))])).unwrap()
        };
        assert_eq!(bound(Dialect::Postgres, r"a\'"), r"select E'a\\'''");
        assert_eq!(bound(Dialect::Mysql, r"a\'"), "select _utf8mb4 X'615c27'");
        assert_eq!(bound(Dialect::Mysql, "a\0"), "select _utf8mb4 X'6100'");
        assert_eq!(bound(Dialect::Mysql, "it's $$"), "select 'it''s $$'");
        assert_eq!(bound(Dialect::Sqlite, r"a\'"), r"select 'a\'''");
        assert_eq!(
            bound(Dialect::Sqlite, "a\0"),
            "select CAST(x'6100' AS TEXT)"
        );
        assert_eq!(bound(Dialect::Oracle, r"a\'"), r"select 'a\'''");
        assert_eq!(bound(Dialect::Oracle, "O'Brien"), "select 'O''Brien'");
        assert_eq!(bound(Dialect::Oracle, ""), "select NULL");
        assert_eq!(
            bind("select :v", Dialect::Postgres, &with(&[("v", text("a\0"))])),
            Err(Refusal::NulParameter("v".into()))
        );
        assert_eq!(
            bind("select :v", Dialect::Oracle, &with(&[("v", text("a\0"))])),
            Err(Refusal::NulParameter("v".into()))
        );
    }

    #[test]
    fn a_raw_value_cannot_open_a_quote_that_swallows_the_next_value() {
        for opener in ["/*", "'", "--", "$$"] {
            let values = with(&[
                ("a", ParameterValue::Raw(opener.into())),
                ("b", text("*/ drop table t; --")),
            ]);
            assert_eq!(
                bind("select :a, :b", Dialect::Postgres, &values),
                Err(Refusal::AmbiguousParameter("b".into())),
                "{opener}"
            );
        }
    }

    #[test]
    fn reads_oracle_binds_and_ignores_quoted_or_assignment_colons() {
        assert_eq!(
            names(
                "select :a, q'[:b]', N':c', \"x:y\" from dual where z = :d",
                Dialect::Oracle
            ),
            ["a", "d"]
        );
        assert!(names("begin x := :a; end;", Dialect::Oracle).contains(&"a".to_string()));
        assert!(names("x := 1", Dialect::Oracle).is_empty());
    }

    #[test]
    fn mongo_and_redis_parameters_never_turn_a_read_into_a_write() {
        let values = with(&[("a", text("x'; SET evil value; --"))]);
        let bound = bind("GET :a", Dialect::Redis, &values).unwrap();
        assert_eq!(
            crate::sql::risk_of(&bound, Dialect::Redis),
            crate::sql::Risk::Read
        );
        assert!(crate::sql::redis_reads(&bound), "{bound}");

        let write = bind("SET :a value", Dialect::Redis, &values).unwrap();
        assert_eq!(
            crate::sql::risk_of(&write, Dialect::Redis),
            crate::sql::Risk::Write
        );
        assert!(!crate::sql::redis_reads(&write), "{write}");

        let mongo = r#"{"collection":"users","filter":{"a":1}}"#;
        assert_eq!(bind(mongo, Dialect::Mongo, &values).unwrap(), mongo);
        assert!(crate::sql::mongo_reads(mongo));
    }
}
