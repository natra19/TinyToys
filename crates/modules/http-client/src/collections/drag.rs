//! Where a dragged row of the tree would go. Positions are pixels from the top of the list's
//! content; rows are 28 high.

use tt_http::store::RelPath;

use super::Target;
use super::tree::{self, Row};

pub(crate) const ROW: i32 = 28;

/// A row being dragged.
pub(crate) struct Drag {
    pub(crate) target: Target,
    /// As the tree shows it.
    pub(crate) name: String,
    pub(crate) drop: Option<Drop>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Drop {
    /// The folder it goes into; the root path for the collection.
    pub(crate) parent: RelPath,
    /// The sibling it goes before; `None` for the end.
    pub(crate) before: Option<String>,
    /// The insertion line: the row boundary and the depth it starts at.
    pub(crate) line: Option<(usize, i32)>,
    /// The row it goes into.
    pub(crate) into: Option<usize>,
}

/// The sibling after `rel` among the shown rows.
fn next_sibling(rows: &[Row], at: usize) -> Option<String> {
    let depth = rows[at].depth;
    rows[at + 1..]
        .iter()
        .take_while(|row| row.depth >= depth)
        .find(|row| row.depth == depth)
        .map(|row| row.target.rel().name().to_owned())
}

/// `None`: nothing would happen, or it may not go there.
pub(crate) fn drop_at(rows: &[Row], from: &Target, y: i32) -> Option<Drop> {
    if !matches!(from, Target::Request(..) | Target::Folder(..)) || y < 0 {
        return None;
    }
    let at = usize::try_from(y / ROW).ok()?;
    let row = rows.get(at)?;
    // never outside the collection, never into itself
    let moved = from.rel();
    if row.target.root() != from.root() || row.target.rel().starts_with(&moved) && at_is(row, from)
    {
        return None;
    }
    let rel = row.target.rel();
    let part = y % ROW;
    let line = |boundary: usize| Some((boundary, row.depth));
    let before = |name: Option<String>, boundary: usize| Drop {
        parent: rel.parent(),
        before: name,
        line: line(boundary),
        into: None,
    };
    let into = || Drop {
        parent: rel.clone(),
        before: None,
        line: None,
        into: Some(at),
    };
    let drop = match row.kind {
        tree::COLLECTION => into(),
        tree::FOLDER if part < ROW / 4 => before(Some(rel.name().to_owned()), at),
        tree::FOLDER if part >= ROW * 3 / 4 && !row.expanded => {
            before(next_sibling(rows, at), at + 1)
        }
        tree::FOLDER => into(),
        _ if part < ROW / 2 => before(Some(rel.name().to_owned()), at),
        _ => before(next_sibling(rows, at), at + 1),
    };
    (!drop.parent.starts_with(&moved)).then_some(drop)
}

/// Whether the row is the dragged one or inside it.
fn at_is(row: &Row, from: &Target) -> bool {
    row.target.root() == from.root() && row.target.rel().starts_with(&from.rel())
}

/// The children of a folder once `name` is before `before`; `None` when nothing changes.
pub(crate) fn reordered(names: &[String], name: &str, before: Option<&str>) -> Option<Vec<String>> {
    if before == Some(name) {
        return None;
    }
    let mut order: Vec<String> = names.iter().filter(|n| *n != name).cloned().collect();
    let at = before
        .and_then(|before| order.iter().position(|n| n == before))
        .unwrap_or(order.len());
    order.insert(at, name.to_owned());
    (order != names).then_some(order)
}
