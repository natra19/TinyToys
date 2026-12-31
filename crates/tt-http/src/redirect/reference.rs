//! `Location` against the URL it answers: reference resolution of RFC 3986, section 5.

use crate::assemble::{Url, Wire};

/// The target of a redirect, or `None` when `location` cannot be used: empty, not http or
/// https, or with a user name. Secrets the request knows stay hidden in the result.
pub(super) fn resolve(wire: &Wire, location: &str) -> Option<Url> {
    let location = location.trim();
    if location.is_empty() {
        return None;
    }
    let base = wire.url.full();
    let target = join(base.expose(), location)?;
    // What the server wrote may repeat a secret; marks of the old URL cover relative parts.
    Url::parse(&wire.secrets.mark(&target)).ok()
}

/// RFC 3986, 5.2.2. `base` is an absolute http or https URL without a fragment. The fragment of
/// the result is dropped.
pub(super) fn join(base: &str, reference: &str) -> Option<String> {
    let reference = reference.split('#').next().unwrap_or(reference);
    let (scheme, rest) = base.split_once("://")?;
    let at = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, path_and_query) = rest.split_at(at);
    let (base_path, base_query) = split_query(path_and_query);

    if let Some((name, after)) = split_scheme(reference) {
        // A scheme without an authority (`http:g`) is not a web address.
        let after = after.strip_prefix("//")?;
        return Some(with_authority(name, after));
    }
    if let Some(after) = reference.strip_prefix("//") {
        return Some(with_authority(scheme, after));
    }
    let (path, query) = split_query(reference);
    let (path, query) = if path.is_empty() {
        (base_path.to_owned(), query.or(base_query))
    } else if path.starts_with('/') {
        (remove_dot_segments(path), query)
    } else {
        // 5.2.3: the reference replaces everything after the last slash of the base path.
        let directory = base_path.rfind('/').map_or("/", |at| &base_path[..=at]);
        (remove_dot_segments(&format!("{directory}{path}")), query)
    };
    Some(assemble(scheme, authority, &path, query))
}

fn with_authority(scheme: &str, rest: &str) -> String {
    let at = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, path_and_query) = rest.split_at(at);
    let (path, query) = split_query(path_and_query);
    assemble(scheme, authority, &remove_dot_segments(path), query)
}

fn assemble(scheme: &str, authority: &str, path: &str, query: Option<&str>) -> String {
    let query = query.map(|query| format!("?{query}")).unwrap_or_default();
    format!("{scheme}://{authority}{path}{query}")
}

fn split_query(text: &str) -> (&str, Option<&str>) {
    match text.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (text, None),
    }
}

fn split_scheme(reference: &str) -> Option<(&str, &str)> {
    let (name, rest) = reference.split_once(':')?;
    let valid = name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid.then_some((name, rest))
}

/// RFC 3986, 5.2.4, for a path that is empty or starts with `/`.
fn remove_dot_segments(path: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut segments = path.split('/').skip(1).peekable();
    while let Some(segment) = segments.next() {
        let is_last = segments.peek().is_none();
        match segment {
            "." | ".." => {
                if segment == ".." {
                    kept.pop();
                }
                if is_last {
                    kept.push("");
                }
            }
            segment => kept.push(segment),
        }
    }
    if path.is_empty() {
        return String::new();
    }
    format!("/{}", kept.join("/"))
}
