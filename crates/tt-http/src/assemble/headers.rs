//! Inherited and request headers, and the refusals about them.

use std::collections::HashSet;

use super::wire::{Header, HeaderSource};
use super::{AssembleError, Input};
use crate::model::{Collection, Folder, Request, Row};
use crate::vars::Resolver;

/// Windows refuses these twice.
const ONCE: [&str; 11] = [
    "Authorization",
    "Content-Type",
    "Date",
    "From",
    "Host",
    "If-Modified-Since",
    "Max-Forwards",
    "Proxy-Authorization",
    "Range",
    "Referer",
    "User-Agent",
];
const OWNED: [&str; 2] = ["Transfer-Encoding", "Content-Length"];

pub(crate) use crate::mask::is_credential_header as is_credential;

/// An RFC 9110 token: what a method and a header name must be.
pub(crate) fn is_token(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// A header name as a file or another tool gets it: still a token when every variable it names
/// is filled in, so that the name itself cannot add text of its own.
pub(crate) fn is_header_name(name: &str) -> bool {
    let mut filled = String::with_capacity(name.len());
    let mut done = 0;
    for reference in crate::vars::references(name) {
        filled.push_str(&name[done..reference.range.start]);
        filled.push('a');
        done = reference.range.end;
    }
    filled.push_str(&name[done..]);
    is_token(&filled)
}

pub(crate) fn check(headers: &[Header]) -> Result<(), AssembleError> {
    for (at, header) in headers.iter().enumerate() {
        if let Some(owned) = OWNED.iter().find(|name| header.is(name)) {
            return Err(AssembleError::HeaderOwned((*owned).to_owned()));
        }
        if let Some(once) = ONCE.iter().find(|name| header.is(name))
            && headers[..at].iter().any(|other| other.is(once))
        {
            return Err(AssembleError::HeaderTwice((*once).to_owned()));
        }
    }
    Ok(())
}

/// An enabled row with a name or a value; the empty last row of a table is neither.
fn is_set(row: &Row) -> bool {
    row.enabled && !(row.name.is_empty() && row.value.is_empty())
}

/// A row of the collection or a folder, with the name of where it is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InheritedRow<'a> {
    pub from: &'a str,
    pub row: &'a Row,
}

fn levels<'a>(
    collection: Option<&'a Collection>,
    folders: &'a [&'a Folder],
) -> impl Iterator<Item = (&'a str, &'a [Row])> {
    collection
        .map(|c| (c.name.as_str(), c.headers.as_slice()))
        .into_iter()
        .chain(
            folders
                .iter()
                .map(|f| (f.name.as_str(), f.headers.as_slice())),
        )
}

/// The headers a request inherits, as written, for the dimmed rows: collection, then folders
/// outer to inner. A name set at an inner level (the request included) replaces all outer rows
/// of that name; unchecked rows of the request are not among them.
pub fn inherited_headers<'a>(
    collection: Option<&'a Collection>,
    folders: &'a [&'a Folder],
    request: &Request,
) -> Vec<InheritedRow<'a>> {
    let mut taken: HashSet<String> = request
        .headers
        .iter()
        .filter(|row| is_set(row))
        .map(|row| row.name.to_ascii_lowercase())
        .chain(request.skip_headers.iter().map(|n| n.to_ascii_lowercase()))
        .collect();
    let levels: Vec<_> = levels(collection, folders).collect();
    let mut kept = Vec::new();
    for (from, rows) in levels.into_iter().rev() {
        let set = rows.iter().filter(|row| is_set(row));
        let level: Vec<_> = set
            .clone()
            .filter(|row| !taken.contains(&row.name.to_ascii_lowercase()))
            .map(|row| InheritedRow { from, row })
            .collect();
        taken.extend(set.map(|row| row.name.to_ascii_lowercase()));
        kept.push(level);
    }
    kept.into_iter().rev().flatten().collect()
}

/// The inherited and request headers with variables filled in. Names are compared after
/// filling them in, and the value of a replaced row is never looked at.
pub(crate) fn merged(resolver: &mut Resolver, input: &Input) -> Result<Vec<Header>, AssembleError> {
    let request = input.request;
    let skip: HashSet<String> = request
        .skip_headers
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();
    let own = (None, request.headers.as_slice());
    let all = levels(input.collection, input.folders)
        .map(|(from, rows)| (Some(from), rows))
        .chain([own]);

    let mut rows = Vec::new();
    for (level, (from, level_rows)) in all.enumerate() {
        for row in level_rows.iter().filter(|row| is_set(row)) {
            let before = resolver.touched();
            let name = resolver.resolve(&row.name)?;
            let tracked = resolver.touched() != before;
            let key = name.expose().to_ascii_lowercase();
            if from.is_none() || !skip.contains(&key) {
                rows.push((level, from, key, name, tracked, row));
            }
        }
    }
    let innermost: std::collections::HashMap<&str, usize> = rows
        .iter()
        .map(|(level, _, key, ..)| (key.as_str(), *level))
        .collect();

    let mut headers = Vec::new();
    for (level, from, key, name, tracked, row) in &rows {
        if innermost.get(key.as_str()) != Some(level) {
            continue;
        }
        let source = match from {
            Some(from) => HeaderSource::Inherited((*from).to_owned()),
            None => HeaderSource::Request,
        };
        let before = resolver.touched();
        let value = resolver.resolve(&row.value)?;
        let mut header = Header::marked(name.clone(), value, source)?;
        header.tracked = *tracked || resolver.touched() != before;
        headers.push(header);
    }
    Ok(headers)
}
