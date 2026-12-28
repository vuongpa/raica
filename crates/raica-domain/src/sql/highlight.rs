use std::ops::Range;

use super::lex::{Kind, Token, scan};
use crate::Dialect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenClass {
    Keyword,
    String,
    Number,
    Comment,
    Identifier,
    Operator,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub class: TokenClass,
}

const KEYWORDS: &str = "ADD ALL ALTER ANALYZE AND ANY AS ASC BEGIN BETWEEN BIGINT BLOB BOOLEAN BY CALL CASCADE CASE CAST CHAR CHECK COLUMN COMMIT CONSTRAINT CREATE CROSS CURRENT_DATE CURRENT_TIME CURRENT_TIMESTAMP DATABASE DATE DECIMAL DECLARE DEFAULT DELETE DESC DISTINCT DOUBLE DROP ELSE END EXCEPT EXISTS EXPLAIN FALSE FETCH FLOAT FOR FOREIGN FROM FULL FUNCTION GRANT GROUP HAVING IF IN INDEX INNER INSERT INT INTEGER INTERSECT INTERVAL INTO IS JOIN JSON KEY LEFT LIKE LIMIT NATURAL NOT NULL NUMERIC OFFSET ON OR ORDER OUTER OVER PARTITION PRIMARY PROCEDURE REAL RECURSIVE REFERENCES RELEASE RENAME REPLACE RESTRICT REVOKE RIGHT ROLLBACK SAVEPOINT SCHEMA SELECT SET SMALLINT TABLE TEMPORARY TEXT THEN TIME TIMESTAMP TO TRANSACTION TRIGGER TRUE TRUNCATE UNION UNIQUE UPDATE USING VALUES VARCHAR VIEW WHEN WHERE WINDOW WITH";

const POSTGRES_KEYWORDS: &str = "ARRAY ATOMIC BIGSERIAL BYTEA CONCURRENTLY CONFLICT COPY DO ENUM EXTENSION ILIKE JSONB LANGUAGE LATERAL MATERIALIZED NOTHING ONLY RETURNING SEQUENCE SERIAL SHOW SIMILAR TIMESTAMPTZ TYPE UUID VACUUM";

const MYSQL_KEYWORDS: &str = "AUTO_INCREMENT CHANGE DATABASES DATETIME DELIMITER DESCRIBE DUPLICATE ENGINE ENUM IGNORE KILL LOCK LONGTEXT MEDIUMINT MODIFY REGEXP SHOW STRAIGHT_JOIN TABLES TINYINT UNLOCK UNSIGNED USE";

const SQLITE_KEYWORDS: &str = "ABORT ATTACH AUTOINCREMENT CONFLICT DETACH GLOB PRAGMA REINDEX RETURNING ROWID STRICT VACUUM WITHOUT";

const ORACLE_KEYWORDS: &str = "BINARY_DOUBLE BINARY_FLOAT BINARY_INTEGER BLOB BODY CLOB CONNECT CURSOR DECODE DUAL ELSIF EXCEPTION EXECUTE FLASHBACK IMMEDIATE LEVEL LONG LOOP MINUS NCHAR NOCOPY NUMBER NVARCHAR2 NVL PACKAGE PIVOT PLS_INTEGER PRAGMA PRIOR PURGE RAW RETURN ROWID ROWNUM SEQUENCE SIBLINGS START SYNONYM SYS_CONNECT_BY_PATH SYSDATE SYSTIMESTAMP TYPE UNPIVOT UROWID VARCHAR2 XMLTYPE";

pub fn highlight(script: &str, dialect: Dialect) -> Vec<Span> {
    Highlighter {
        script,
        dialect,
        spans: Vec::new(),
        covered: 0,
    }
    .run()
}

struct Highlighter<'a> {
    script: &'a str,
    dialect: Dialect,
    spans: Vec<Span>,
    covered: usize,
}

impl Highlighter<'_> {
    fn run(mut self) -> Vec<Span> {
        let mut previous: Option<Token> = None;
        for token in scan(self.script, self.dialect) {
            if token.range.start >= self.covered {
                self.classify(&token, previous.as_ref());
            }
            previous = Some(token);
        }
        self.spans
    }

    fn classify(&mut self, token: &Token, previous: Option<&Token>) {
        let text = &self.script[token.range.clone()];
        let range = token.range.clone();
        match token.kind {
            Kind::Comment => self.push(range, TokenClass::Comment),
            Kind::Quoted => {
                let class = self.quoted(text);
                self.push(range, class);
            }
            Kind::Word if text.starts_with(|c: char| c.is_ascii_digit()) => {
                self.number(range.start)
            }
            Kind::Word => {
                let qualified = previous.is_some_and(|p| p.kind == Kind::Symbol('.'));
                let class = if !qualified && self.is_keyword(text) {
                    TokenClass::Keyword
                } else {
                    TokenClass::Identifier
                };
                self.push(range, class);
            }
            Kind::Symbol('.') => {
                let fraction = self.script[range.end..].starts_with(|c: char| c.is_ascii_digit());
                let qualifies = previous.is_some_and(|p| {
                    matches!(p.kind, Kind::Word | Kind::Quoted) && p.range.end == range.start
                });
                if fraction && !qualifies {
                    self.number(range.start);
                }
            }
            Kind::Symbol(c) if "=<>!+-*/%|&^~:".contains(c) => self.operator(range),
            Kind::Semicolon | Kind::Symbol(_) => {}
        }
    }

    fn push(&mut self, range: Range<usize>, class: TokenClass) {
        self.covered = range.end;
        self.spans.push(Span { range, class });
    }

    fn operator(&mut self, range: Range<usize>) {
        match self.spans.last_mut() {
            Some(last) if last.class == TokenClass::Operator && last.range.end == range.start => {
                last.range.end = range.end;
                self.covered = range.end;
            }
            _ => self.push(range, TokenClass::Operator),
        }
    }

    fn number(&mut self, start: usize) {
        let bytes = self.script.as_bytes();
        let digits = |mut at: usize| {
            while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                at += 1;
            }
            at
        };
        let mut end = digits(start);
        if bytes[start..].starts_with(b"0x") || bytes[start..].starts_with(b"0X") {
            end = start + 2;
            while bytes.get(end).is_some_and(u8::is_ascii_hexdigit) {
                end += 1;
            }
        } else {
            if bytes.get(end) == Some(&b'.') {
                end = digits(end + 1);
            }
            if matches!(bytes.get(end), Some(b'e' | b'E')) {
                let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
                if bytes.get(end + 1 + sign).is_some_and(u8::is_ascii_digit) {
                    end = digits(end + 1 + sign);
                }
            }
        }
        self.push(start..end, TokenClass::Number);
    }

    fn quoted(&self, text: &str) -> TokenClass {
        match text.chars().next() {
            Some('"') if self.dialect.rules().double_quoted_strings => TokenClass::String,
            Some('"' | '`' | '[') => TokenClass::Identifier,
            _ => TokenClass::String,
        }
    }

    fn is_keyword(&self, word: &str) -> bool {
        let extra = match self.dialect {
            Dialect::Postgres => POSTGRES_KEYWORDS,
            Dialect::Mysql => MYSQL_KEYWORDS,
            Dialect::Sqlite => SQLITE_KEYWORDS,
            Dialect::Oracle => ORACLE_KEYWORDS,
            Dialect::Mongo | Dialect::Redis => "",
        };
        KEYWORDS
            .split(' ')
            .chain(extra.split(' '))
            .any(|keyword| keyword.eq_ignore_ascii_case(word))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TokenClass::*;

    fn classes(script: &str, dialect: Dialect) -> Vec<(&str, TokenClass)> {
        highlight(script, dialect)
            .into_iter()
            .map(|span| (&script[span.range], span.class))
            .collect()
    }

    #[test]
    fn classifies_a_statement() {
        assert_eq!(
            classes(
                "SELECT t.order, \"Name\" FROM t -- c\nWHERE a>=1.5e-3 AND b <> 'x';",
                Dialect::Postgres
            ),
            [
                ("SELECT", Keyword),
                ("t", Identifier),
                ("order", Identifier),
                ("\"Name\"", Identifier),
                ("FROM", Keyword),
                ("t", Identifier),
                ("-- c", Comment),
                ("WHERE", Keyword),
                ("a", Identifier),
                (">=", Operator),
                ("1.5e-3", Number),
                ("AND", Keyword),
                ("b", Identifier),
                ("<>", Operator),
                ("'x'", String),
            ]
        );
    }

    #[test]
    fn follows_the_engine() {
        assert_eq!(
            classes("\"a\" `b` # c", Dialect::Mysql),
            [("\"a\"", String), ("`b`", Identifier), ("# c", Comment)]
        );
        assert_eq!(classes("pragma", Dialect::Sqlite), [("pragma", Keyword)]);
        assert_eq!(
            classes("pragma", Dialect::Postgres),
            [("pragma", Identifier)]
        );
        assert_eq!(
            classes(".5 + 0xFF", Dialect::Sqlite),
            [(".5", Number), ("+", Operator), ("0xFF", Number)]
        );
        assert_eq!(
            classes("$$ a; $$ $1", Dialect::Postgres),
            [("$$ a; $$", String), ("1", Number)]
        );
    }

    #[test]
    fn spans_stay_ordered_and_on_character_boundaries() {
        for script in [
            "select 'é",
            "/* ü",
            "1.é",
            "/*!50000 select 1 */",
            "\"",
            "ünï.1",
            "1e",
            "..1",
        ] {
            for dialect in Dialect::ALL {
                let mut end = 0;
                for span in highlight(script, dialect) {
                    assert!(span.range.start >= end, "{script}");
                    assert!(script.get(span.range.clone()).is_some(), "{script}");
                    end = span.range.end;
                }
            }
        }
    }

    #[test]
    fn highlights_oracle_keywords_and_quoted_text() {
        assert_eq!(
            classes(
                "select q'[a;b]', N'x', \"dual\" from dual -- c",
                Dialect::Oracle
            ),
            [
                ("select", Keyword),
                ("q'[a;b]'", String),
                ("N'x'", String),
                ("\"dual\"", Identifier),
                ("from", Keyword),
                ("dual", Keyword),
                ("-- c", Comment),
            ]
        );
    }

    #[test]
    fn mongo_and_redis_highlight_spans_without_sql_keywords_or_comments() {
        for (dialect, script) in [
            (Dialect::Mongo, r#"{"collection":"users","filter":{"a":1}}"#),
            (
                Dialect::Redis,
                "GET key \"a;b\" # not a comment\nSET key value",
            ),
        ] {
            let spans = highlight(script, dialect);
            assert!(!spans.is_empty(), "{dialect:?}");
            let mut end = 0;
            for span in spans {
                assert!(span.range.start >= end, "{dialect:?} {script}");
                assert!(script.get(span.range.clone()).is_some(), "{dialect:?}");
                assert_ne!(span.class, Comment, "{dialect:?}");
                end = span.range.end;
            }
        }
    }
}
