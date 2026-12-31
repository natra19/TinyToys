//! The headers each request gets written with, without comparing every pair of rows.

use std::collections::HashSet;
use std::rc::Rc;

use crate::model::{Request, Row};

/// The rows in effect from the levels above, each with its name in lower case.
pub(super) type Inherited<'a> = Rc<[(Rc<str>, &'a Row)]>;

/// What is in effect below a level: its checked rows replace outer rows of their names, and of
/// two rows of one name the last wins.
pub(super) fn level<'a>(above: &Inherited<'a>, rows: &'a [Row]) -> Inherited<'a> {
    let mut names: HashSet<Rc<str>> = HashSet::new();
    let mut own: Vec<(Rc<str>, &Row)> = Vec::new();
    for row in rows.iter().rev().filter(|row| row.enabled) {
        let name: Rc<str> = row.name.to_ascii_lowercase().into();
        if names.insert(name.clone()) {
            own.push((name, row));
        }
    }
    if own.is_empty() {
        return above.clone();
    }
    own.reverse();
    above
        .iter()
        .filter(|(name, _)| !names.contains(name))
        .cloned()
        .chain(own)
        .collect()
}

/// The request's headers behind the inherited ones it does not replace or skip.
pub(super) fn headers<'a>(inherited: &Inherited<'a>, request: &'a Request) -> Vec<&'a Row> {
    let replaced: HashSet<String> = request
        .headers
        .iter()
        .filter(|header| header.enabled)
        .map(|header| header.name.to_ascii_lowercase())
        .chain(request.skip_headers.iter().map(|n| n.to_ascii_lowercase()))
        .collect();
    inherited
        .iter()
        .filter(|(name, _)| !replaced.contains(&**name))
        .map(|(_, row)| *row)
        .chain(&request.headers)
        .collect()
}
