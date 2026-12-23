use std::ops::Range;

use crate::Engine;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Comment,
    Word,
    Quoted,
    Semicolon,
    Symbol(char),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Token {
    pub kind: Kind,
    pub range: Range<usize>,
}

pub(crate) fn tokens(script: &str, engine: Engine) -> Vec<Token> {
    let mut tokens = scan(script, engine);
    tokens.retain(|token| token.kind != Kind::Comment);
    tokens
}

pub(crate) fn scan(script: &str, engine: Engine) -> Vec<Token> {
    Lexer {
        script,
        engine,
        position: 0,
        executable_comment: false,
    }
    .collect()
}

pub(crate) enum Gate {
    Opens(u32),
    Closes,
    MariaDb(u32),
}

pub(crate) fn gate(comment: &str, engine: Engine) -> Option<Gate> {
    if engine != Engine::Mysql {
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
    } else {
        (comment == "*/").then_some(Gate::Closes)
    }
}

pub(crate) fn readings(script: &str, engine: Engine) -> Vec<String> {
    let mut gated: Vec<(u32, Range<usize>, [Range<usize>; 2])> = Vec::new();
    let mut open = None;
    for token in scan(script, engine) {
        if token.kind != Kind::Comment {
            continue;
        }
        let Range { start, end } = token.range.clone();
        match gate(&script[token.range.clone()], engine) {
            Some(Gate::Opens(version)) => open = Some((version, token.range)),
            Some(Gate::Closes) => {
                if let Some((version, opener)) = open.take() {
                    gated.push((version, opener.start..end, [opener, token.range]));
                }
            }
            Some(Gate::MariaDb(version)) => {
                let text = &script[token.range.clone()];
                let digits = text[4..].chars().take_while(char::is_ascii_digit).count();
                let closer = if text.ends_with("*/") { 2 } else { 0 };
                let delimiters = [start..start + 4 + digits, end - closer..end];
                gated.push((version, token.range, delimiters));
            }
            None => {}
        }
    }
    if let Some((version, opener)) = open {
        let whole = opener.start..script.len();
        gated.push((version, whole, [opener, script.len()..script.len()]));
    }
    let mut versions: Vec<u32> = gated.iter().map(|(version, ..)| *version).collect();
    versions.push(0);
    versions.sort_unstable();
    versions.dedup();
    versions
        .into_iter()
        .map(|newest| {
            let mut reading = script.to_string();
            for (version, whole, delimiters) in &gated {
                let hidden = if *version > newest {
                    std::slice::from_ref(whole)
                } else {
                    delimiters.as_slice()
                };
                for range in hidden {
                    reading.replace_range(range.clone(), &" ".repeat(range.len()));
                }
            }
            reading
        })
        .collect()
}

struct Lexer<'a> {
    script: &'a str,
    engine: Engine,
    position: usize,
    executable_comment: bool,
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
        self.position += rest.len() - rest.trim_start().len();
    }

    fn comment(&mut self) -> bool {
        let rest = self.rest();
        if self.starts_line_comment(rest) {
            let end = match self.engine {
                Engine::Postgres => rest.find(['\n', '\r']),
                Engine::Mysql | Engine::Sqlite => rest.find('\n'),
            };
            self.position += end.unwrap_or(rest.len());
        } else if self.engine == Engine::Mysql && rest.starts_with("/*!") {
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
        match self.engine {
            Engine::Mysql => {
                rest.starts_with('#')
                    || rest
                        .strip_prefix("--")
                        .is_some_and(|after| after.chars().next().is_none_or(char::is_whitespace))
            }
            Engine::Postgres | Engine::Sqlite => rest.starts_with("--"),
        }
    }

    fn skip_block_comment(&mut self) {
        let nests = self.engine == Engine::Postgres;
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
        let mysql = self.engine == Engine::Mysql;
        match first {
            '\'' => self.quoted('\'', mysql),
            '"' => self.quoted('"', mysql),
            '`' if self.engine != Engine::Postgres => self.quoted('`', false),
            '[' if self.engine == Engine::Sqlite => self.quoted(']', false),
            ';' => {
                self.position += 1;
                Kind::Semicolon
            }
            '$' if self.engine == Engine::Postgres => self.dollar(),
            'e' | 'E' if self.engine == Engine::Postgres && self.rest()[1..].starts_with('\'') => {
                self.position += 1;
                self.quoted('\'', true)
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
        Kind::Quoted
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

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || (!c.is_ascii() && !c.is_whitespace())
}
