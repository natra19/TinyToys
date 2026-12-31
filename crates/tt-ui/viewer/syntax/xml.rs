//! XML tokens: element names as keys, attribute names as numbers, attribute values as strings.

use super::{Class, State};

pub(super) fn token(text: &[u8], at: usize, state: State, limit: usize) -> (usize, Class, State) {
    match state {
        State::XmlName => name(text, at),
        State::XmlTag => tag(text, at),
        State::XmlValue(quote) => {
            until(text, at, limit, &[quote], Class::Str, state, State::XmlTag)
        }
        State::XmlComment => until(text, at, limit, b"-->", Class::Comment, state, State::Start),
        State::XmlInstruction => until(text, at, limit, b"?>", Class::Comment, state, State::Start),
        State::XmlCData => cdata(text, at, limit),
        State::XmlDeclaration(depth) => declaration(text, at, limit, depth),
        _ => content(text, at, limit),
    }
}

fn content(text: &[u8], at: usize, limit: usize) -> (usize, Class, State) {
    let rest = &text[at..];
    let openings: [(&[u8], Class, State); 6] = [
        (b"<!--", Class::Comment, State::XmlComment),
        (b"<![CDATA[", Class::Punct, State::XmlCData),
        (b"<?", Class::Comment, State::XmlInstruction),
        (b"<!", Class::Comment, State::XmlDeclaration(0)),
        (b"</", Class::Punct, State::XmlName),
        (b"<", Class::Punct, State::XmlName),
    ];
    if let Some(&(open, class, state)) = openings.iter().find(|o| rest.starts_with(o.0)) {
        return (at + open.len(), class, state);
    }
    let stop = text.len().min(limit.max(at + 1));
    let end = text[at..stop]
        .iter()
        .position(|&b| b == b'<')
        .map_or(stop, |found| at + found);
    (end, Class::Plain, State::Start)
}

fn ends_name(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, b'/' | b'>' | b'=' | b'<' | b'"' | b'\'')
}

fn name_end(text: &[u8], at: usize) -> usize {
    let len = text[at..]
        .iter()
        .take(256)
        .position(|&b| ends_name(b))
        .unwrap_or((text.len() - at).min(256));
    at + len
}

fn name(text: &[u8], at: usize) -> (usize, Class, State) {
    match name_end(text, at) {
        end if end > at => (end, Class::Key, State::XmlTag),
        _ => tag(text, at),
    }
}

fn tag(text: &[u8], at: usize) -> (usize, Class, State) {
    match text[at] {
        b'>' => (at + 1, Class::Punct, State::Start),
        b'/' | b'=' => (at + 1, Class::Punct, State::XmlTag),
        quote @ (b'"' | b'\'') => (at + 1, Class::Str, State::XmlValue(quote)),
        // a tag that was never closed
        b'<' => (at + 1, Class::Punct, State::XmlName),
        b if b.is_ascii_whitespace() => (at + 1, Class::Plain, State::XmlTag),
        _ => (name_end(text, at), Class::Number, State::XmlTag),
    }
}

/// Up to and including `close`, in the state `inside` until it is found.
fn until(
    text: &[u8],
    at: usize,
    limit: usize,
    close: &[u8],
    class: Class,
    inside: State,
    after: State,
) -> (usize, Class, State) {
    let mut i = at;
    while i < text.len() {
        if text[i..].starts_with(close) {
            return (i + close.len(), class, after);
        }
        i += 1;
        if i >= limit {
            break;
        }
    }
    (i, class, inside)
}

fn cdata(text: &[u8], at: usize, limit: usize) -> (usize, Class, State) {
    if text[at..].starts_with(b"]]>") {
        return (at + 3, Class::Punct, State::Start);
    }
    let mut i = at + 1;
    while i < text.len() && i < limit && !text[i..].starts_with(b"]]>") {
        i += 1;
    }
    (i, Class::Plain, State::XmlCData)
}

fn declaration(text: &[u8], at: usize, limit: usize, depth: u8) -> (usize, Class, State) {
    let mut depth = depth;
    let mut i = at;
    while i < text.len() {
        match text[i] {
            b'[' => depth = depth.saturating_add(1),
            b']' => depth = depth.saturating_sub(1),
            b'>' if depth == 0 => return (i + 1, Class::Comment, State::Start),
            _ => {}
        }
        i += 1;
        if i >= limit {
            break;
        }
    }
    (i, Class::Comment, State::XmlDeclaration(depth))
}
