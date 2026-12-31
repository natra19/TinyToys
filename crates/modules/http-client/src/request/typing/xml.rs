//! Closing tags in an XML body.

use super::Change;

/// The elements that are open at the end of `text`, and whether it ends inside a tag,
/// a comment or the like.
fn open_elements(text: &str) -> (Vec<&str>, bool) {
    let mut stack = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        let special = [
            ("<!--", "-->"),
            ("<![CDATA[", "]]>"),
            ("<?", "?>"),
            ("<!", ">"),
        ];
        if let Some((_, end)) = special.iter().find(|(start, _)| rest.starts_with(start)) {
            match rest.find(end) {
                Some(found) => rest = &rest[found + end.len()..],
                None => return (stack, true),
            }
            continue;
        }
        let Some(length) = tag_end(rest) else {
            return (stack, true);
        };
        let tag = &rest[1..length];
        if let Some(name) = tag.strip_prefix('/') {
            if let Some(found) = stack.iter().rposition(|open| *open == name.trim_end()) {
                stack.truncate(found);
            }
        } else if !tag.ends_with('/') {
            let name = name_of(tag);
            if !name.is_empty() {
                stack.push(name);
            }
        }
        rest = &rest[length + 1..];
    }
    (stack, false)
}

/// The byte of the `>` that ends the tag at the start of `text`; quotes may hold one.
fn tag_end(text: &str) -> Option<usize> {
    let mut quote = None;
    for (at, c) in text.char_indices().skip(1) {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '>' => return Some(at),
            None if c == '<' => return None,
            None => {}
        }
    }
    None
}

fn name_of(tag: &str) -> &str {
    let part = |c: char| c.is_alphanumeric() || "_-.:".contains(c);
    let starts = tag
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_' || c == ':');
    let end = tag.find(|c| !part(c)).unwrap_or(tag.len());
    if starts { &tag[..end] } else { "" }
}

/// The name of the start tag that `text` ends with, once a `>` closes it.
fn pending(text: &str) -> Option<&str> {
    let at = text.rfind('<')?;
    let tag = &text[at + 1..];
    let name = name_of(tag);
    if name.is_empty() || tag.ends_with('/') {
        return None;
    }
    // a `<` inside a comment or CDATA opens nothing
    let (_, inside) = open_elements(&text[..at]);
    let quoted = tag.matches('"').count() % 2 == 1 || tag.matches('\'').count() % 2 == 1;
    (!inside && !quoted && !tag.contains('>')).then_some(name)
}

/// `text` ends with a start tag.
pub(super) fn opens(text: &str) -> bool {
    text.strip_suffix('>')
        .is_some_and(|before| pending(before).is_some())
}

pub(super) fn typed(text: &str, at: usize, c: char) -> Option<Change> {
    let before = &text[..at];
    match c {
        '>' => {
            let name = pending(before)?;
            let closing = format!("</{name}>");
            (!text[at..].starts_with(&closing))
                .then(|| Change::at(at, at, format!(">{closing}"), at + 1))
        }
        '/' => {
            let start = before.strip_suffix('<')?;
            let (stack, inside) = open_elements(start);
            let name = stack.last().filter(|_| !inside)?;
            // the rest of a closing tag may be there already
            if text[at..].starts_with(name) {
                return None;
            }
            let insert = format!("/{name}>");
            let caret = at + insert.len();
            Some(Change::at(at, at, insert, caret))
        }
        _ => None,
    }
}
