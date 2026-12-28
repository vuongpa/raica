use std::ops::Range;

use super::{
    effect::{Effect, effect_of},
    lex::{Gate, Kind, Token, gate, scan},
};
use crate::Dialect;

pub fn statements(script: &str, dialect: Dialect) -> Vec<Range<usize>> {
    match dialect {
        Dialect::Mongo => super::mongo::mongo_statements(script),
        Dialect::Redis => super::redis::redis_statements(script),
        _ => split(script, dialect, false),
    }
}

pub fn script_statements(script: &str, dialect: Dialect) -> Vec<Range<usize>> {
    match dialect {
        Dialect::Mongo => super::mongo::mongo_statements(script),
        Dialect::Redis => super::redis::redis_statements(script),
        _ => split(script, dialect, true),
    }
}

fn split(script: &str, dialect: Dialect, at_blank_lines: bool) -> Vec<Range<usize>> {
    let tokens = significant(script, dialect);
    let mut ranges = Vec::new();
    let mut statement = Statement::default();
    for (index, significant) in tokens.iter().enumerate() {
        let Significant {
            token,
            span,
            after_blank_line,
        } = significant;
        if at_blank_lines && *after_blank_line && statement.can_break(dialect) {
            ranges.extend(std::mem::take(&mut statement).range);
        }
        if token.kind == Kind::Semicolon && statement.can_end(dialect) {
            ranges.extend(std::mem::take(&mut statement).range);
            continue;
        }
        let next = tokens
            .get(index + 1)
            .map(|next| script[next.token.range.clone()].to_ascii_uppercase());
        statement.push(script, dialect, token, span, next.as_deref());
    }
    ranges.extend(statement.range);
    ranges
}

struct Significant {
    token: Token,
    span: Range<usize>,
    after_blank_line: bool,
}

fn significant(script: &str, dialect: Dialect) -> Vec<Significant> {
    let mut end = 0;
    let mut blank_line = false;
    let mut opened = None;
    let mut significant: Vec<Significant> = Vec::new();
    for token in scan(script, dialect) {
        blank_line |= script[end..token.range.start].matches('\n').count() > 1;
        end = token.range.end;
        let text = &script[token.range.clone()];
        let gate = (token.kind == Kind::Comment)
            .then(|| gate(text, dialect))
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
                if effect_of(text, dialect) != Effect::Read => {}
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

pub fn first_word(script: &str, dialect: Dialect) -> Option<String> {
    let first = significant(script, dialect).into_iter().next()?;
    Some(script[first.token.range].to_ascii_uppercase())
}

pub fn continuation_after(script: &str, dialect: Dialect, end: usize) -> Option<String> {
    let next = significant(script, dialect)
        .into_iter()
        .find(|next| next.span.start >= end)?;
    let word = script[next.token.range].to_ascii_uppercase();
    (next.after_blank_line
        && next.token.kind == Kind::Word
        && CONTINUATIONS.contains(&word.as_str()))
    .then_some(word)
}

pub fn statement_at(script: &str, dialect: Dialect, cursor: usize) -> Option<Range<usize>> {
    let ranges = script_statements(script, dialect);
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
    awaiting_begin: bool,
    package_body: bool,
    subprograms: usize,
}

impl Statement {
    fn can_end(&self, dialect: Dialect) -> bool {
        let inside_rule = dialect.rules().rule_action_lists && self.create && self.parentheses > 0;
        self.blocks == 0 && !inside_rule
    }

    fn can_break(&self, dialect: Dialect) -> bool {
        let header_without_body =
            self.compound && !self.entered_block && dialect.rules().begin_bodies;
        self.parentheses == 0 && self.can_end(dialect) && !header_without_body
    }

    fn push(
        &mut self,
        script: &str,
        dialect: Dialect,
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
                if first {
                    if word == "CREATE" {
                        self.create = true;
                        self.header = true;
                    } else if dialect == Dialect::Oracle && word == "DECLARE" {
                        self.compound = true;
                        self.blocks = 1;
                        self.awaiting_begin = true;
                    } else if dialect == Dialect::Oracle && word == "BEGIN" {
                        self.compound = true;
                    }
                }
                self.track_header(dialect, &word, next);
                self.track_block(dialect, &word, next);
            }
            Kind::Comment | Kind::Quoted | Kind::Semicolon | Kind::Symbol(_) => {}
        }
    }

    fn track_header(&mut self, dialect: Dialect, word: &str, next: Option<&str>) {
        if !self.header {
            return;
        }
        match word {
            "TRIGGER" | "PROCEDURE" | "FUNCTION" | "EVENT" => {
                self.compound = true;
                self.header = false;
            }
            "PACKAGE" if dialect == Dialect::Oracle => {
                self.compound = true;
                self.header = false;
                self.blocks = 1;
                self.package_body = next == Some("BODY");
            }
            "TABLE" | "VIEW" | "INDEX" | "TYPE" => self.header = false,
            _ => {}
        }
    }

    fn track_block(&mut self, dialect: Dialect, word: &str, next: Option<&str>) {
        if std::mem::take(&mut self.skip_word) || !self.compound {
            return;
        }
        if dialect == Dialect::Oracle
            && self.package_body
            && self.blocks == 1
            && matches!(word, "PROCEDURE" | "FUNCTION")
        {
            self.subprograms += 1;
            return;
        }
        match word {
            "BEGIN" if dialect.rules().begin_bodies || next == Some("ATOMIC") => {
                if self.awaiting_begin {
                    self.awaiting_begin = false;
                } else if dialect == Dialect::Oracle
                    && self.package_body
                    && self.blocks == 1
                    && self.subprograms > 0
                {
                    self.subprograms -= 1;
                    self.blocks += 1;
                } else if dialect == Dialect::Oracle && self.package_body && self.blocks == 1 {
                    self.entered_block = true;
                    return;
                } else {
                    self.blocks += 1;
                }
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

    fn split(script: &str, dialect: Dialect) -> Vec<&str> {
        statements(script, dialect)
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
            let found: Vec<&str> = statements(script, Dialect::Mysql)
                .into_iter()
                .map(|range| &script[range])
                .collect();
            assert_eq!(found, expected, "{script}");
        }
    }

    #[test]
    fn splits_on_semicolons_and_drops_empty_statements() {
        assert_eq!(
            split(";select 1;\n\n ; select 2 ;;", Dialect::Postgres),
            ["select 1", "select 2"]
        );
        assert!(split("  -- only a comment\n/* and another */", Dialect::Sqlite).is_empty());
    }

    #[test]
    fn ignores_semicolons_in_quotes_and_comments() {
        for dialect in [
            Dialect::Postgres,
            Dialect::Mysql,
            Dialect::Sqlite,
            Dialect::Oracle,
        ] {
            assert_eq!(
                split(
                    "select ';', \"a;b\", 'it''s;' -- ;\n/* ; */ from t; select 2",
                    dialect
                )
                .len(),
                2,
                "{dialect:?}"
            );
        }
    }

    #[test]
    fn handles_postgres_dollar_quoting_and_escape_strings() {
        assert_eq!(
            split(
                "create function f() returns int as $$ select 1; $$ language sql; select 2",
                Dialect::Postgres
            )
            .len(),
            2
        );
        assert_eq!(
            split(
                "do $body$ begin; $$; end $body$; select $1;",
                Dialect::Postgres
            )
            .len(),
            2
        );
        assert_eq!(
            split(r"select E'a\';b'; select 2", Dialect::Postgres),
            [r"select E'a\';b'", "select 2"]
        );
        assert_eq!(split(r"select 'a\'; select 2", Dialect::Postgres).len(), 2);
        assert_eq!(
            split("select /* a /* b; */ c; */ 1; select 2", Dialect::Postgres).len(),
            2
        );
        assert_eq!(split("select a$b$; select 2", Dialect::Postgres).len(), 2);
    }

    #[test]
    fn handles_mysql_backticks_escapes_and_hash_comments() {
        assert_eq!(
            split(
                "select `a;b`, 'x\\';y', \"\\\";\" # ;\n from t; select 2",
                Dialect::Mysql
            )
            .len(),
            2
        );
        assert_eq!(split("select 1--1; select 2", Dialect::Mysql).len(), 2);
    }

    #[test]
    fn keeps_compound_bodies_together() {
        let trigger = "create trigger t after insert on a begin update b set n = case when 1 then 2 end; delete from c; end";
        assert_eq!(
            split(&format!("{trigger}; select 1"), Dialect::Sqlite),
            [trigger, "select 1"]
        );
        let procedure = "create procedure p() begin if 1 then select 1; end if; case 1 when 1 then select 2; end case; end";
        assert_eq!(
            split(&format!("{procedure};select 3"), Dialect::Mysql),
            [procedure, "select 3"]
        );
        assert_eq!(split("begin; select 1; end;", Dialect::Sqlite).len(), 3);
        assert_eq!(
            split("create table event (begin int); select 1", Dialect::Mysql).len(),
            2
        );
    }

    #[test]
    fn finds_the_statement_under_the_cursor() {
        let script = "select 1;\nselect 2; \n\nselect 3";
        let at =
            |cursor| statement_at(script, Dialect::Postgres, cursor).map(|range| &script[range]);
        assert_eq!(at(0), Some("select 1"));
        assert_eq!(at(9), Some("select 1"));
        assert_eq!(at(10), Some("select 2"));
        assert_eq!(at(20), Some("select 2"));
        assert_eq!(at(21), Some("select 3"));
        assert_eq!(at(script.len()), Some("select 3"));
        assert_eq!(at(999), Some("select 3"));
        assert_eq!(statement_at("  ", Dialect::Postgres, 1), None);
    }

    #[test]
    fn a_blank_line_ends_a_statement_in_the_editor_but_not_on_the_wire() {
        let split = |script: &'static str, dialect| -> Vec<&'static str> {
            script_statements(script, dialect)
                .into_iter()
                .map(|range| &script[range])
                .collect()
        };
        let script = "select 1\n\nselect 2\n-- note\nfrom t\n\n-- tail\n\nselect 3";
        assert_eq!(
            split(script, Dialect::Postgres),
            ["select 1", "select 2\n-- note\nfrom t", "select 3"]
        );
        assert_eq!(statements(script, Dialect::Postgres).len(), 1);
        assert_eq!(
            split("select 1\r\n  \r\nselect 2", Dialect::Sqlite).len(),
            2
        );
        for kept in [
            "select 'a\n\nb'",
            "select 1 /* a\n\nb */ + 1",
            "select (\n\n1\n\n)",
            "do $$ begin\n\nend $$",
        ] {
            assert_eq!(split(kept, Dialect::Postgres), [kept]);
        }
        let trigger = "create trigger t after insert on a\n\nbegin\n\n delete from c;\n\nend";
        assert_eq!(split(trigger, Dialect::Sqlite), [trigger]);
        assert_eq!(
            split(
                "create function f() returns int language sql as $$ select 1 $$\n\nselect f()",
                Dialect::Postgres
            )
            .len(),
            2
        );
        let script = "select 1\n\nselect 2";
        assert_eq!(
            statement_at(script, Dialect::Mysql, 3).map(|range| &script[range]),
            Some("select 1")
        );
        assert_eq!(
            statement_at(script, Dialect::Mysql, script.len()).map(|range| &script[range]),
            Some("select 2")
        );
    }

    #[test]
    fn reports_a_block_that_reads_as_the_rest_of_the_statement() {
        let after = |script: &str| {
            let range = script_statements(script, Dialect::Postgres)[0].clone();
            continuation_after(script, Dialect::Postgres, range.end)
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
            for dialect in Dialect::ALL {
                statements(script, dialect);
            }
        }
    }

    #[test]
    fn splits_oracle_plsql_blocks_as_one_unit() {
        for (script, expected) in [
            (
                "select 1 from dual; select 2 from dual",
                vec!["select 1 from dual", "select 2 from dual"],
            ),
            (
                "begin insert into t values (1); update t set a = 1; end; select 3 from dual",
                vec![
                    "begin insert into t values (1); update t set a = 1; end",
                    "select 3 from dual",
                ],
            ),
            (
                "declare v number; begin v := 1; if v > 0 then delete from t; end if; end; select 1 from dual",
                vec![
                    "declare v number; begin v := 1; if v > 0 then delete from t; end if; end",
                    "select 1 from dual",
                ],
            ),
            (
                "create or replace procedure p is begin delete from t; end; select 2 from dual",
                vec![
                    "create or replace procedure p is begin delete from t; end",
                    "select 2 from dual",
                ],
            ),
            (
                "create or replace function f return number is begin return 1; end; select 2 from dual",
                vec![
                    "create or replace function f return number is begin return 1; end",
                    "select 2 from dual",
                ],
            ),
            (
                "create or replace trigger tr before insert on t begin :new.a := 1; end; select 2 from dual",
                vec![
                    "create or replace trigger tr before insert on t begin :new.a := 1; end",
                    "select 2 from dual",
                ],
            ),
            (
                "create or replace package p is procedure q; function f return number; end; select 2 from dual",
                vec![
                    "create or replace package p is procedure q; function f return number; end",
                    "select 2 from dual",
                ],
            ),
            (
                "create or replace package body p is procedure q is begin delete from t; end; begin update u set a = 1; end; select 2 from dual",
                vec![
                    "create or replace package body p is procedure q is begin delete from t; end; begin update u set a = 1; end",
                    "select 2 from dual",
                ],
            ),
            (
                "create or replace package body p is procedure q is begin delete from t; end; end; select 2 from dual",
                vec![
                    "create or replace package body p is procedure q is begin delete from t; end; end",
                    "select 2 from dual",
                ],
            ),
        ] {
            assert_eq!(split(script, Dialect::Oracle), expected, "{script}");
        }
    }

    #[test]
    fn handles_oracle_sqlplus_slash_and_quotes_safely() {
        assert_eq!(
            split("select 1 from dual\n/\nselect 2 from dual", Dialect::Oracle),
            ["select 1 from dual", "select 2 from dual"]
        );
        assert_eq!(
            split(
                "begin delete from t; end;\n/\nselect 2 from dual",
                Dialect::Oracle
            ),
            ["begin delete from t; end", "select 2 from dual"]
        );
        assert_eq!(
            split(
                "select q'[; delete from t]', 'it''s;', \"a;b\" from dual; select 2 from dual",
                Dialect::Oracle
            )
            .len(),
            2
        );
        assert_eq!(split("select 1 / 2 from dual", Dialect::Oracle).len(), 1);
        assert_eq!(split("select 1\n/\n2 from dual", Dialect::Oracle).len(), 2);
        for script in [
            "select q'[abc",
            "select q'!abc",
            "begin end",
            "declare begin",
            "create package p is",
            "select 1 -- ;\n",
            "select 1 /* ;",
        ] {
            statements(script, Dialect::Oracle);
        }
    }

    #[test]
    fn splits_redis_scripts_by_line_without_breaking_quoted_text() {
        let script = "GET \"a b\"\n\n# note\r\n  SET x 'y;z'  \n";
        let found: Vec<&str> = statements(script, Dialect::Redis)
            .into_iter()
            .map(|range| &script[range])
            .collect();
        assert_eq!(found, ["GET \"a b\"", "SET x 'y;z'"]);
        assert_eq!(
            first_word("  get key", Dialect::Redis).as_deref(),
            Some("GET")
        );
        let text = "GET a\nGET b";
        assert_eq!(
            statement_at(text, Dialect::Redis, 4).map(|range| &text[range]),
            Some("GET a")
        );
        assert_eq!(
            statement_at(text, Dialect::Redis, 7).map(|range| &text[range]),
            Some("GET b")
        );
    }

    #[test]
    fn keeps_a_mongo_statement_as_one_unit() {
        for script in [
            r#"{"collection":"c"}"#,
            "  {\"collection\":\"c\"}\n",
            r#"{"collection":"c"}
{"collection":"d"}"#,
        ] {
            assert_eq!(statements(script, Dialect::Mongo).len(), 1, "{script}");
        }
        assert!(statements("  \n  ", Dialect::Mongo).is_empty());
    }

    #[test]
    fn blank_lines_keep_an_oracle_plsql_block_together() {
        let script = "begin\n\ndelete from t;\n\nend;\n\nselect 1 from dual";
        let found: Vec<&str> = script_statements(script, Dialect::Oracle)
            .into_iter()
            .map(|range| &script[range])
            .collect();
        assert_eq!(
            found,
            ["begin\n\ndelete from t;\n\nend", "select 1 from dual"]
        );
    }
}
