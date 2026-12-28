use std::ops::Range;

use super::{
    lex::{Kind, Token, scan},
    split::script_statements,
};
use crate::{Dialect, KeywordCase};

const WIDTH: usize = 80;
const INDENT: &str = "  ";
const DEEPEST_LAYOUT: usize = 32;

const RESERVED: &str = "ADD ALL ALTER ANALYZE AND AS ASC BETWEEN BIGINT BLOB BY CALL CASCADE CASE \
    CHANGE CHAR CHECK COLUMN CONSTRAINT CREATE CROSS CURRENT_DATE CURRENT_TIME CURRENT_TIMESTAMP \
    DATABASE DECIMAL DECLARE DEFAULT DELETE DESC DISTINCT DOUBLE DROP ELSE EXCEPT EXISTS EXPLAIN \
    FALSE FETCH FLOAT FOR FOREIGN FROM GRANT GROUP HAVING IF IGNORE IN INDEX INNER INSERT INT \
    INTEGER INTERSECT INTERVAL INTO IS JOIN KEY LEFT LIKE LIMIT LOCK NATURAL NOT NULL NUMERIC ON \
    OR ORDER OUTER OVER PARTITION PRIMARY PROCEDURE REAL RECURSIVE REFERENCES RELEASE RENAME \
    REPLACE RESTRICT REVOKE RIGHT SCHEMA SELECT SET SHOW SMALLINT TABLE THEN TO TRIGGER TRUE UNION \
    UNIQUE UNSIGNED UPDATE USE USING VALUES VARCHAR WHEN WHERE WINDOW WITH";

const RESERVED_OUTSIDE_MYSQL: &str = "ANY BEGIN COMMIT CONFLICT DO END FULL ILIKE LATERAL \
    NOTHING OFFSET ONLY RETURNING ROLLBACK SAVEPOINT VIEW";

const UNAMBIGUOUS_IN_PLACE: [&str; 3] = ["END", "OFFSET", "VIEW"];

const JOIN_MODIFIERS: [&str; 6] = ["CROSS", "FULL", "INNER", "LEFT", "NATURAL", "RIGHT"];

const QUERY_HEADS: [&str; 8] = [
    "DELETE", "EXPLAIN", "INSERT", "REPLACE", "SELECT", "UPDATE", "VALUES", "WITH",
];

pub fn format_sql(
    script: &str,
    dialect: Dialect,
    within: Range<usize>,
    case: KeywordCase,
) -> Option<String> {
    if matches!(dialect, Dialect::Oracle | Dialect::Mongo | Dialect::Redis) {
        return None;
    }
    let tokens = scan(script, dialect);
    let newline = if script.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut edits = Vec::new();
    for statement in script_statements(script, dialect) {
        let first = tokens.partition_point(|token| token.range.start < statement.start);
        let last = tokens.partition_point(|token| token.range.start < statement.end);
        let mut layout = Layout::new(script, dialect, &tokens[first..last]);
        layout.arrange();
        layout.render(&within, newline, case, &mut edits);
    }
    let mut formatted = String::new();
    let mut copied = 0;
    for (range, text) in edits {
        formatted.push_str(&script[copied..range.start]);
        formatted.push_str(&text);
        copied = range.end;
    }
    formatted.push_str(&script[copied..]);
    same_statements(script, &formatted, dialect).then_some(formatted)
}

pub fn position_after_formatting(before: &str, after: &str, offset: usize) -> usize {
    let head = &before[..offset];
    let passed = head.chars().filter(|c| !c.is_whitespace()).count();
    let Some(last) = passed.checked_sub(1) else {
        return 0;
    };
    let end = after
        .char_indices()
        .filter(|(_, c)| !c.is_whitespace())
        .nth(last)
        .map_or(after.len(), |(at, c)| at + c.len_utf8());
    if !head.ends_with(char::is_whitespace) {
        return end;
    }
    after.len() - after[end..].trim_start().len()
}

fn listed(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|known| known == word)
}

fn may_change_case(word: &str) -> bool {
    listed(RESERVED, word)
        || listed(RESERVED_OUTSIDE_MYSQL, word)
        || UNAMBIGUOUS_IN_PLACE.contains(&word)
}

#[derive(PartialEq, Eq)]
struct Atom {
    kind: Kind,
    text: String,
    glued: Option<bool>,
    on_new_line: Option<bool>,
}

fn atoms(script: &str, dialect: Dialect) -> (Vec<Atom>, Vec<Range<usize>>) {
    let tokens = scan(script, dialect);
    let statements: Vec<Range<usize>> = script_statements(script, dialect)
        .into_iter()
        .map(|statement| {
            tokens.partition_point(|token| token.range.start < statement.start)
                ..tokens.partition_point(|token| token.range.start < statement.end)
        })
        .collect();
    let atoms = tokens
        .iter()
        .enumerate()
        .map(|(index, token)| {
            let raw = &script[token.range.clone()];
            let upper = raw.to_ascii_uppercase();
            let folds = token.kind == Kind::Word && may_change_case(&upper);
            let previous = index.checked_sub(1).map(|index| &tokens[index]);
            let glued = previous
                .filter(|previous| !separable(previous.kind, token.kind))
                .map(|previous| previous.range.end == token.range.start);
            let on_new_line = previous
                .filter(|previous| previous.kind == Kind::Quoted && token.kind == Kind::Quoted)
                .map(|previous| script[previous.range.end..token.range.start].contains('\n'));
            Atom {
                kind: token.kind,
                text: if folds { upper } else { raw.to_string() },
                glued,
                on_new_line,
            }
        })
        .collect();
    (atoms, statements)
}

fn separable(previous: Kind, next: Kind) -> bool {
    matches!(previous, Kind::Semicolon | Kind::Symbol('(' | ')' | ','))
        || matches!(next, Kind::Semicolon | Kind::Symbol(')' | ','))
}

fn same_statements(before: &str, after: &str, dialect: Dialect) -> bool {
    atoms(before, dialect) == atoms(after, dialect)
}

struct Layout<'a> {
    script: &'a str,
    dialect: Dialect,
    tokens: &'a [Token],
    words: Vec<String>,
    closes: Vec<usize>,
    breaks: Vec<Option<usize>>,
    keeps_lines: bool,
}

impl<'a> Layout<'a> {
    fn new(script: &'a str, dialect: Dialect, tokens: &'a [Token]) -> Self {
        let words: Vec<String> = tokens
            .iter()
            .map(|token| match token.kind {
                Kind::Word => script[token.range.clone()].to_ascii_uppercase(),
                _ => String::new(),
            })
            .collect();
        let mut closes = vec![tokens.len(); tokens.len()];
        let mut open = Vec::new();
        for (index, token) in tokens.iter().enumerate() {
            match token.kind {
                Kind::Symbol('(') => open.push(index),
                Kind::Symbol(')') => {
                    if let Some(opened) = open.pop() {
                        closes[opened] = index;
                    }
                }
                _ => {}
            }
        }
        let creates = words.first().is_some_and(|word| word == "CREATE");
        let routine = creates && words.iter().any(|word| word == "BEGIN");
        let compound = tokens.iter().any(|token| token.kind == Kind::Semicolon);
        Self {
            script,
            dialect,
            breaks: vec![None; tokens.len()],
            tokens,
            words,
            closes,
            keeps_lines: routine || compound,
        }
    }

    fn text(&self, index: usize) -> &'a str {
        &self.script[self.tokens[index].range.clone()]
    }

    fn is(&self, index: usize, symbol: char) -> bool {
        self.tokens
            .get(index)
            .is_some_and(|token| token.kind == Kind::Symbol(symbol))
    }

    fn word(&self, index: usize) -> &str {
        self.words.get(index).map_or("", String::as_str)
    }

    fn previous(&self, index: usize) -> Option<usize> {
        (0..index)
            .rev()
            .find(|at| self.tokens[*at].kind != Kind::Comment)
    }

    fn next(&self, index: usize) -> Option<usize> {
        (index + 1..self.tokens.len()).find(|at| self.tokens[*at].kind != Kind::Comment)
    }

    fn word_before(&self, index: usize) -> &str {
        self.previous(index).map_or("", |at| self.word(at))
    }

    fn word_after(&self, index: usize) -> &str {
        self.next(index).map_or("", |at| self.word(at))
    }

    fn level(&self, range: Range<usize>) -> Vec<usize> {
        let mut level = Vec::new();
        let mut index = range.start;
        while index < range.end {
            level.push(index);
            if self.is(index, '(') && self.closes[index] < range.end {
                index = self.closes[index];
            } else {
                index += 1;
            }
        }
        level
    }

    fn arrange(&mut self) {
        if self.keeps_lines {
            return;
        }
        let head = (0..self.tokens.len()).find(|at| self.tokens[*at].kind != Kind::Comment);
        let head = head.map_or("", |at| self.word(at));
        let selects_as = head == "CREATE"
            && self.level(0..self.tokens.len()).into_iter().any(|at| {
                self.word(at) == "AS" && matches!(self.word_after(at), "SELECT" | "WITH")
            });
        let query = QUERY_HEADS.contains(&head) || selects_as;
        self.group(0..self.tokens.len(), 0, query, 0);
    }

    fn group(&mut self, range: Range<usize>, indent: usize, query: bool, depth: usize) {
        if depth > DEEPEST_LAYOUT {
            return;
        }
        let level = self.level(range.clone());
        if query {
            self.clauses(&level, range.end, indent);
        }
        let mut line = indent;
        for index in level {
            line = self.breaks[index].unwrap_or(line);
            let close = self.closes[index];
            if !self.is(index, '(') || close >= range.end || close == index + 1 {
                continue;
            }
            let inside = index + 1..close;
            let head = self.next(index).map_or("", |at| self.word(at));
            if matches!(head, "SELECT" | "WITH") {
                self.break_after(index, close, line + 1);
                self.breaks[close] = Some(line);
                self.group(inside, line + 1, true, depth + 1);
                continue;
            }
            let commas = if self.too_long(index..close + 1) {
                self.commas(&self.level(inside.clone()))
            } else {
                Vec::new()
            };
            if !commas.is_empty() {
                self.break_after(index, close, line + 1);
                self.breaks[close] = Some(line);
                for comma in commas {
                    self.break_after(comma, close, line + 1);
                }
                self.group(inside, line + 1, false, depth + 1);
            } else {
                self.group(inside, line, false, depth + 1);
            }
        }
    }

    fn break_after(&mut self, index: usize, end: usize, indent: usize) {
        if let Some(next) = self.next(index).filter(|at| *at < end) {
            self.breaks[next] = Some(indent);
        }
    }

    fn commas(&self, level: &[usize]) -> Vec<usize> {
        level
            .iter()
            .copied()
            .filter(|at| self.is(*at, ','))
            .collect()
    }

    fn too_long(&self, range: Range<usize>) -> bool {
        let mut length = 0;
        for at in range {
            length += self.text(at).chars().count() + 1;
            if length > WIDTH || self.line_comment(at) {
                return true;
            }
        }
        false
    }

    fn line_comment(&self, index: usize) -> bool {
        self.tokens[index].kind == Kind::Comment
            && !self.text(index).starts_with("/*")
            && self.text(index) != "*/"
    }

    fn starts_clause(&self, index: usize, writes: bool) -> bool {
        let before = self.word_before(index);
        let after = self.word_after(index);
        match self.word(index) {
            "SELECT" | "WHERE" | "HAVING" | "LIMIT" | "UNION" | "INTERSECT" | "EXCEPT"
            | "RETURNING" | "WINDOW" => true,
            "FROM" => !matches!(before, "DELETE" | "DISTINCT"),
            "GROUP" | "ORDER" => after == "BY",
            "ON" => matches!(after, "CONFLICT" | "DUPLICATE"),
            "DELETE" | "INSERT" | "UPDATE" => {
                self.previous(index).is_some_and(|at| self.is(at, ')'))
            }
            "SET" => writes,
            "VALUES" => {
                writes
                    && self.previous(index).is_some_and(|at| {
                        matches!(
                            self.tokens[at].kind,
                            Kind::Word | Kind::Quoted | Kind::Symbol(')')
                        )
                    })
            }
            word => self.starts_join(index, word, before),
        }
    }

    fn starts_join(&self, index: usize, word: &str, before: &str) -> bool {
        if JOIN_MODIFIERS.contains(&before) || before == "OUTER" {
            return false;
        }
        if matches!(word, "JOIN" | "STRAIGHT_JOIN") {
            return true;
        }
        if !JOIN_MODIFIERS.contains(&word) {
            return false;
        }
        let mut at = index;
        while let Some(next) = self.next(at) {
            match self.word(next) {
                "JOIN" => return true,
                word if word == "OUTER" || JOIN_MODIFIERS.contains(&word) => at = next,
                _ => break,
            }
        }
        false
    }

    fn clauses(&mut self, level: &[usize], end: usize, indent: usize) {
        let mut starts: Vec<(usize, String)> = Vec::new();
        let mut writes = false;
        let mut condition = false;
        let mut cases = 0usize;
        let mut ranges = 0usize;
        for (position, &index) in level.iter().enumerate() {
            let word = self.word(index).to_string();
            if position == 0 || self.starts_clause(index, writes) {
                if position > 0 {
                    self.breaks[index] = Some(indent);
                }
                condition = matches!(word.as_str(), "WHERE" | "HAVING" | "JOIN")
                    || JOIN_MODIFIERS.contains(&word.as_str());
                starts.push((index, word.clone()));
            }
            writes |= matches!(word.as_str(), "INSERT" | "REPLACE" | "UPDATE");
            match word.as_str() {
                "CASE" => cases += 1,
                "END" => cases = cases.saturating_sub(1),
                "BETWEEN" => ranges += 1,
                "AND" if ranges > 0 => ranges -= 1,
                "AND" | "OR" if condition && cases == 0 && position > 0 => {
                    self.breaks[index] = Some(indent + 1);
                }
                _ => {}
            }
        }
        for (position, (start, word)) in starts.iter().enumerate() {
            let stop = starts.get(position + 1).map_or(end, |next| next.0);
            let from = level.partition_point(|at| *at < *start);
            let to = level.partition_point(|at| *at < stop);
            let commas = self.commas(&level[from..to]);
            if commas.is_empty() {
                continue;
            }
            let tables = word == "WITH";
            if !tables && !self.too_long(*start..stop) {
                continue;
            }
            let item = if tables { indent } else { indent + 1 };
            if !tables {
                let mut first = start + 1;
                while matches!(self.word(first), "ALL" | "BY" | "DISTINCT") {
                    first += 1;
                }
                self.break_after(first - 1, stop, item);
            }
            for comma in commas {
                self.break_after(comma, stop, item);
            }
        }
    }

    fn keyword(&self, index: usize, cases: usize) -> bool {
        let token = &self.tokens[index];
        if token.kind != Kind::Word {
            return false;
        }
        let before = &self.script[..token.range.start];
        let named = self.previous(index).is_some_and(|at| self.is(at, '.'))
            || self.next(index).is_some_and(|at| self.is(at, '.'))
            || before.ends_with('@')
            || (before.ends_with(':') && !before.ends_with("::"));
        if named {
            return false;
        }
        let word = self.word(index);
        let after_limit = self
            .previous(index)
            .is_some_and(|at| self.word_before(at) == "LIMIT");
        listed(RESERVED, word)
            || (self.dialect.rules().reserves_standard_words
                && listed(RESERVED_OUTSIDE_MYSQL, word))
            || self.previous(index).is_none() && listed(RESERVED_OUTSIDE_MYSQL, word)
            || word == "END" && cases > 0
            || word == "OFFSET" && after_limit
            || word == "VIEW" && matches!(self.word_before(index), "CREATE" | "DROP" | "ALTER")
    }

    fn render(
        &self,
        within: &Range<usize>,
        newline: &str,
        case: KeywordCase,
        edits: &mut Vec<(Range<usize>, String)>,
    ) {
        let covered = |index: usize| {
            let range = &self.tokens[index].range;
            range.start >= within.start && range.end <= within.end
        };
        let mut line = 0;
        let mut cases = 0usize;
        let mut executable = false;
        for index in 0..self.tokens.len() {
            let token = &self.tokens[index];
            let text = self.text(index);
            let was_executable = executable;
            if token.kind == Kind::Comment {
                if self.dialect.rules().version_comments && text.starts_with("/*!") {
                    executable = true;
                } else if text == "*/" {
                    executable = false;
                }
            }
            if index > 0 && covered(index - 1) && covered(index) && !was_executable && !executable {
                let gap = self.tokens[index - 1].range.end..token.range.start;
                if let Some((spaced, indent)) = self.gap(index, line, newline) {
                    line = indent;
                    if self.script[gap.clone()] != spaced {
                        edits.push((gap, spaced));
                    }
                }
            }
            if covered(index) && self.keyword(index, cases) {
                let cased = match case {
                    KeywordCase::Upper => self.word(index).to_string(),
                    KeywordCase::Lower => self.word(index).to_ascii_lowercase(),
                    KeywordCase::Keep => text.to_string(),
                };
                if text != cased {
                    edits.push((token.range.clone(), cased));
                }
            }
            match self.word(index) {
                "CASE" => cases += 1,
                "END" => cases = cases.saturating_sub(1),
                _ => {}
            }
        }
    }

    fn gap(&self, index: usize, line: usize, newline: &str) -> Option<(String, usize)> {
        let previous = &self.tokens[index - 1];
        let token = &self.tokens[index];
        let gap = &self.script[previous.range.end..token.range.start];
        let quoted = previous.kind == Kind::Quoted && token.kind == Kind::Quoted;
        if quoted && gap.contains('\n') {
            return None;
        }
        let lines = |count: usize, indent: usize| {
            Some((newline.repeat(count) + &INDENT.repeat(indent), indent))
        };
        let after_comment = self.line_comment(index - 1);
        let comment = token.kind == Kind::Comment;
        let own_line = comment && gap.contains('\n');
        let count = if gap.matches('\n').count() > 1 { 2 } else { 1 };
        if after_comment || own_line {
            let indent = if comment {
                self.next(index)
                    .and_then(|at| self.breaks[at])
                    .unwrap_or(line)
            } else {
                self.breaks[index].unwrap_or(line + 1)
            };
            let mut spaced = lines(count, indent)?;
            if after_comment && self.text(index - 1).ends_with('\r') {
                spaced.0 = spaced.0.replacen("\r\n", "\n", 1);
            }
            return Some(spaced);
        }
        if self.keeps_lines {
            return None;
        }
        let spaced = |text: &str| Some((text.to_string(), line));
        if comment {
            return spaced(if gap.is_empty() { "" } else { " " });
        }
        let insertable = !gap.is_empty()
            || matches!(
                previous.kind,
                Kind::Semicolon | Kind::Symbol('(' | ')' | ',')
            )
            || token.kind == Kind::Symbol(')');
        if count == 2 {
            return lines(2, self.breaks[index].unwrap_or(line));
        }
        if let Some(indent) = self.breaks[index]
            && insertable
        {
            return lines(1, indent);
        }
        let tight = matches!(token.kind, Kind::Semicolon | Kind::Symbol(')' | ','))
            || previous.kind == Kind::Symbol('(');
        if tight {
            spaced("")
        } else if !gap.is_empty() || previous.kind == Kind::Symbol(',') {
            spaced(" ")
        } else {
            spaced("")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn formatted(script: &str, dialect: Dialect) -> String {
        let once = format_sql(script, dialect, 0..script.len(), KeywordCase::Upper)
            .unwrap_or_else(|| panic!("refused {dialect:?}: {script}"));
        assert!(same_statements(script, &once, dialect), "{once}");
        assert_eq!(
            format_sql(&once, dialect, 0..once.len(), KeywordCase::Upper).as_deref(),
            Some(once.as_str()),
            "a second pass changed the text"
        );
        once
    }

    #[test]
    fn puts_each_clause_on_its_own_line() {
        assert_eq!(
            formatted(
                "select a, b,count(*) from t left join u on u.id = t.id where a = 1 and b between 2 and 3 or c group by a order by b desc limit 10",
                Dialect::Postgres
            ),
            "SELECT a, b, count(*)\nFROM t\nLEFT JOIN u ON u.id = t.id\nWHERE a = 1\n  AND b BETWEEN 2 AND 3\n  OR c\nGROUP BY a\nORDER BY b DESC\nLIMIT 10"
        );
        assert_eq!(
            formatted("update t set a = 1, b = 2 where id = 1", Dialect::Mysql),
            "UPDATE t\nSET a = 1, b = 2\nWHERE id = 1"
        );
        assert_eq!(
            formatted("insert into t (a, b)\n   values (1, 'x')", Dialect::Sqlite),
            "INSERT INTO t (a, b)\nVALUES (1, 'x')"
        );
        assert_eq!(
            formatted(
                "delete from t where a is distinct from b",
                Dialect::Postgres
            ),
            "DELETE FROM t\nWHERE a IS DISTINCT FROM b"
        );
    }

    #[test]
    fn indents_subqueries_and_common_tables() {
        assert_eq!(
            formatted(
                "with a as (select 1) delete from t where id in (select * from a)",
                Dialect::Postgres
            ),
            "WITH a AS (\n  SELECT 1\n)\nDELETE FROM t\nWHERE id IN (\n  SELECT *\n  FROM a\n)"
        );
        assert_eq!(
            formatted(
                "select * from (select id from t where x in (select y from u)) s",
                Dialect::Postgres
            ),
            "SELECT *\nFROM (\n  SELECT id\n  FROM t\n  WHERE x IN (\n    SELECT y\n    FROM u\n  )\n) s"
        );
        assert_eq!(
            formatted(
                "with a as (select 1), b as (select 2) select * from a, b",
                Dialect::Postgres
            ),
            "WITH a AS (\n  SELECT 1\n),\nb AS (\n  SELECT 2\n)\nSELECT *\nFROM a, b"
        );
        assert_eq!(
            formatted(
                "select extract(year from d), substring(s from 2) from t",
                Dialect::Postgres
            ),
            "SELECT extract(year FROM d), substring(s FROM 2)\nFROM t"
        );
    }

    #[test]
    fn breaks_long_lists_one_item_a_line() {
        let long = "select first_long_column_name, second_long_column_name, third_long_column_name, fourth_long_column_name from t";
        assert_eq!(
            formatted(long, Dialect::Postgres),
            "SELECT\n  first_long_column_name,\n  second_long_column_name,\n  third_long_column_name,\n  fourth_long_column_name\nFROM t"
        );
        let table = "create table t (id int primary key, a_rather_long_name text not null, another_long_name text)";
        assert_eq!(
            formatted(table, Dialect::Postgres),
            "CREATE TABLE t (\n  id INT PRIMARY KEY,\n  a_rather_long_name text NOT NULL,\n  another_long_name text\n)"
        );
    }

    #[test]
    fn keeps_statements_and_the_text_between_them() {
        assert_eq!(
            formatted(
                "-- title: a\nselect 1 from t;\n\n\n/* b */\nselect 2 from u   -- c\n\nselect 3",
                Dialect::Postgres
            ),
            "-- title: a\nSELECT 1\nFROM t;\n\n\n/* b */\nSELECT 2\nFROM u   -- c\n\nSELECT 3"
        );
    }

    #[test]
    fn writes_keywords_in_the_chosen_case() {
        let script = "Select a From t Where x Is Null";
        for (case, expected) in [
            (KeywordCase::Upper, "SELECT a\nFROM t\nWHERE x IS NULL"),
            (KeywordCase::Lower, "select a\nfrom t\nwhere x is null"),
            (KeywordCase::Keep, "Select a\nFrom t\nWhere x Is Null"),
        ] {
            assert_eq!(
                format_sql(script, Dialect::Postgres, 0..script.len(), case).as_deref(),
                Some(expected)
            );
        }
    }

    #[test]
    fn keeps_comments_where_they_read() {
        assert_eq!(
            formatted(
                "select a, -- first\n b /* second */ from t\n-- third\nwhere x",
                Dialect::Postgres
            ),
            "SELECT\n  a, -- first\n  b /* second */\nFROM t\n-- third\nWHERE x"
        );
    }

    #[test]
    fn keyword_case_never_renames_anything() {
        for script in [
            "SELECT t . key FROM t",
            "SELECT 1 offset FROM t",
            "SELECT db./* c */order FROM db.t",
        ] {
            assert_eq!(formatted(script, Dialect::Mysql).replace('\n', " "), script);
        }
        assert_eq!(
            formatted("select t.order, date, x.key from json as t", Dialect::Mysql),
            "SELECT t.order, date, x.key\nFROM json AS t"
        );
        assert_eq!(
            formatted("select :limit, @select, `from` from t", Dialect::Mysql),
            "SELECT :limit, @select, `from`\nFROM t"
        );
        assert_eq!(
            formatted(
                "select case when a then 1 else 2 end from t limit 1 offset 2",
                Dialect::Mysql
            ),
            "SELECT CASE WHEN a THEN 1 ELSE 2 END\nFROM t\nLIMIT 1 OFFSET 2"
        );
    }

    #[test]
    fn leaves_spacing_that_carries_meaning() {
        for (script, dialect) in [
            (
                "select 1 from t where a<=b and c!=d or e->>'x'='y'",
                Dialect::Postgres,
            ),
            (
                "select a::text,-1,- -1,1.5,1e+5,.5,x'0F',E'\\n',_utf8mb4'a'",
                Dialect::Mysql,
            ),
            (
                "select count (*), count(*), if(a,b,c) from t",
                Dialect::Mysql,
            ),
            ("select 'a'\n'b'", Dialect::Postgres),
            ("select 1 /*!50100 , 2 */ from t", Dialect::Mysql),
            (
                "select $$ a  ;\n\n b $$, $1, arr[1:2] from t",
                Dialect::Postgres,
            ),
            ("select 1--1 from t # c\nwhere a", Dialect::Mysql),
        ] {
            formatted(script, dialect);
        }
        assert!(
            formatted("select count (*), count(*)", Dialect::Mysql).contains("count (*), count(*)")
        );
        assert_eq!(
            formatted("select 'a'\n'b'", Dialect::Postgres),
            "SELECT 'a'\n'b'"
        );
    }

    #[test]
    fn leaves_the_body_of_a_routine_as_written() {
        let trigger =
            "create trigger t after insert on a begin update b set n = 1; delete from c; end";
        assert_eq!(
            formatted(trigger, Dialect::Sqlite),
            "CREATE TRIGGER t after INSERT ON a BEGIN UPDATE b SET n = 1; DELETE FROM c; END"
        );
    }

    #[test]
    fn formats_only_the_selection() {
        let script = "select 1 from a;\nselect 2 from b";
        let start = script.rfind("select").unwrap();
        assert_eq!(
            format_sql(
                script,
                Dialect::Postgres,
                start..script.len(),
                KeywordCase::Upper
            )
            .as_deref(),
            Some("select 1 from a;\nSELECT 2\nFROM b")
        );
        let inside_a_string = "select 'from x where'  from t";
        assert_eq!(
            format_sql(
                inside_a_string,
                Dialect::Postgres,
                8..20,
                KeywordCase::Upper
            )
            .as_deref(),
            Some(inside_a_string)
        );
    }

    #[test]
    fn notices_every_change_a_server_could_see() {
        for (before, after) in [
            ("select a <= b", "select a < = b"),
            ("select count(*)", "select count (*)"),
            ("select 'a'\n'b'", "select 'a' 'b'"),
            ("select 1 -- c\n, 2", "select 1 -- c , 2"),
            ("select a from t", "select a from T"),
            ("select 1 where a\nand b", "select 1 where a\n\nand b"),
            ("select 1\n\nselect 2", "select 1\nselect 2"),
            ("select 'a b'", "select 'a  b'"),
            ("select - -1", "select --1"),
        ] {
            assert!(!same_statements(before, after, Dialect::Mysql), "{after}");
            assert!(
                !same_statements(before, after, Dialect::Postgres),
                "{after}"
            );
        }
        assert!(same_statements(
            "select a,b from t where (x)",
            "SELECT a, b\nFROM t\nWHERE ( x )",
            Dialect::Mysql
        ));
    }

    #[test]
    fn stays_usable_on_nesting_and_size_far_beyond_hand_written_sql() {
        let deep = format!("select {}1{}", "(".repeat(20_000), ")".repeat(20_000));
        assert!(format_sql(&deep, Dialect::Postgres, 0..deep.len(), KeywordCase::Upper).is_some());
        let unions = "select 1 union ".repeat(500) + "select 2";
        assert!(
            format_sql(
                &unions,
                Dialect::Postgres,
                0..unions.len(),
                KeywordCase::Upper
            )
            .is_some()
        );
        let dump = "insert into t values (1, 'a');\n".repeat(2_000);
        assert!(format_sql(&dump, Dialect::Mysql, 0..dump.len(), KeywordCase::Upper).is_some());
    }

    #[test]
    fn keeps_the_cursor_beside_the_same_text() {
        let before = "select a from t";
        let after = "SELECT a\nFROM t";
        for (cursor, expected) in [(0, 0), (6, 6), (7, 7), (9, 9), (15, 15)] {
            assert_eq!(position_after_formatting(before, after, cursor), expected);
        }
        assert_eq!(position_after_formatting("a  ,b", "a, b", 5), 4);
    }

    #[test]
    fn survives_anything_without_changing_it() {
        let pieces = [
            "select", "from", "where", "and", "(", ")", ",", ";", "'a'", "\"b\"", "`c`", "--",
            "/*", "*/", "/*!", "#", "$$", " ", "\n", "\n\n", "case", "end", "between", "join",
            "left", "x", ".", ":", "<", "=", "-", "1", "begin", "create", "with", "set", "update",
            "values", "[", "]",
        ];
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % bound as u64) as usize
        };
        for _ in 0..4000 {
            let script: String = (0..next(30)).map(|_| pieces[next(pieces.len())]).collect();
            for dialect in Dialect::ALL {
                let Some(after) = format_sql(&script, dialect, 0..script.len(), KeywordCase::Upper)
                else {
                    assert!(
                        matches!(dialect, Dialect::Oracle | Dialect::Mongo | Dialect::Redis),
                        "{script:?}"
                    );
                    continue;
                };
                assert!(
                    same_statements(&script, &after, dialect),
                    "{script:?} {after:?}"
                );
            }
        }
    }

    #[test]
    fn leaves_oracle_formatting_to_the_editor() {
        assert_eq!(
            format_sql(
                "select 1 from dual",
                Dialect::Oracle,
                0.."select 1 from dual".len(),
                KeywordCase::Upper
            ),
            None
        );
    }

    #[test]
    fn mongo_and_redis_are_left_to_their_own_editors() {
        for (dialect, script) in [
            (Dialect::Mongo, r#"{"collection":"users","filter":{"a":1}}"#),
            (Dialect::Redis, "GET key"),
            (Dialect::Redis, "SET key value"),
        ] {
            assert_eq!(
                format_sql(script, dialect, 0..script.len(), KeywordCase::Upper),
                None,
                "{dialect:?}"
            );
            assert_eq!(
                format_sql(script, dialect, 0..script.len(), KeywordCase::Lower),
                None,
                "{dialect:?}"
            );
        }
    }
}
