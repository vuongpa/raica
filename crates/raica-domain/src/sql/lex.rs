use std::ops::Range;

use super::split::statements;
use crate::Dialect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Comment,
    Word,
    Quoted,
    Semicolon,
    Symbol(char),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: Kind,
    pub range: Range<usize>,
}

pub fn tokens(script: &str, dialect: Dialect) -> Vec<Token> {
    let mut tokens = scan(script, dialect);
    tokens.retain(|token| token.kind != Kind::Comment);
    tokens
}

pub(crate) fn scan(script: &str, dialect: Dialect) -> Vec<Token> {
    Lexer::new(script, dialect, Escapes::usual(dialect)).collect()
}

pub(crate) fn other_scans(script: &str, dialect: Dialect) -> Vec<Vec<Token>> {
    let others = Escapes::chosen_by_user(dialect);
    if others.is_empty() || !script.contains('\\') {
        return Vec::new();
    }
    [script.to_string(), swallow_backslashes(script)]
        .iter()
        .flat_map(|text| {
            std::iter::once(Escapes::usual(dialect))
                .chain(others.iter().copied())
                .map(|escapes| Lexer::new(text, dialect, escapes).collect())
        })
        .collect()
}

#[derive(Clone, Copy)]
struct Escapes {
    single: bool,
    double: bool,
}

impl Escapes {
    fn usual(dialect: Dialect) -> Self {
        let escapes = dialect.rules().backslash_escapes;
        Self {
            single: escapes,
            double: escapes,
        }
    }

    fn chosen_by_user(dialect: Dialect) -> &'static [Self] {
        const SINGLE_ONLY: Escapes = Escapes {
            single: true,
            double: false,
        };
        const NEITHER: Escapes = Escapes {
            single: false,
            double: false,
        };
        match dialect {
            Dialect::Mysql => &[SINGLE_ONLY, NEITHER],
            Dialect::Postgres => &[SINGLE_ONLY],
            Dialect::Sqlite | Dialect::Oracle | Dialect::Mongo | Dialect::Redis => &[],
        }
    }
}

fn blank(text: &mut String, range: Range<usize>) {
    let spaces = " ".repeat(range.len());
    text.replace_range(range, &spaces);
}

fn swallow_backslashes(script: &str) -> String {
    let mut wide = 0;
    script
        .chars()
        .map(|c| {
            if !c.is_ascii() {
                wide += c.len_utf8();
                return c;
            }
            let swallowed = c == '\\' && wide % 2 == 1;
            wide = 0;
            if swallowed { '_' } else { c }
        })
        .collect()
}

fn reread(script: &str, dialect: Dialect, escapes: Escapes) -> String {
    let mut lexer = Lexer::new(script, dialect, escapes);
    let mut view = script.to_string();
    let mut complete = 0;
    while let Some(token) = lexer.next() {
        if lexer.unterminated {
            blank(&mut view, complete..script.len());
            break;
        }
        let text = &script[token.range.clone()];
        match token.kind {
            Kind::Semicolon => complete = token.range.end,
            Kind::Quoted if text.starts_with(['\'', '"', 'e', 'E']) => {
                let opened = text.find(['\'', '"']).unwrap_or_default() + 1;
                let inside = token.range.start + opened..token.range.end - 1;
                let masked = script[inside.clone()].replace(['\\', '\'', '"'], "_");
                view.replace_range(inside, &masked);
            }
            _ => {}
        }
    }
    view
}

fn views(script: &str, dialect: Dialect) -> Vec<String> {
    let others = Escapes::chosen_by_user(dialect);
    let mut views = vec![script.to_string()];
    if others.is_empty() || !script.contains('\\') {
        return views;
    }
    let swallowed = swallow_backslashes(script);
    if swallowed != script {
        views.push(swallowed);
    }
    for index in 0..views.len() {
        for escapes in others {
            let view = reread(&views[index], dialect, *escapes);
            views.push(view);
        }
    }
    views
}

pub(crate) enum Gate<'a> {
    Opens(u32),
    Closes,
    MariaDb(u32),
    TiDb { opener: usize, features: &'a str },
}

pub(crate) fn gate(comment: &str, dialect: Dialect) -> Option<Gate<'_>> {
    if !dialect.rules().version_comments {
        return None;
    }
    let version = |rest: &str| rest[..digits(rest)].parse().unwrap_or(0);
    if let Some(rest) = comment.strip_prefix("/*!") {
        Some(Gate::Opens(version(rest)))
    } else if let Some(rest) = comment.strip_prefix("/*M!") {
        Some(Gate::MariaDb(version(rest).max(1)))
    } else if let Some(rest) = comment.strip_prefix("/*T!") {
        let (listed, features) = feature_list(rest);
        Some(Gate::TiDb {
            opener: 4 + listed,
            features,
        })
    } else {
        (comment == "*/").then_some(Gate::Closes)
    }
}

fn digits(text: &str) -> usize {
    text.chars().take_while(char::is_ascii_digit).count()
}

fn feature_list(rest: &str) -> (usize, &str) {
    let Some(listed) = rest.strip_prefix('[') else {
        return (0, "");
    };
    let name = |c: char| is_word(c) || c == '$' || c == ',';
    match listed.find(|c: char| !name(c)) {
        Some(end)
            if listed[end..].starts_with(']')
                && listed[..end].split(',').all(|name| !name.is_empty()) =>
        {
            (end + 2, &listed[..end])
        }
        _ => (0, ""),
    }
}

pub(crate) fn readings(script: &str, dialect: Dialect) -> Vec<String> {
    let mut readings = Vec::new();
    for (index, view) in views(script, dialect).iter().enumerate() {
        let found = gate_readings(view, dialect).into_iter();
        if index == 0 {
            readings.extend(found);
        } else {
            readings.extend(found.map(|reading| up_to_syntax_error(reading, dialect)));
        }
    }
    readings
}

const STATEMENT_WORDS: &str = "ABORT ALTER ANALYSE ANALYZE BACKUP BEGIN BINLOG CACHE CALL CASE \
    CHANGE CHECK CHECKPOINT CHECKSUM CLONE CLOSE CLUSTER COMMENT COMMIT COPY CREATE DEALLOCATE \
    DECLARE DELETE DESC DESCRIBE DISCARD DO DROP END EXECUTE EXPLAIN FETCH FLUSH FOR GET GRANT \
    HANDLER HELP IF IMPORT INSERT INSTALL KILL LISTEN LOAD LOCK LOOP MERGE MOVE NOTIFY OPTIMIZE \
    PRAGMA PREPARE PURGE REASSIGN REFRESH REINDEX RELEASE RENAME REPAIR REPEAT REPLACE RESET \
    RESIGNAL RESTART REVOKE ROLLBACK SAVEPOINT SECURITY SELECT SET SHOW SHUTDOWN SIGNAL START \
    STOP TABLE TRACE TRUNCATE UNINSTALL UNLISTEN UNLOCK UPDATE UPSERT USE VACUUM VALUES WHILE \
    WITH XA";

fn up_to_syntax_error(mut reading: String, dialect: Dialect) -> String {
    let rejected = statements(&reading, dialect).into_iter().find(|range| {
        let statement = &reading[range.clone()];
        let word = tokens(statement, dialect)
            .into_iter()
            .find(|token| token.kind == Kind::Word)
            .map(|token| statement[token.range].to_ascii_uppercase());
        !word.is_some_and(|word| {
            STATEMENT_WORDS
                .split_whitespace()
                .any(|known| known == word)
        })
    });
    if let Some(range) = rejected {
        let end = reading.len();
        blank(&mut reading, range.start..end);
    }
    reading
}

const MARIADB_SKIPS: Range<u32> = 50700..100000;
const MOST_TIDB_FEATURES: usize = 6;
const TOO_MANY_TIDB_FEATURES: &str = "drop database unread";

#[derive(Clone, Copy)]
enum Server<'a> {
    Mysql(u32),
    MariaDb(u32),
    TiDb(&'a [&'a str]),
}

impl Server<'_> {
    fn runs(self, gate: &Gate) -> bool {
        match (self, gate) {
            (Server::Mysql(newest), Gate::Opens(version)) => *version <= newest,
            (Server::MariaDb(newest), Gate::Opens(version)) => {
                *version <= newest && !MARIADB_SKIPS.contains(version)
            }
            (Server::MariaDb(newest), Gate::MariaDb(version)) => *version <= newest,
            (Server::TiDb(_), Gate::Opens(_)) => true,
            (Server::TiDb(known), Gate::TiDb { features, .. }) => features
                .split_terminator(',')
                .all(|feature| known.contains(&feature)),
            _ => false,
        }
    }

    fn skipped_depth(self, gate: &Gate) -> usize {
        match (self, gate) {
            (Server::Mysql(_) | Server::MariaDb(_), Gate::Opens(_))
            | (Server::MariaDb(_), Gate::MariaDb(_)) => 2,
            _ => 1,
        }
    }
}

fn gate_readings(script: &str, dialect: Dialect) -> Vec<String> {
    let mut versions = vec![0];
    let mut features: Vec<&str> = Vec::new();
    let mut gated = false;
    for (start, _) in script.match_indices("/*") {
        match gate(&script[start..], dialect) {
            Some(Gate::Opens(version) | Gate::MariaDb(version)) => versions.push(version),
            Some(Gate::TiDb {
                features: listed, ..
            }) => features.extend(listed.split_terminator(',')),
            Some(Gate::Closes) | None => continue,
        }
        gated = true;
    }
    if !gated {
        return vec![script.to_string()];
    }
    versions.sort_unstable();
    versions.dedup();
    features.sort_unstable();
    features.dedup();
    let countable = features.len() <= MOST_TIDB_FEATURES;
    let known: Vec<Vec<&str>> = if countable {
        (0..1usize << features.len())
            .map(|chosen| {
                features
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| chosen & (1 << index) != 0)
                    .map(|(_, feature)| *feature)
                    .collect()
            })
            .collect()
    } else {
        vec![Vec::new(), features.clone()]
    };
    let mut readings: Vec<String> = Vec::new();
    let servers = versions
        .iter()
        .flat_map(|version| [Server::Mysql(*version), Server::MariaDb(*version)])
        .chain(known.iter().map(|known| Server::TiDb(known)));
    for server in servers {
        let reading = seen_by(script, dialect, server);
        if !readings.contains(&reading) {
            readings.push(reading);
        }
    }
    if !countable {
        readings.push(TOO_MANY_TIDB_FEATURES.to_string());
    }
    readings
}

fn seen_by(script: &str, dialect: Dialect, server: Server) -> String {
    let lexer = Lexer {
        server: Some(server),
        ..Lexer::new(script, dialect, Escapes::usual(dialect))
    };
    let mut seen = String::with_capacity(script.len());
    let mut copied = 0;
    for token in lexer.filter(|token| token.kind == Kind::Comment) {
        seen.push_str(&script[copied..token.range.start]);
        seen.push_str("/**/");
        copied = token.range.end;
    }
    seen.push_str(&script[copied..]);
    seen
}

struct Lexer<'a> {
    script: &'a str,
    dialect: Dialect,
    position: usize,
    executable_comment: bool,
    escapes: Escapes,
    unterminated: bool,
    server: Option<Server<'a>>,
}

impl Iterator for Lexer<'_> {
    type Item = Token;

    fn next(&mut self) -> Option<Token> {
        self.skip_whitespace();
        let start = self.position;
        let first = self.rest().chars().next()?;
        let kind = if self.comment() {
            Kind::Comment
        } else {
            self.consume(first)
        };
        Some(Token {
            kind,
            range: start..self.position,
        })
    }
}

impl<'a> Lexer<'a> {
    fn new(script: &'a str, dialect: Dialect, escapes: Escapes) -> Self {
        Self {
            script,
            dialect,
            position: 0,
            executable_comment: false,
            escapes,
            unterminated: false,
            server: None,
        }
    }

    fn rest(&self) -> &'a str {
        &self.script[self.position..]
    }

    fn alone_on_line(&self) -> bool {
        let before = &self.script[..self.position];
        let line_start = before.rfind(['\n', '\r']).map_or(0, |index| index + 1);
        if !before[line_start..].trim().is_empty() {
            return false;
        }
        let after = &self.script[self.position + 1..];
        let line_end = after.find(['\n', '\r']).unwrap_or(after.len());
        after[..line_end].trim().is_empty()
    }

    fn skip_whitespace(&mut self) {
        let rest = self.rest();
        self.position += rest.len() - rest.trim_start_matches(is_space).len();
    }

    fn comment(&mut self) -> bool {
        if matches!(self.dialect, Dialect::Mongo | Dialect::Redis) {
            return false;
        }
        let rest = self.rest();
        if self.starts_line_comment(rest) {
            let end = match self.dialect {
                Dialect::Postgres | Dialect::Oracle => rest.find(['\n', '\r']),
                Dialect::Mysql | Dialect::Sqlite => rest.find('\n'),
                Dialect::Mongo | Dialect::Redis => None,
            };
            self.position += end.unwrap_or(rest.len());
        } else if self.executable_comment && rest.starts_with("*/") {
            self.position += 2;
            self.executable_comment = false;
        } else if let Some(server) = self.server
            && rest.starts_with("/*")
            && let Some(gate) = gate(rest, self.dialect)
        {
            self.pass(server, &gate);
        } else if self.dialect.rules().version_comments && rest.starts_with("/*!") {
            self.position += 3 + digits(&rest[3..]);
            self.executable_comment = true;
        } else if rest.starts_with("/*") {
            let nests = self.dialect.rules().nested_comments;
            self.skip_block_comment(if nests { usize::MAX } else { 1 });
        } else {
            return false;
        }
        true
    }

    fn starts_line_comment(&self, rest: &str) -> bool {
        match self.dialect {
            Dialect::Mysql => {
                rest.starts_with('#')
                    || rest.strip_prefix("--").is_some_and(|after| {
                        after
                            .chars()
                            .next()
                            .is_none_or(|c| is_space(c) || c.is_ascii_control())
                    })
            }
            Dialect::Postgres | Dialect::Sqlite | Dialect::Oracle => rest.starts_with("--"),
            Dialect::Mongo | Dialect::Redis => false,
        }
    }

    fn pass(&mut self, server: Server, gate: &Gate) {
        if !server.runs(gate) {
            return self.skip_block_comment(server.skipped_depth(gate));
        }
        let rest = self.rest();
        self.position += match gate {
            Gate::Opens(_) => 3 + digits(&rest[3..]),
            Gate::MariaDb(_) => 4 + digits(&rest[4..]),
            Gate::TiDb { opener, .. } => *opener,
            Gate::Closes => 2,
        };
        self.executable_comment = true;
    }

    fn skip_block_comment(&mut self, deepest: usize) {
        let bytes = self.rest().as_bytes();
        let mut index = 2;
        let mut depth = 1;
        while index < bytes.len() && depth > 0 {
            if bytes[index..].starts_with(b"*/") {
                depth -= 1;
                index += 2;
            } else if depth < deepest && bytes[index..].starts_with(b"/*") {
                depth += 1;
                index += 2;
            } else {
                index += 1;
            }
        }
        self.position += index.min(bytes.len());
    }

    fn consume(&mut self, first: char) -> Kind {
        if self.dialect == Dialect::Oracle {
            let rest = self.rest();
            if matches!(first, 'q' | 'Q') && rest.as_bytes().get(1) == Some(&b'\'') {
                return self.q_quoted(1);
            }
            if matches!(first, 'n' | 'N') {
                if rest.as_bytes().get(1) == Some(&b'\'') {
                    self.position += 1;
                    return self.quoted('\'', false);
                }
                if matches!(rest.as_bytes().get(1), Some(b'q' | b'Q'))
                    && rest.as_bytes().get(2) == Some(&b'\'')
                {
                    return self.q_quoted(2);
                }
            }
        }
        match first {
            '\'' => self.quoted('\'', self.escapes.single),
            '"' => self.quoted('"', self.escapes.double),
            '`' if self.dialect.rules().backtick_names => self.quoted('`', false),
            '[' if self.dialect.rules().bracket_names => self.quoted(']', false),
            ';' => {
                self.position += 1;
                Kind::Semicolon
            }
            '/' if self.dialect == Dialect::Oracle && self.alone_on_line() => {
                self.position += 1;
                Kind::Semicolon
            }
            '$' if self.dialect.rules().dollar_quotes => self.dollar(),
            'e' | 'E'
                if self.dialect.rules().escape_strings && self.rest()[1..].starts_with('\'') =>
            {
                self.position += 1;
                self.escape_string()
            }
            c if is_word(c) => {
                self.word();
                Kind::Word
            }
            c => {
                self.position += c.len_utf8();
                Kind::Symbol(c)
            }
        }
    }

    fn word(&mut self) {
        let rest = self.rest();
        self.position += rest
            .find(|c: char| !(is_word(c) || c == '$'))
            .unwrap_or(rest.len());
    }

    fn quoted(&mut self, close: char, backslash: bool) -> Kind {
        let mut chars = self.rest().char_indices().peekable();
        chars.next();
        while let Some((index, c)) = chars.next() {
            if backslash && c == '\\' {
                chars.next();
            } else if c == close {
                if chars.peek().is_some_and(|(_, next)| *next == close) && close != ']' {
                    chars.next();
                } else {
                    self.position += index + c.len_utf8();
                    return Kind::Quoted;
                }
            }
        }
        self.position = self.script.len();
        self.unterminated = true;
        Kind::Quoted
    }

    fn q_quoted(&mut self, quote_at: usize) -> Kind {
        let rest = self.rest();
        let delimiter_index = quote_at + 1;
        let Some(delimiter) = rest[delimiter_index..].chars().next() else {
            self.position = self.script.len();
            self.unterminated = true;
            return Kind::Quoted;
        };
        let close = match delimiter {
            '[' => ']',
            '{' => '}',
            '(' => ')',
            '<' => '>',
            other => other,
        };
        let body_start = delimiter_index + delimiter.len_utf8();
        let mut closing = String::with_capacity(close.len_utf8() + 1);
        closing.push(close);
        closing.push('\'');
        self.position += match rest[body_start..].find(&closing) {
            Some(end) => body_start + end + closing.len(),
            None => {
                self.unterminated = true;
                rest.len()
            }
        };
        Kind::Quoted
    }

    fn escape_string(&mut self) -> Kind {
        let kind = self.quoted('\'', true);
        while !self.unterminated
            && let Some(quote) = continuation(self.rest())
        {
            self.position += quote;
            self.quoted('\'', true);
        }
        kind
    }

    fn dollar(&mut self) -> Kind {
        let rest = self.rest();
        let tag_length = rest[1..]
            .find(|c: char| !is_word(c))
            .unwrap_or(rest.len() - 1);
        let tag = &rest[1..1 + tag_length];
        let opens = rest[1 + tag_length..].starts_with('$')
            && !tag.starts_with(|c: char| c.is_ascii_digit());
        if !opens {
            self.position += 1;
            return Kind::Symbol('$');
        }
        let delimiter = &rest[..tag_length + 2];
        let body = &rest[delimiter.len()..];
        self.position += match body.find(delimiter) {
            Some(end) => end + delimiter.len() * 2,
            None => rest.len(),
        };
        Kind::Quoted
    }
}

fn continuation(after: &str) -> Option<usize> {
    let mut rest = after;
    let mut broke_line = false;
    loop {
        let trimmed = rest.trim_start_matches(is_space);
        broke_line |= rest[..rest.len() - trimmed.len()].contains(['\n', '\r']);
        if !trimmed.starts_with("--") {
            return (broke_line && trimmed.starts_with('\''))
                .then_some(after.len() - trimmed.len());
        }
        rest = &trimmed[trimmed.find(['\n', '\r'])?..];
    }
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{b}' | '\u{c}')
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || !c.is_ascii()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(script: &str) -> Vec<(Kind, &str)> {
        tokens(script, Dialect::Oracle)
            .into_iter()
            .map(|token| (token.kind, &script[token.range]))
            .collect()
    }

    #[test]
    fn reads_oracle_q_quotes_and_national_literals() {
        for script in [
            "select q'[a'b]' from dual",
            "select q'{a'}b}' from dual",
            "select q'(a')b)' from dual",
            "select q'<a'>b>' from dual",
            "select q'!a''b!' from dual",
            "select Q'[x]' , nq'[y]', NQ'[z]' from dual",
        ] {
            let found = texts(script);
            assert!(
                found.iter().any(|(kind, _)| *kind == Kind::Quoted),
                "{script}"
            );
            assert_eq!(
                found
                    .iter()
                    .filter(|(kind, _)| *kind == Kind::Quoted)
                    .count(),
                {
                    if script.contains("nq") || script.contains("NQ") {
                        3
                    } else {
                        1
                    }
                }
            );
        }
        assert_eq!(
            texts("select N'it''s' from dual"),
            [
                (Kind::Word, "select"),
                (Kind::Quoted, "N'it''s'"),
                (Kind::Word, "from"),
                (Kind::Word, "dual")
            ]
        );
        assert_eq!(texts("select N'it''s' from dual")[1].1, "N'it''s'");
    }

    #[test]
    fn oracle_has_no_backslash_escapes_and_no_nested_comments() {
        assert_eq!(
            texts(r"select 'a\', 'b' from dual"),
            [
                (Kind::Word, "select"),
                (Kind::Quoted, r"'a\'"),
                (Kind::Symbol(','), ","),
                (Kind::Quoted, "'b'"),
                (Kind::Word, "from"),
                (Kind::Word, "dual")
            ]
        );
        assert_eq!(
            texts("select /* a /* b */ c; */ 1 from dual"),
            [
                (Kind::Word, "select"),
                (Kind::Word, "c"),
                (Kind::Semicolon, ";"),
                (Kind::Symbol('*'), "*"),
                (Kind::Symbol('/'), "/"),
                (Kind::Word, "1"),
                (Kind::Word, "from"),
                (Kind::Word, "dual")
            ]
        );
        assert_eq!(
            texts("select 1--1\nfrom dual"),
            [
                (Kind::Word, "select"),
                (Kind::Word, "1"),
                (Kind::Word, "from"),
                (Kind::Word, "dual")
            ]
        );
    }

    #[test]
    fn oracle_quotes_identifiers_with_double_quotes_and_keeps_bind_markers() {
        assert_eq!(
            texts("select \"a;b\", `c`, [d], :x, y := 1 from dual"),
            [
                (Kind::Word, "select"),
                (Kind::Quoted, "\"a;b\""),
                (Kind::Symbol(','), ","),
                (Kind::Symbol('`'), "`"),
                (Kind::Word, "c"),
                (Kind::Symbol('`'), "`"),
                (Kind::Symbol(','), ","),
                (Kind::Symbol('['), "["),
                (Kind::Word, "d"),
                (Kind::Symbol(']'), "]"),
                (Kind::Symbol(','), ","),
                (Kind::Symbol(':'), ":"),
                (Kind::Word, "x"),
                (Kind::Symbol(','), ","),
                (Kind::Word, "y"),
                (Kind::Symbol(':'), ":"),
                (Kind::Symbol('='), "="),
                (Kind::Word, "1"),
                (Kind::Word, "from"),
                (Kind::Word, "dual")
            ]
        );
    }

    #[test]
    fn unterminated_oracles_literals_do_not_crash() {
        for script in [
            "select q'",
            "select q'[abc",
            "select nq'!abc",
            "select N'abc",
            "select Q'",
            "select q'\u{1f600}' from dual",
        ] {
            let _ = texts(script);
        }
    }
}
