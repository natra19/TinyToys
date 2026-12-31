//! Tokens of JSON with comments, as ranges of the source.

use crate::position::position;
use crate::{Error, SyntaxError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    OpenObject,
    CloseObject,
    OpenArray,
    CloseArray,
    Colon,
    Comma,
    String,
    Number,
    True,
    False,
    Null,
    LineComment,
    BlockComment,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Token {
    pub(crate) kind: Kind,
    pub(crate) start: usize,
    pub(crate) end: usize,
    /// A line break precedes this token, after the previous one.
    pub(crate) line_before: bool,
}

impl Token {
    pub(crate) fn text<'a>(&self, source: &'a str) -> &'a str {
        &source[self.start..self.end]
    }

    pub(crate) fn is_comment(&self) -> bool {
        matches!(self.kind, Kind::LineComment | Kind::BlockComment)
    }
}

pub(crate) struct Lexer<'a> {
    source: &'a str,
    at: usize,
}

pub(crate) fn error_at(source: &str, offset: usize, reason: &str) -> Error {
    Error::Syntax(SyntaxError {
        at: position(source, offset),
        reason: reason.to_owned(),
    })
}

impl<'a> Lexer<'a> {
    pub(crate) fn new(source: &'a str) -> Self {
        let at = source.len() - source.trim_start_matches('\u{feff}').len();
        Lexer { source, at }
    }

    /// The next token, or `None` at the end.
    pub(crate) fn next_token(&mut self) -> Result<Option<Token>, Error> {
        let bytes = self.source.as_bytes();
        let mut line_before = false;
        while let Some(&byte @ (b' ' | b'\t' | b'\r' | b'\n')) = bytes.get(self.at) {
            line_before |= byte == b'\n';
            self.at += 1;
        }
        let start = self.at;
        let Some(&first) = bytes.get(start) else {
            return Ok(None);
        };
        let kind = match first {
            b'{' => self.single(Kind::OpenObject),
            b'}' => self.single(Kind::CloseObject),
            b'[' => self.single(Kind::OpenArray),
            b']' => self.single(Kind::CloseArray),
            b':' => self.single(Kind::Colon),
            b',' => self.single(Kind::Comma),
            b'"' => self.string()?,
            b'/' => self.comment()?,
            b'-' | b'0'..=b'9' => self.number()?,
            _ => self.word()?,
        };
        Ok(Some(Token {
            kind,
            start,
            end: self.at,
            line_before,
        }))
    }

    fn single(&mut self, kind: Kind) -> Kind {
        self.at += 1;
        kind
    }

    fn string(&mut self) -> Result<Kind, Error> {
        let bytes = self.source.as_bytes();
        let start = self.at;
        self.at += 1;
        while let Some(&byte) = bytes.get(self.at) {
            match byte {
                b'"' => return Ok(self.single(Kind::String)),
                b'\\' => self.escape()?,
                0..=0x1F => {
                    return Err(error_at(
                        self.source,
                        self.at,
                        "control character in string",
                    ));
                }
                _ => self.at += 1,
            }
        }
        Err(error_at(self.source, start, "unterminated string"))
    }

    fn escape(&mut self) -> Result<(), Error> {
        let bytes = self.source.as_bytes();
        let valid = match bytes.get(self.at + 1) {
            Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => Some(2),
            Some(b'u') => bytes
                .get(self.at + 2..self.at + 6)
                .filter(|hex| hex.iter().all(u8::is_ascii_hexdigit))
                .map(|_| 6),
            _ => None,
        };
        let length = valid.ok_or_else(|| error_at(self.source, self.at, "invalid escape"))?;
        self.at += length;
        Ok(())
    }

    fn comment(&mut self) -> Result<Kind, Error> {
        let rest = &self.source[self.at..];
        if rest.starts_with("//") {
            self.at += rest.find(['\r', '\n']).unwrap_or(rest.len());
            Ok(Kind::LineComment)
        } else if let Some(body) = rest.strip_prefix("/*") {
            let end = body
                .find("*/")
                .ok_or_else(|| error_at(self.source, self.at, "unterminated comment"))?;
            self.at += end + 4;
            Ok(Kind::BlockComment)
        } else {
            Err(error_at(self.source, self.at, "unexpected character"))
        }
    }

    fn number(&mut self) -> Result<Kind, Error> {
        let bytes = self.source.as_bytes();
        let start = self.at;
        let digits = |at: &mut usize| {
            let from = *at;
            while bytes.get(*at).is_some_and(u8::is_ascii_digit) {
                *at += 1;
            }
            *at > from
        };
        let mut at = start + usize::from(bytes[start] == b'-');
        let leading_zero = bytes.get(at) == Some(&b'0');
        let integer = at;
        let mut valid = digits(&mut at) && !(leading_zero && at - integer > 1);
        if bytes.get(at) == Some(&b'.') {
            at += 1;
            valid &= digits(&mut at);
        }
        if matches!(bytes.get(at), Some(b'e' | b'E')) {
            at += 1;
            at += usize::from(matches!(bytes.get(at), Some(b'+' | b'-')));
            valid &= digits(&mut at);
        }
        valid &= !bytes.get(at).is_some_and(|b| is_word(*b));
        if !valid {
            return Err(error_at(self.source, start, "invalid number"));
        }
        self.at = at;
        Ok(Kind::Number)
    }

    fn word(&mut self) -> Result<Kind, Error> {
        let bytes = self.source.as_bytes();
        let start = self.at;
        while bytes.get(self.at).is_some_and(|b| is_word(*b)) {
            self.at += 1;
        }
        match &bytes[start..self.at] {
            b"true" => Ok(Kind::True),
            b"false" => Ok(Kind::False),
            b"null" => Ok(Kind::Null),
            b"" => Err(error_at(self.source, start, "unexpected character")),
            _ => Err(error_at(self.source, start, "expected a value")),
        }
    }
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'+' | b'-')
}

/// The text of a string token, without quotes and escapes; an unpaired surrogate stays as
/// written. The token must be valid.
pub(crate) fn unescape(token: &str) -> String {
    decode(token, Lone::AsWritten)
}

/// Like [`unescape`], but two tokens give the same text only if they mean the same string: an
/// unpaired surrogate is U+0000 and its `uXXXX` in lower case, and U+0000 is doubled.
pub(crate) fn identity(token: &str) -> String {
    decode(token, Lone::Marked)
}

#[derive(Clone, Copy, PartialEq)]
enum Lone {
    AsWritten,
    Marked,
}

fn decode(token: &str, lone: Lone) -> String {
    let inner = token.get(1..token.len().saturating_sub(1)).unwrap_or("");
    let mut out = String::with_capacity(inner.len());
    let mut rest = inner;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let used = match rest.as_bytes().get(1) {
            Some(b'u') => push_unicode(&mut out, rest, lone),
            Some(&other) => {
                out.push(match other {
                    b'b' => '\u{8}',
                    b'f' => '\u{c}',
                    b'n' => '\n',
                    b'r' => '\r',
                    b't' => '\t',
                    other => char::from(other),
                });
                2
            }
            None => 1,
        };
        rest = &rest[used.min(rest.len())..];
    }
    out.push_str(rest);
    out
}

/// Pushes the character of a `\uXXXX` escape (or surrogate pair) and returns the bytes used.
fn push_unicode(out: &mut String, rest: &str, lone: Lone) -> usize {
    let unit = |at: usize| {
        let hex = rest.get(at + 2..at + 6)?;
        let marked = rest.get(at..at + 2) == Some("\\u");
        u32::from_str_radix(hex, 16).ok().filter(|_| marked)
    };
    let Some(first) = unit(0) else {
        out.push('\\');
        return 1;
    };
    if let Some(c) = char::from_u32(first) {
        out.push(c);
        if c == '\0' && lone == Lone::Marked {
            out.push(c);
        }
        return 6;
    }
    let low = unit(6).filter(|low| (0xDC00..0xE000).contains(low));
    let pair = low
        .filter(|_| first < 0xDC00)
        .and_then(|low| char::from_u32(0x10000 + ((first - 0xD800) << 10) + (low - 0xDC00)));
    match pair {
        Some(c) => {
            out.push(c);
            12
        }
        None => {
            match lone {
                Lone::AsWritten => out.push_str(&rest[..6]),
                Lone::Marked => {
                    out.push('\0');
                    out.push_str(&rest[1..6].to_ascii_lowercase());
                }
            }
            6
        }
    }
}
