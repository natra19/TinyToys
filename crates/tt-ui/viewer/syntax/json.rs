//! JSON and JSONC tokens.

use super::{Class, State};

/// A string longer than this is not looked at to see whether it is a key.
const KEY_LOOKAHEAD: usize = 64 * 1024;
/// The longest number or literal taken as one token.
const WORD: usize = 64;

pub(super) fn token(text: &[u8], at: usize, state: State, limit: usize) -> (usize, Class, State) {
    match state {
        State::JsonString { key } => string(text, at, key, limit),
        State::JsonLineComment => line_comment(text, at, limit),
        State::JsonBlockComment => block_comment(text, at, limit),
        _ => code(text, at),
    }
}

fn code(text: &[u8], at: usize) -> (usize, Class, State) {
    let next = text.get(at + 1).copied();
    match text[at] {
        b'"' => {
            let key = is_key(text, at);
            (at + 1, string_class(key), State::JsonString { key })
        }
        b'/' if next == Some(b'/') => (at + 2, Class::Comment, State::JsonLineComment),
        b'/' if next == Some(b'*') => (at + 2, Class::Comment, State::JsonBlockComment),
        b'{' | b'}' | b'[' | b']' | b':' | b',' => (at + 1, Class::Punct, State::Start),
        b if is_word(b) => {
            let len = text[at..]
                .iter()
                .take(WORD)
                .take_while(|&&b| is_word(b))
                .count();
            let class = match &text[at..at + len] {
                b"true" | b"false" | b"null" => Class::Literal,
                [b'-' | b'0'..=b'9', ..] => Class::Number,
                _ => Class::Plain,
            };
            (at + len, class, State::Start)
        }
        _ => (at + 1, Class::Plain, State::Start),
    }
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.' | b'_')
}

fn string_class(key: bool) -> Class {
    if key { Class::Key } else { Class::Str }
}

/// Whether a `:` follows the string that opens at `at`.
fn is_key(text: &[u8], at: usize) -> bool {
    let end = text.len().min(at + KEY_LOOKAHEAD);
    let mut i = at + 1;
    while i < end {
        match text[i] {
            b'\\' => i += 2,
            b'\n' => return false,
            b'"' => {
                let rest = text[i + 1..].iter().take(WORD);
                return rest.copied().find(|b| !b.is_ascii_whitespace()) == Some(b':');
            }
            _ => i += 1,
        }
    }
    false
}

fn string(text: &[u8], at: usize, key: bool, limit: usize) -> (usize, Class, State) {
    let class = string_class(key);
    let mut i = at;
    while i < text.len() {
        match text[i] {
            b'"' => return (i + 1, class, State::Start),
            // an unterminated string ends with its line
            b'\n' => return (i + 1, class, State::Start),
            b'\\' => i += 2,
            _ => i += 1,
        }
        if i >= limit {
            break;
        }
    }
    (i.min(text.len()), class, State::JsonString { key })
}

fn line_comment(text: &[u8], at: usize, limit: usize) -> (usize, Class, State) {
    let stop = text.len().min(limit.max(at + 1));
    match text[at..stop].iter().position(|&b| b == b'\n') {
        Some(found) => (at + found + 1, Class::Comment, State::Start),
        None => (stop, Class::Comment, State::JsonLineComment),
    }
}

fn block_comment(text: &[u8], at: usize, limit: usize) -> (usize, Class, State) {
    let mut i = at;
    while i < text.len() {
        if text[i..].starts_with(b"*/") {
            return (i + 2, Class::Comment, State::Start);
        }
        i += 1;
        if i >= limit {
            break;
        }
    }
    (i, Class::Comment, State::JsonBlockComment)
}
