//! `{{name}}`, `\{{` and `\\{{name}}`.

use std::ops::Range;

/// Longest name, in characters.
const MAX_NAME: usize = 100;
/// How far behind `{{` the closing braces are looked for. It holds the longest name with
/// spaces around it and keeps a text full of `{{` from costing quadratic time.
const MAX_INNER: usize = 512;

/// One reference in a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference<'a> {
    /// The bytes of `{{…}}`.
    pub range: Range<usize>,
    /// Without braces and spaces; a dynamic value starts with `$`.
    pub name: &'a str,
}

pub(crate) enum Token<'a> {
    Text(&'a str),
    /// `\{{`: the braces alone, to be sent as they are.
    Escaped(&'a str),
    Reference(Reference<'a>),
}

pub(crate) fn tokens(text: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut done = 0;
    let mut from = 0;
    while let Some(found) = text[from..].find("{{") {
        let open = from + found;
        let slashes = text.as_bytes()[done..open]
            .iter()
            .rev()
            .take_while(|&&b| b == b'\\')
            .count();
        let reference = reference_at(text, open);
        match (slashes, reference) {
            (1, _) => {
                tokens.push(Token::Text(&text[done..open - 1]));
                tokens.push(Token::Escaped(&text[open..open + 2]));
                done = open + 2;
                from = done;
            }
            (_, Some(reference)) => {
                // Of two backslashes one remains; no other backslash is touched.
                let end = open - usize::from(slashes >= 2);
                tokens.push(Token::Text(&text[done..end]));
                done = reference.range.end;
                from = done;
                tokens.push(Token::Reference(reference));
            }
            (_, None) => from = open + 1,
        }
    }
    tokens.push(Token::Text(&text[done..]));
    tokens
}

fn reference_at(text: &str, open: usize) -> Option<Reference<'_>> {
    let start = open + 2;
    let mut limit = text.len().min(start + MAX_INNER);
    while !text.is_char_boundary(limit) {
        limit -= 1;
    }
    let close = start + text[start..limit].find("}}")?;
    let name = text[start..close].trim_matches([' ', '\t']);
    is_name(name.strip_prefix('$').unwrap_or(name)).then_some(Reference {
        range: open..close + 2,
        name,
    })
}

fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= MAX_NAME
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// The references of a text, for highlighting; escaped braces are not among them.
pub fn references(text: &str) -> Vec<Reference<'_>> {
    tokens(text)
        .into_iter()
        .filter_map(|token| match token {
            Token::Reference(reference) => Some(reference),
            Token::Text(_) | Token::Escaped(_) => None,
        })
        .collect()
}

/// Whether the text is nothing but references and white space, so it holds no literal value.
pub fn only_references(text: &str) -> bool {
    let mut found = false;
    let rest_is_blank = tokens(text).into_iter().all(|token| match token {
        Token::Text(text) => text.trim().is_empty(),
        Token::Escaped(_) => false,
        Token::Reference(_) => {
            found = true;
            true
        }
    });
    found && rest_is_blank
}
