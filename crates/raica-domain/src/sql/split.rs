use std::ops::Range;

use super::{
    effect::{Effect, effect_of},
    lex::{Gate, Kind, Token, gate, scan},
};
use crate::Engine;

pub fn statements(script: &str, engine: Engine) -> Vec<Range<usize>> {
    split(script, engine, false)
}

pub fn script_statements(script: &str, engine: Engine) -> Vec<Range<usize>> {
    split(script, engine, true)
}

fn split(script: &str, engine: Engine, at_blank_lines: bool) -> Vec<Range<usize>> {
    let tokens = significant(script, engine);
    let mut ranges = Vec::new();
    let mut statement = Statement::default();
    for (index, significant) in tokens.iter().enumerate() {
        let Significant {
            token,
            span,
            after_blank_line,
        } = significant;
        if at_blank_lines && *after_blank_line && statement.can_break(engine) {
            ranges.extend(std::mem::take(&mut statement).range);
        }
        if token.kind == Kind::Semicolon && statement.can_end(engine) {
            ranges.extend(std::mem::take(&mut statement).range);
            continue;
        }
        let next = tokens
            .get(index + 1)
            .map(|next| script[next.token.range.clone()].to_ascii_uppercase());
        statement.push(script, engine, token, span, next.as_deref());
    }
    ranges.extend(statement.range);
    ranges
}

struct Significant {
    token: Token,
    span: Range<usize>,
    after_blank_line: bool,
}

fn significant(script: &str, engine: Engine) -> Vec<Significant> {
    let mut end = 0;
    let mut blank_line = false;
    let mut opened = None;
    let mut significant: Vec<Significant> = Vec::new();
    for token in scan(script, engine) {
        blank_line |= script[end..token.range.start].matches('\n').count() > 1;
        end = token.range.end;
        let text = &script[token.range.clone()];
        let gate = (token.kind == Kind::Comment)
            .then(|| gate(text, engine))
            .flatten();
        match gate {
            Some(Gate::Opens(_)) => {
                opened.get_or_insert(token.range.start);
                continue;
            }
            Some(Gate::Closes) => {
                if let (None, Some(last)) = (opened.take(), significant.last_mut()) {
                    last.span.end = token.range.end;
                }
                continue;
            }
            Some(Gate::MariaDb(_) | Gate::TiDb { .. })
                if effect_of(text, engine) != Effect::Read => {}
            _ if token.kind == Kind::Comment => continue,
            _ => {}
        }
        significant.push(Significant {
            span: opened.take().unwrap_or(token.range.start)..token.range.end,
            after_blank_line: std::mem::take(&mut blank_line),
            token,
        });
    }
    significant
}

const CONTINUATIONS: [&str; 15] = [
    "AND",
    "OR",
    "NOT",
    "WHERE",
    "ORDER",
    "LIMIT",
    "JOIN",
    "INNER",
    "LEFT",
    "RIGHT",
    "CROSS",
    "ON",
    "USING",
    "RETURNING",
    "HAVING",
];

pub fn first_word(script: &str, engine: Engine) -> Option<String> {
    let first = significant(script, engine).into_iter().next()?;
    Some(script[first.token.range].to_ascii_uppercase())
}

pub fn continuation_after(script: &str, engine: Engine, end: usize) -> Option<String> {
    let next = significant(script, engine)
        .into_iter()
        .find(|next| next.span.start >= end)?;
    let word = script[next.token.range].to_ascii_uppercase();
    (next.after_blank_line
        && next.token.kind == Kind::Word
        && CONTINUATIONS.contains(&word.as_str()))
    .then_some(word)
}

pub fn statement_at(script: &str, engine: Engine, cursor: usize) -> Option<Range<usize>> {
    let ranges = script_statements(script, engine);
    let cursor = cursor.min(script.len());
    let next = ranges.iter().position(|range| cursor <= range.end);
    if let Some(index) = next
        && ranges[index].start <= cursor
    {
        return Some(ranges[index].clone());
    }
    let previous = match next {
        Some(index) => index.checked_sub(1),
        None => ranges.len().checked_sub(1),
    }
    .map(|index| ranges[index].clone());
    match previous {
        Some(range) if !script.as_bytes()[range.end..cursor].contains(&b'\n') => Some(range),
        previous => next.map(|index| ranges[index].clone()).or(previous),
    }
}

#[derive(Default)]
struct Statement {
    range: Option<Range<usize>>,
    create: bool,
    header: bool,
    compound: bool,
    entered_block: bool,
    blocks: usize,
    parentheses: usize,
    skip_word: bool,
}

impl Statement {
    fn can_end(&self, engine: Engine) -> bool {
        let inside_rule = engine == Engine::Postgres && self.create && self.parentheses > 0;
        self.blocks == 0 && !inside_rule
    }

    fn can_break(&self, engine: Engine) -> bool {
        let header_without_body =
            self.compound && !self.entered_block && engine != Engine::Postgres;
        self.parentheses == 0 && self.can_end(engine) && !header_without_body
    }

    fn push(
        &mut self,
        script: &str,
        engine: Engine,
        token: &Token,
        span: &Range<usize>,
        next: Option<&str>,
    ) {
        let first = self.range.is_none();
        let start = self.range.as_ref().map_or(span.start, |r| r.start);
        self.range = Some(start..span.end);
        match token.kind {
            Kind::Symbol('(') => {
                self.parentheses += 1;
                self.header = false;
            }
            Kind::Symbol(')') => self.parentheses = self.parentheses.saturating_sub(1),
            Kind::Word => {
                let word = script[token.range.clone()].to_ascii_uppercase();
                if first && word == "CREATE" {
                    self.create = true;
                    self.header = true;
                }
                self.track_header(&word);
                self.track_block(engine, &word, next);
            }
            Kind::Comment | Kind::Quoted | Kind::Semicolon | Kind::Symbol(_) => {}
        }
    }

    fn track_header(&mut self, word: &str) {
        if !self.header {
            return;
        }
        match word {
            "TRIGGER" | "PROCEDURE" | "FUNCTION" | "EVENT" => {
                self.compound = true;
                self.header = false;
            }
            "TABLE" | "VIEW" | "INDEX" => self.header = false,
            _ => {}
        }
    }

    fn track_block(&mut self, engine: Engine, word: &str, next: Option<&str>) {
        if std::mem::take(&mut self.skip_word) || !self.compound {
            return;
        }
        match word {
            "BEGIN" if engine != Engine::Postgres || next == Some("ATOMIC") => {
                self.blocks += 1;
                self.entered_block = true;
            }
            "CASE" if self.blocks > 0 => self.blocks += 1,
            "END" if self.blocks > 0 => match next {
                Some("IF" | "LOOP" | "WHILE" | "REPEAT") => self.skip_word = true,
                Some("CASE") => {
                    self.skip_word = true;
                    self.blocks -= 1;
                }
                _ => self.blocks -= 1,
            },
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(script: &str, engine: Engine) -> Vec<&str> {
        statements(script, engine)
            .into_iter()
            .map(|range| &script[range])
            .collect()
    }

    #[test]
    fn a_statement_keeps_the_wrapper_of_code_a_server_may_skip() {
        for (script, expected) in [
            (
                "select 1;\n/*!99999 delete from t */;\nselect 2",
                vec!["select 1", "/*!99999 delete from t */", "select 2"],
            ),
            (
                "set x = 1 /*!99999 , y = 2 */;",
                vec!["set x = 1 /*!99999 , y = 2 */"],
            ),
            (
                "select 1;\n/*M! delete from t */;",
                vec!["select 1", "/*M! delete from t */"],
            ),
            ("select 1;\n/*M!100616 set @a = 1 */;", vec!["select 1"]),
        ] {
            let found: Vec<&str> = statements(script, Engine::Mysql)
                .into_iter()
                .map(|range| &script[range])
                .collect();
            assert_eq!(found, expected, "{script}");
        }
    }

    #[test]
    fn splits_on_semicolons_and_drops_empty_statements() {
        assert_eq!(
            split(";select 1;\n\n ; select 2 ;;", Engine::Postgres),
            ["select 1", "select 2"]
        );
        assert!(split("  -- only a comment\n/* and another */", Engine::Sqlite).is_empty());
    }

    #[test]
    fn ignores_semicolons_in_quotes_and_comments() {
        for engine in Engine::ALL {
            assert_eq!(
                split(
                    "select ';', \"a;b\", 'it''s;' -- ;\n/* ; */ from t; select 2",
                    engine
                )
                .len(),
                2,
                "{engine:?}"
            );
        }
    }

    #[test]
    fn handles_postgres_dollar_quoting_and_escape_strings() {
        assert_eq!(
            split(
                "create function f() returns int as $$ select 1; $$ language sql; select 2",
                Engine::Postgres
            )
            .len(),
            2
        );
        assert_eq!(
            split(
                "do $body$ begin; $$; end $body$; select $1;",
                Engine::Postgres
            )
            .len(),
            2
        );
        assert_eq!(
            split(r"select E'a\';b'; select 2", Engine::Postgres),
            [r"select E'a\';b'", "select 2"]
        );
        assert_eq!(split(r"select 'a\'; select 2", Engine::Postgres).len(), 2);
        assert_eq!(
            split("select /* a /* b; */ c; */ 1; select 2", Engine::Postgres).len(),
            2
        );
        assert_eq!(split("select a$b$; select 2", Engine::Postgres).len(), 2);
    }

    #[test]
    fn handles_mysql_backticks_escapes_and_hash_comments() {
        assert_eq!(
            split(
                "select `a;b`, 'x\\';y', \"\\\";\" # ;\n from t; select 2",
                Engine::Mysql
            )
            .len(),
            2
        );
        assert_eq!(split("select 1--1; select 2", Engine::Mysql).len(), 2);
    }

    #[test]
    fn keeps_compound_bodies_together() {
        let trigger = "create trigger t after insert on a begin update b set n = case when 1 then 2 end; delete from c; end";
        assert_eq!(
            split(&format!("{trigger}; select 1"), Engine::Sqlite),
            [trigger, "select 1"]
        );
        let procedure = "create procedure p() begin if 1 then select 1; end if; case 1 when 1 then select 2; end case; end";
        assert_eq!(
            split(&format!("{procedure};select 3"), Engine::Mysql),
            [procedure, "select 3"]
        );
        assert_eq!(split("begin; select 1; end;", Engine::Sqlite).len(), 3);
        assert_eq!(
            split("create table event (begin int); select 1", Engine::Mysql).len(),
            2
        );
    }

    #[test]
    fn finds_the_statement_under_the_cursor() {
        let script = "select 1;\nselect 2; \n\nselect 3";
        let at =
            |cursor| statement_at(script, Engine::Postgres, cursor).map(|range| &script[range]);
        assert_eq!(at(0), Some("select 1"));
        assert_eq!(at(9), Some("select 1"));
        assert_eq!(at(10), Some("select 2"));
        assert_eq!(at(20), Some("select 2"));
        assert_eq!(at(21), Some("select 3"));
        assert_eq!(at(script.len()), Some("select 3"));
        assert_eq!(at(999), Some("select 3"));
        assert_eq!(statement_at("  ", Engine::Postgres, 1), None);
    }

    #[test]
    fn a_blank_line_ends_a_statement_in_the_editor_but_not_on_the_wire() {
        let split = |script: &'static str, engine| -> Vec<&'static str> {
            script_statements(script, engine)
                .into_iter()
                .map(|range| &script[range])
                .collect()
        };
        let script = "select 1\n\nselect 2\n-- note\nfrom t\n\n-- tail\n\nselect 3";
        assert_eq!(
            split(script, Engine::Postgres),
            ["select 1", "select 2\n-- note\nfrom t", "select 3"]
        );
        assert_eq!(statements(script, Engine::Postgres).len(), 1);
        assert_eq!(split("select 1\r\n  \r\nselect 2", Engine::Sqlite).len(), 2);
        for kept in [
            "select 'a\n\nb'",
            "select 1 /* a\n\nb */ + 1",
            "select (\n\n1\n\n)",
            "do $$ begin\n\nend $$",
        ] {
            assert_eq!(split(kept, Engine::Postgres), [kept]);
        }
        let trigger = "create trigger t after insert on a\n\nbegin\n\n delete from c;\n\nend";
        assert_eq!(split(trigger, Engine::Sqlite), [trigger]);
        assert_eq!(
            split(
                "create function f() returns int language sql as $$ select 1 $$\n\nselect f()",
                Engine::Postgres
            )
            .len(),
            2
        );
        let script = "select 1\n\nselect 2";
        assert_eq!(
            statement_at(script, Engine::Mysql, 3).map(|range| &script[range]),
            Some("select 1")
        );
        assert_eq!(
            statement_at(script, Engine::Mysql, script.len()).map(|range| &script[range]),
            Some("select 2")
        );
    }

    #[test]
    fn reports_a_block_that_reads_as_the_rest_of_the_statement() {
        let after = |script: &str| {
            let range = script_statements(script, Engine::Postgres)[0].clone();
            continuation_after(script, Engine::Postgres, range.end)
        };
        assert_eq!(
            after("delete from t where a = 1\n\n  and b = 2"),
            Some("AND".into())
        );
        assert_eq!(
            after("update t set a = 1\n\n-- only mine\nwhere id = 2"),
            Some("WHERE".into())
        );
        assert_eq!(after("delete from t where a = 1\n\nselect 1"), None);
        assert_eq!(after("delete from t where a = 1;\n\nand b = 2"), None);
        assert_eq!(after("delete from t\nwhere a = 1"), None);
    }

    #[test]
    fn survives_unterminated_input() {
        for script in [
            "select 'abc",
            "select /* abc",
            "select $$ abc",
            "select \"",
            "`",
        ] {
            for engine in Engine::ALL {
                statements(script, engine);
            }
        }
    }
}
