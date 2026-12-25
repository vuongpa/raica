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
    Lexer {
        script,
        dialect,
        position: 0,
        executable_comment: false,
        escapes: Escapes::usual(dialect),
        unterminated: false,
    }
    .collect()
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
                .map(|escapes| {
                    Lexer {
                        script: text,
                        dialect,
                        position: 0,
                        executable_comment: false,
                        escapes,
                        unterminated: false,
                    }
                    .collect()
                })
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
            Dialect::Sqlite => &[],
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
    let mut lexer = Lexer {
        script,
        dialect,
        position: 0,
        executable_comment: false,
        escapes,
        unterminated: false,
    };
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

pub(crate) enum Gate {
    Opens(u32),
    Closes,
    MariaDb(u32),
    TiDb { opener: usize, feature: bool },
}

pub(crate) fn gate(comment: &str, dialect: Dialect) -> Option<Gate> {
    if !dialect.rules().version_comments {
        return None;
    }
    let version = |rest: &str| {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().unwrap_or(0)
    };
    if let Some(rest) = comment.strip_prefix("/*!") {
        Some(Gate::Opens(version(rest)))
    } else if let Some(rest) = comment.strip_prefix("/*M!") {
        Some(Gate::MariaDb(version(rest).max(1)))
    } else if let Some(rest) = comment.strip_prefix("/*T!") {
        let features = feature_list(rest);
        Some(Gate::TiDb {
            opener: 4 + features,
            feature: features > 0,
        })
    } else {
        (comment == "*/").then_some(Gate::Closes)
    }
}

fn feature_list(rest: &str) -> usize {
    let Some(listed) = rest.strip_prefix('[') else {
        return 0;
    };
    let name = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == ',';
    match listed.find(|c: char| !name(c)) {
        Some(end) if listed[end..].starts_with(']') => end + 2,
        _ => 0,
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

#[derive(Clone, Copy)]
enum Runs {
    Mysql(u32),
    MariaDb(u32),
    TiDb { feature: bool },
}

#[derive(Clone, Copy)]
enum Server {
    Versioned(u32),
    TiDb { features: bool },
}

impl Server {
    fn runs(self, gate: Runs) -> bool {
        match (self, gate) {
            (Server::Versioned(newest), Runs::Mysql(version) | Runs::MariaDb(version)) => {
                version <= newest
            }
            (Server::Versioned(_), Runs::TiDb { .. }) => false,
            (Server::TiDb { .. }, Runs::Mysql(_)) => true,
            (Server::TiDb { .. }, Runs::MariaDb(_)) => false,
            (Server::TiDb { features }, Runs::TiDb { feature }) => features || !feature,
        }
    }
}

fn gate_readings(script: &str, dialect: Dialect) -> Vec<String> {
    let mut gated: Vec<(Runs, Range<usize>, [Range<usize>; 2])> = Vec::new();
    let mut open = None;
    for token in scan(script, dialect) {
        if token.kind != Kind::Comment {
            continue;
        }
        let Range { start, end } = token.range.clone();
        let text = &script[token.range.clone()];
        let closer = if text.ends_with("*/") { 2 } else { 0 };
        match gate(text, dialect) {
            Some(Gate::Opens(version)) => open = Some((version, token.range)),
            Some(Gate::Closes) => {
                if let Some((version, opener)) = open.take() {
                    let whole = opener.start..end;
                    gated.push((Runs::Mysql(version), whole, [opener, token.range]));
                }
            }
            Some(Gate::MariaDb(version)) => {
                let digits = text[4..].chars().take_while(char::is_ascii_digit).count();
                let delimiters = [start..start + 4 + digits, end - closer..end];
                gated.push((Runs::MariaDb(version), token.range, delimiters));
            }
            Some(Gate::TiDb { opener, feature }) => {
                let delimiters = [start..start + opener, end - closer..end];
                gated.push((Runs::TiDb { feature }, token.range, delimiters));
            }
            None => {}
        }
    }
    if let Some((version, opener)) = open {
        let whole = opener.start..script.len();
        let delimiters = [opener, script.len()..script.len()];
        gated.push((Runs::Mysql(version), whole, delimiters));
    }
    let mut versions: Vec<u32> = gated
        .iter()
        .filter_map(|(gate, ..)| match gate {
            Runs::Mysql(version) | Runs::MariaDb(version) => Some(*version),
            Runs::TiDb { .. } => None,
        })
        .collect();
    versions.push(0);
    versions.sort_unstable();
    versions.dedup();
    let mut servers: Vec<Server> = versions.into_iter().map(Server::Versioned).collect();
    if !gated.is_empty() {
        servers.extend([false, true].map(|features| Server::TiDb { features }));
    }
    servers
        .into_iter()
        .map(|server| {
            let mut reading = script.to_string();
            for (gate, whole, delimiters) in &gated {
                let hidden = if server.runs(*gate) {
                    delimiters.as_slice()
                } else {
                    std::slice::from_ref(whole)
                };
                for range in hidden {
                    blank(&mut reading, range.clone());
                }
            }
            reading
        })
        .collect()
}

struct Lexer<'a> {
    script: &'a str,
    dialect: Dialect,
    position: usize,
    executable_comment: bool,
    escapes: Escapes,
    unterminated: bool,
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
    fn rest(&self) -> &'a str {
        &self.script[self.position..]
    }

    fn skip_whitespace(&mut self) {
        let rest = self.rest();
        self.position += rest.len() - rest.trim_start_matches(is_space).len();
    }

    fn comment(&mut self) -> bool {
        let rest = self.rest();
        if self.starts_line_comment(rest) {
            let end = match self.dialect {
                Dialect::Postgres => rest.find(['\n', '\r']),
                Dialect::Mysql | Dialect::Sqlite => rest.find('\n'),
            };
            self.position += end.unwrap_or(rest.len());
        } else if self.dialect.rules().version_comments && rest.starts_with("/*!") {
            let digits = rest[3..].chars().take_while(char::is_ascii_digit).count();
            self.position += 3 + digits;
            self.executable_comment = true;
        } else if self.executable_comment && rest.starts_with("*/") {
            self.position += 2;
            self.executable_comment = false;
        } else if rest.starts_with("/*") {
            self.skip_block_comment();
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
            Dialect::Postgres | Dialect::Sqlite => rest.starts_with("--"),
        }
    }

    fn skip_block_comment(&mut self) {
        let nests = self.dialect.rules().nested_comments;
        let bytes = self.rest().as_bytes();
        let mut index = 2;
        let mut depth = 1;
        while index < bytes.len() && depth > 0 {
            if bytes[index..].starts_with(b"*/") {
                depth -= 1;
                index += 2;
            } else if nests && bytes[index..].starts_with(b"/*") {
                depth += 1;
                index += 2;
            } else {
                index += 1;
            }
        }
        self.position += index.min(bytes.len());
    }

    fn consume(&mut self, first: char) -> Kind {
        match first {
            '\'' => self.quoted('\'', self.escapes.single),
            '"' => self.quoted('"', self.escapes.double),
            '`' if self.dialect.rules().backtick_names => self.quoted('`', false),
            '[' if self.dialect.rules().bracket_names => self.quoted(']', false),
            ';' => {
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
