//! SQL tokens, strict enough that any change of meaning by a formatter changes them.

use std::ops::Range;

/// Operators of more than one character, longest first.
const OPERATORS: [&str; 28] = [
    "->>", "<=>", "#>>", "!~*", ">=", "<=", "<>", "!=", "||", "::", "->", ":=", "<<", ">>", "&&",
    "!~", "~*", "+=", "-=", "*=", "/=", "=>", "==", "@>", "<@", "#>", "**", "//",
];

/// Words after which `#name` is a temporary table and not a MySQL comment.
const TABLE_WORDS: [&str; 5] = ["from", "join", "into", "table", "update"];

/// Words that may follow a temporary table on its line.
const AFTER_TABLE: [&str; 13] = [
    "where", "set", "as", "on", "values", "select", "order", "group", "union", "inner", "left",
    "right", "join",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// A keyword, name or number.
    Word,
    /// `@v`, `:name`, `$1`, `?`.
    Variable,
    /// `#temp`.
    TempName,
    /// A string, quoted name or dollar quote, with its prefix.
    Literal,
    BlockComment,
    /// `-- ...` or `# ...`, up to the line break.
    LineComment,
    Symbol,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Token {
    pub(super) range: Range<usize>,
    pub(super) kind: Kind,
}

impl Token {
    /// The text that must survive formatting.
    pub(super) fn text<'a>(&self, source: &'a str) -> &'a str {
        let text = &source[self.range.clone()];
        match self.kind {
            Kind::LineComment => text.trim_end(),
            _ => text,
        }
    }
}

pub(super) struct Tokens {
    pub(super) tokens: Vec<Token>,
    /// A literal or block comment runs to the end of the text.
    unterminated: bool,
}

/// The tokens, and whether a backslash escapes in quoted text. Dialects differ: the reading that
/// closes every quote wins. `None` when both do and they disagree.
pub(super) fn read(text: &str) -> Option<(Vec<Token>, bool)> {
    let escaping = tokenize(text, true);
    if !text.contains('\\') {
        return Some((escaping.tokens, true));
    }
    let plain = tokenize(text, false);
    match (escaping.unterminated, plain.unterminated) {
        (false, false) if escaping.tokens != plain.tokens => None,
        (true, false) => Some((plain.tokens, false)),
        _ => Some((escaping.tokens, true)),
    }
}

/// Whitespace between the tokens is all that is left out.
pub(super) fn tokenize(text: &str, escapes: bool) -> Tokens {
    let mut found = Tokens {
        tokens: Vec::new(),
        unterminated: false,
    };
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        if c.is_whitespace() {
            at += c.len_utf8();
            continue;
        }
        let previous = found.tokens.last().map(|t| &text[t.range.clone()]);
        let (length, kind, closed) = next(&text[at..], c, previous, escapes);
        let length = length.max(c.len_utf8());
        found.unterminated |= !closed;
        found.tokens.push(Token {
            range: at..at + length,
            kind,
        });
        at += length;
    }
    found
}

/// The length and kind of the token at the start of `rest`, and whether it was closed.
fn next(rest: &str, first: char, previous: Option<&str>, escapes: bool) -> (usize, Kind, bool) {
    if rest.starts_with("--") {
        return (line_end(rest), Kind::LineComment, true);
    }
    if let Some(body) = rest.strip_prefix("/*") {
        let end = body.find("*/");
        let length = end.map_or(rest.len(), |end| end + 4);
        return (length, Kind::BlockComment, end.is_some());
    }
    let literal = |(length, closed): (usize, bool)| (length, Kind::Literal, closed);
    match first {
        '\'' | '"' | '`' => literal(quoted(rest, first, escapes)),
        '[' => literal(quoted(rest, ']', false)),
        '$' if dollar_quote(rest).is_some() => literal(dollar_quote(rest).unwrap_or((1, false))),
        '#' if is_temp_name(rest, previous) => (1 + name_end(&rest[1..]), Kind::TempName, true),
        '#' if !OPERATORS.iter().any(|o| rest.starts_with(o)) && !rest.starts_with("#-") => {
            (line_end(rest), Kind::LineComment, true)
        }
        c if is_word(c) => word(rest, escapes),
        '.' if rest[1..].starts_with(|c: char| c.is_ascii_digit())
            && !previous.is_some_and(|p| p.ends_with(|c| is_word(c) || c == ')')) =>
        {
            (1 + name_end(&rest[1..]), Kind::Word, true)
        }
        '@' | '$' | ':' if rest[1..].starts_with(is_word) => {
            (1 + name_end(&rest[1..]), Kind::Variable, true)
        }
        '?' if !rest[1..].starts_with(['|', '&']) => (1, Kind::Variable, true),
        _ => {
            let operator = OPERATORS.iter().find(|o| rest.starts_with(*o));
            let length = operator.map_or(first.len_utf8(), |o| o.len());
            (length, Kind::Symbol, true)
        }
    }
}

/// A lone `\r` is not a line break.
fn line_end(rest: &str) -> usize {
    rest.find('\n').unwrap_or(rest.len())
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn name_end(rest: &str) -> usize {
    rest.find(|c| !is_word(c)).unwrap_or(rest.len())
}

/// `#name` or `##name` where a table is expected, and nothing comment-like after it.
fn is_temp_name(rest: &str, previous: Option<&str>) -> bool {
    let name = rest.trim_start_matches('#');
    let end = name_end(name);
    if end == 0 || rest.len() - name.len() > 2 {
        return false;
    }
    let after = &name[end..];
    if after.starts_with('.') {
        return true;
    }
    let after = after[..line_end(after)].trim_start();
    let next = &after[..name_end(after)];
    previous.is_some_and(|p| TABLE_WORDS.iter().any(|w| p.eq_ignore_ascii_case(w)))
        && (after.is_empty()
            || after.starts_with(['(', ';', ',', ')'])
            || AFTER_TABLE.iter().any(|w| next.eq_ignore_ascii_case(w)))
}

/// A word with the dots inside it, the sign of an exponent, and a string glued to it (`N'x'`,
/// `U&'x'`, `q'[x]'`).
fn word(rest: &str, escapes: bool) -> (usize, Kind, bool) {
    let bytes = rest.as_bytes();
    let number = bytes.first().is_some_and(u8::is_ascii_digit);
    let mut end = 0;
    for (index, c) in rest.char_indices() {
        let next_is_word = rest[index + c.len_utf8()..].starts_with(is_word);
        let exponent = number
            && matches!(c, '+' | '-')
            && index > 0
            && matches!(bytes[index - 1], b'e' | b'E')
            && next_is_word;
        if !(is_word(c) || exponent || (c == '.' && next_is_word)) {
            break;
        }
        end = index + c.len_utf8();
    }
    let (head, tail) = rest.split_at(end);
    if head.eq_ignore_ascii_case("u") && (tail.starts_with("&'") || tail.starts_with("&\"")) {
        let quote = if tail.starts_with("&'") { '\'' } else { '"' };
        let (length, closed) = quoted(&tail[1..], quote, escapes);
        return (end + 1 + length, Kind::Literal, closed);
    }
    let q_quote = head.eq_ignore_ascii_case("q") || head.eq_ignore_ascii_case("nq");
    match tail.chars().next() {
        Some('\'') if q_quote && tail.len() > 1 => {
            let (length, closed) = delimited(tail);
            (end + length, Kind::Literal, closed)
        }
        Some(quote @ ('\'' | '"')) => {
            let escapes = escapes || head.eq_ignore_ascii_case("e");
            let (length, closed) = quoted(tail, quote, escapes);
            (end + length, Kind::Literal, closed)
        }
        _ => (end, Kind::Word, true),
    }
}

/// Oracle's `'[ ... ]'` after `q`.
fn delimited(rest: &str) -> (usize, bool) {
    let Some(open) = rest[1..].chars().next() else {
        return (rest.len(), false);
    };
    let close = match open {
        '[' => ']',
        '{' => '}',
        '(' => ')',
        '<' => '>',
        other => other,
    };
    let body = 1 + open.len_utf8();
    let end = format!("{close}'");
    rest[body..]
        .find(&end)
        .map_or((rest.len(), false), |at| (body + at + end.len(), true))
}

/// Up to the closing quote; a doubled quote does not close, nor one behind an escape.
fn quoted(rest: &str, close: char, escapes: bool) -> (usize, bool) {
    let mut chars = rest.char_indices().skip(1).peekable();
    while let Some((index, c)) = chars.next() {
        if c == '\\' && escapes {
            chars.next();
        } else if c == close {
            if chars.peek().is_some_and(|&(_, next)| next == close) {
                chars.next();
            } else {
                return (index + c.len_utf8(), true);
            }
        }
    }
    (rest.len(), false)
}

/// `$$ ... $$` or `$tag$ ... $tag$`.
fn dollar_quote(rest: &str) -> Option<(usize, bool)> {
    let tag_end = rest[1..].find(|c| !is_word(c))? + 1;
    if rest.as_bytes()[tag_end] != b'$' || rest[1..].starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let tag = &rest[..=tag_end];
    let body = &rest[tag.len()..];
    let end = body.find(tag);
    Some((
        end.map_or(rest.len(), |end| end + 2 * tag.len()),
        end.is_some(),
    ))
}

/// Joins the tokens with the whitespace between them, using `line_break`; breaks inside a token
/// stay. Whitespace after the last token is dropped.
pub(super) fn with_line_break(text: &str, tokens: &[Token], line_break: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for token in tokens {
        let gap = text[at..token.range.start].replace("\r\n", "\n");
        out.push_str(&gap.replace('\n', line_break));
        out.push_str(token.text(text));
        at = token.range.end;
    }
    out
}
