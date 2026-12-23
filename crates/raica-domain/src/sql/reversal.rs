use std::ops::Range;

use super::lex::{Kind, Token, tokens};
use crate::{Engine, NoUndo, Reversed};

const PURE: &[&str] = &[
    "ABS",
    "CEIL",
    "CEILING",
    "CHAR_LENGTH",
    "COALESCE",
    "CONCAT",
    "CONCAT_WS",
    "FLOOR",
    "IFNULL",
    "LEFT",
    "LENGTH",
    "LOWER",
    "LTRIM",
    "MD5",
    "NULLIF",
    "REPLACE",
    "RIGHT",
    "ROUND",
    "RTRIM",
    "SUBSTR",
    "SUBSTRING",
    "TRIM",
    "UPPER",
];
const CLOCK: &[&str] = &[
    "CURDATE",
    "CURRENT_DATE",
    "CURRENT_TIME",
    "CURRENT_TIMESTAMP",
    "CURTIME",
    "DATE",
    "DATETIME",
    "JULIANDAY",
    "LOCALTIME",
    "LOCALTIMESTAMP",
    "NOW",
    "STRFTIME",
    "SYSDATE",
    "TIME",
    "TRANSACTION_TIMESTAMP",
    "UNIXEPOCH",
    "UNIX_TIMESTAMP",
    "UTC_TIMESTAMP",
];
const FIXED_IN_A_POSTGRES_TRANSACTION: &[&str] = &[
    "CURRENT_DATE",
    "CURRENT_TIME",
    "CURRENT_TIMESTAMP",
    "LOCALTIME",
    "LOCALTIMESTAMP",
    "NOW",
    "TRANSACTION_TIMESTAMP",
];
const BARE_CLOCK: &[&str] = &[
    "CURRENT_DATE",
    "CURRENT_TIME",
    "CURRENT_TIMESTAMP",
    "LOCALTIME",
    "LOCALTIMESTAMP",
];
const BEFORE_PARENTHESES: &[&str] = &[
    "ALL", "AND", "ANY", "ARRAY", "BETWEEN", "BINARY", "CASE", "CAST", "DISTINCT", "DIV", "ELSE",
    "ILIKE", "IN", "INTERVAL", "IS", "LIKE", "MOD", "NOT", "OR", "ROW", "SOME", "THEN", "VARYING",
    "WHEN", "XOR",
];
const CLAUSES: &[&str] = &[
    "FROM",
    "JOIN",
    "LIMIT",
    "OFFSET",
    "ORDER",
    "RETURNING",
    "USING",
];
const QUERIES: &[&str] = &["SELECT", "TABLE"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteTarget {
    pub schema: Option<String>,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimpleWrite {
    pub reversed: Reversed,
    pub target: WriteTarget,
    pub assigned: Vec<String>,
    pub condition: Option<String>,
}

struct Parser<'a> {
    source: &'a str,
    engine: Engine,
    tokens: Vec<Token>,
    next: usize,
}

impl<'a> Parser<'a> {
    fn text(&self, index: usize) -> Option<&'a str> {
        let source = self.source;
        self.tokens
            .get(index)
            .map(|token| &source[token.range.clone()])
    }

    fn kind(&self, index: usize) -> Option<Kind> {
        self.tokens.get(index).map(|token| token.kind)
    }

    fn is(&self, index: usize, expected: &str) -> bool {
        self.text(index)
            .is_some_and(|text| text.eq_ignore_ascii_case(expected))
    }

    fn one_of(&self, index: usize, words: &[&str]) -> bool {
        self.kind(index) == Some(Kind::Word) && words.iter().any(|word| self.is(index, word))
    }

    fn eat(&mut self, expected: &str) -> bool {
        let found = self.is(self.next, expected);
        if found {
            self.next += 1;
        }
        found
    }

    fn identifier(&mut self) -> Option<String> {
        let text = self.text(self.next)?;
        let name = match self.kind(self.next)? {
            Kind::Word if text.starts_with(|c: char| c.is_ascii_digit()) => return None,
            Kind::Word if self.engine == Engine::Postgres => text.to_ascii_lowercase(),
            Kind::Word => text.to_string(),
            Kind::Quoted => self.unquoted(text)?,
            _ => return None,
        };
        self.next += 1;
        Some(name)
    }

    fn unquoted(&self, text: &str) -> Option<String> {
        let close = match (self.engine, text.chars().next()?) {
            (Engine::Postgres | Engine::Sqlite, '"') => "\"",
            (Engine::Mysql | Engine::Sqlite, '`') => "`",
            (Engine::Sqlite, '[') => "]",
            _ => return None,
        };
        let inner = text.get(1..)?.strip_suffix(close)?;
        Some(if close == "]" {
            inner.to_string()
        } else {
            inner.replace(&close.repeat(2), close)
        })
    }

    fn target(&mut self) -> Option<WriteTarget> {
        let first = self.identifier()?;
        if !self.eat(".") {
            return Some(WriteTarget {
                schema: None,
                name: first,
            });
        }
        Some(WriteTarget {
            schema: Some(first),
            name: self.identifier()?,
        })
    }

    fn expression(&mut self, stops: &[&str]) -> Result<Range<usize>, NoUndo> {
        let start = self.next;
        let mut depth = 0usize;
        while let Some(text) = self.text(self.next) {
            if self.kind(self.next) == Some(Kind::Semicolon) {
                break;
            }
            if depth == 0 && stops.iter().any(|stop| text.eq_ignore_ascii_case(stop)) {
                break;
            }
            if self.one_of(self.next, QUERIES) {
                return Err(NoUndo::Subquery);
            }
            if depth == 0 && self.one_of(self.next, CLAUSES) {
                return Err(NoUndo::Statement);
            }
            match text {
                "(" => depth += 1,
                ")" => depth = depth.checked_sub(1).ok_or(NoUndo::Statement)?,
                _ => {}
            }
            self.next += 1;
        }
        if depth > 0 || self.next == start {
            return Err(NoUndo::Statement);
        }
        Ok(start..self.next)
    }

    fn vouch(&self, range: Range<usize>, clock: impl Fn(&str) -> bool) -> Result<(), NoUndo> {
        for index in range {
            let Some(text) = self.text(index) else {
                continue;
            };
            let upper = text.to_ascii_uppercase();
            if self.engine == Engine::Mysql
                && (text == "@" || text == ":" && self.is(index + 1, "="))
            {
                return Err(NoUndo::Statement);
            }
            if self.is(index, "CURRENT") && self.is(index + 1, "OF") {
                return Err(NoUndo::Statement);
            }
            let called = self.is(index + 1, "(");
            match self.kind(index) {
                Some(Kind::Quoted) if called => return Err(NoUndo::Function(text.to_string())),
                Some(Kind::Word) if !called => {
                    if BARE_CLOCK.contains(&upper.as_str()) && !clock(&upper) {
                        return Err(NoUndo::Function(upper.to_ascii_lowercase()));
                    }
                }
                Some(Kind::Word) => {
                    let typed = index >= 1 && self.is(index - 1, "AS")
                        || index >= 2 && self.is(index - 1, ":") && self.is(index - 2, ":");
                    if typed || BEFORE_PARENTHESES.contains(&upper.as_str()) {
                        continue;
                    }
                    let qualified = index >= 1 && self.is(index - 1, ".");
                    let cast =
                        self.engine != Engine::Sqlite && matches!(upper.as_str(), "DATE" | "TIME");
                    let known = cast
                        || PURE.contains(&upper.as_str())
                        || CLOCK.contains(&upper.as_str()) && clock(&upper);
                    if qualified || !known {
                        return Err(NoUndo::Function(text.to_string()));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn slice(&self, range: &Range<usize>) -> String {
        let start = self.tokens[range.start].range.start;
        let end = self.tokens[range.end - 1].range.end;
        self.source[start..end].to_string()
    }

    fn write(mut self) -> Result<SimpleWrite, NoUndo> {
        let reversed = if self.eat("UPDATE") {
            Reversed::Update
        } else if self.eat("DELETE") && self.eat("FROM") {
            Reversed::Delete
        } else {
            return Err(NoUndo::Statement);
        };
        let target = self.target().ok_or(NoUndo::Statement)?;
        let mut assigned = Vec::new();
        if reversed == Reversed::Update {
            if !self.eat("SET") {
                return Err(NoUndo::Statement);
            }
            loop {
                assigned.push(self.identifier().ok_or(NoUndo::Statement)?);
                if !self.eat("=") {
                    return Err(NoUndo::Statement);
                }
                let value = self.expression(&[",", "WHERE"])?;
                self.vouch(value, |_| true)?;
                if !self.eat(",") {
                    break;
                }
            }
        }
        let condition = if self.eat("WHERE") {
            let condition = self.expression(&[])?;
            let engine = self.engine;
            self.vouch(condition.clone(), |name| {
                reversed == Reversed::Delete
                    || engine == Engine::Postgres && FIXED_IN_A_POSTGRES_TRANSACTION.contains(&name)
            })?;
            Some(self.slice(&condition))
        } else {
            None
        };
        while self.eat(";") {}
        if self.next < self.tokens.len() {
            return Err(NoUndo::Statement);
        }
        Ok(SimpleWrite {
            reversed,
            target,
            assigned,
            condition,
        })
    }
}

pub fn simple_write(statement: &str, engine: Engine) -> Result<SimpleWrite, NoUndo> {
    if engine == Engine::Mysql && (statement.contains("/*!") || statement.contains("/*M!")) {
        return Err(NoUndo::Statement);
    }
    Parser {
        source: statement,
        engine,
        tokens: tokens(statement, engine),
        next: 0,
    }
    .write()
}

pub fn replaces_on_conflict(definition: &str) -> bool {
    let tokens = tokens(definition, Engine::Sqlite);
    let words: Vec<&str> = tokens
        .iter()
        .map(|token| &definition[token.range.clone()])
        .collect();
    words.windows(3).any(|window| {
        window
            .iter()
            .zip(["ON", "CONFLICT", "REPLACE"])
            .all(|(word, expected)| word.eq_ignore_ascii_case(expected))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(statement: &str, engine: Engine) -> SimpleWrite {
        simple_write(statement, engine).unwrap_or_else(|refused| panic!("{statement}: {refused}"))
    }

    #[test]
    fn reads_a_plain_update_and_delete() {
        let write = parsed(
            "UPDATE Shop.\"Order\"\"s\" SET Total = total * 2, note = 'a from b; select', \
             seen = now() WHERE id IN (1, 2) AND lower(name) = 'x' -- why\n;",
            Engine::Postgres,
        );
        assert_eq!(write.reversed, Reversed::Update);
        assert_eq!(
            write.target,
            WriteTarget {
                schema: Some("shop".into()),
                name: "Order\"s".into(),
            }
        );
        assert_eq!(write.assigned, ["total", "note", "seen"]);
        assert_eq!(
            write.condition.as_deref(),
            Some("id IN (1, 2) AND lower(name) = 'x'")
        );
        let write = parsed("delete from `a``b` where x = 1", Engine::Mysql);
        assert_eq!(write.target.name, "a`b");
        assert_eq!(parsed("delete from [My T]", Engine::Sqlite).condition, None);
        parsed(
            "delete from t where at < now() - interval 1 day",
            Engine::Mysql,
        );
        parsed(
            "update t set a = 1 where at < now() - interval '1 day' and b::numeric(8,2) > 1",
            Engine::Postgres,
        );
        parsed(
            "update t set a = 1 where date(at) = '2024-01-01'",
            Engine::Mysql,
        );
        parsed(
            "update t set a = cast(b as decimal(8,2)) where c is distinct_x",
            Engine::Sqlite,
        );
    }

    #[test]
    fn refuses_what_it_cannot_prove() {
        let statement = NoUndo::Statement;
        for text in [
            "insert into t values (1)",
            "update only t set a = 1",
            "update t as x set a = 1",
            "update or replace t set a = 1",
            "update t set a = 1 from u where u.id = t.id",
            "update t, u set t.a = 1",
            "update t set (a, b) = (1, 2)",
            "update t set a = 1 returning *",
            "update t set a = 1 order by id limit 1",
            "delete from t using u where u.id = t.id",
            "delete from t where current of c",
            "with x as (select 1) delete from t",
            "delete from t; delete from u",
            "delete t from t join u on true",
            "truncate t",
        ] {
            for engine in [Engine::Postgres, Engine::Mysql] {
                let refused = simple_write(text, engine);
                assert!(refused.is_err(), "{text}: {refused:?}");
            }
        }
        for text in [
            "delete from t where id in (select id from u)",
            "update t set a = (select max(a) from u)",
            "delete from t where exists (select 1)",
        ] {
            assert_eq!(
                simple_write(text, Engine::Postgres),
                Err(NoUndo::Subquery),
                "{text}"
            );
        }
        for (text, engine) in [
            ("delete from t where f(id)", Engine::Postgres),
            (
                "delete from t where public.lower(a) = 'x'",
                Engine::Postgres,
            ),
            ("delete from t where \"lower\"(a) = 'x'", Engine::Postgres),
            ("update t set a = nextval('s')", Engine::Postgres),
            ("update t set a = 1 where random() < 0.5", Engine::Postgres),
            (
                "update t set a = 1 where at < clock_timestamp()",
                Engine::Postgres,
            ),
            ("update t set a = 1 where at < now()", Engine::Mysql),
            (
                "update t set a = 1 where at < current_timestamp",
                Engine::Mysql,
            ),
            (
                "update t set a = 1 where at < datetime('now')",
                Engine::Sqlite,
            ),
            ("update t set a = 1 where rand() < 0.5", Engine::Mysql),
        ] {
            let refused = simple_write(text, engine);
            assert!(
                matches!(refused, Err(NoUndo::Function(_))),
                "{text}: {refused:?}"
            );
        }
        for text in [
            "update t set a = @x := 1",
            "delete from t /*! where id = 1 */",
            "delete from \"t\"",
        ] {
            assert_eq!(
                simple_write(text, Engine::Mysql),
                Err(statement.clone()),
                "{text}"
            );
        }
    }

    #[test]
    fn sees_a_conflict_clause_that_replaces_rows() {
        assert!(replaces_on_conflict(
            "create table t (a int unique on  conflict /* x */ replace)"
        ));
        assert!(!replaces_on_conflict(
            "create table t (a text default 'on conflict replace')"
        ));
    }
}
