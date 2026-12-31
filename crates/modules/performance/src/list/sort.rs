//! Sorting. Missing values go last in both directions; ties go by name, then PID.

use std::cmp::Ordering;

use tt_core::fold::fold;
use tt_core::perf::ProcessIdentity;

use super::Row;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Pid,
    #[default]
    Cpu,
    Memory,
    Io,
    Gpu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub key: SortKey,
    pub descending: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self {
            key: SortKey::Cpu,
            descending: true,
        }
    }
}

impl Sort {
    /// The sort after a header is chosen: the same one again reverses; a new text column
    /// starts ascending and a new number column descending.
    pub fn chosen(self, key: SortKey) -> Self {
        let descending = if self.key == key {
            !self.descending
        } else {
            key != SortKey::Name
        };
        Self { key, descending }
    }
}

/// A row with what its ordering needs.
pub(super) struct Sortable {
    pub(super) row: Row,
    folded_name: String,
    /// The lowest PID of a group.
    pid: u32,
    /// The processes the row stands for.
    pub(super) processes: Vec<ProcessIdentity>,
}

impl Sortable {
    pub(super) fn new(row: Row, pid: u32, processes: Vec<ProcessIdentity>) -> Self {
        let folded_name = fold(&row.name);
        Self {
            row,
            folded_name,
            pid,
            processes,
        }
    }
}

pub(super) fn compare(sort: Sort, a: &Sortable, b: &Sortable) -> Ordering {
    let directed = |order: Ordering| {
        if sort.descending {
            order.reverse()
        } else {
            order
        }
    };
    let (x, y) = (&a.row, &b.row);
    let primary = match sort.key {
        SortKey::Name => directed(a.folded_name.cmp(&b.folded_name)),
        SortKey::Pid => directed(a.pid.cmp(&b.pid)),
        SortKey::Cpu => values(x.cpu.ok(), y.cpu.ok(), directed),
        SortKey::Memory => values(x.memory.ok(), y.memory.ok(), directed),
        SortKey::Io => values(x.io.ok(), y.io.ok(), directed),
        SortKey::Gpu => values(x.gpu.ok(), y.gpu.ok(), directed),
    };
    primary
        .then_with(|| a.folded_name.cmp(&b.folded_name))
        .then_with(|| a.pid.cmp(&b.pid))
}

fn values<T: PartialOrd>(
    a: Option<T>,
    b: Option<T>,
    directed: impl Fn(Ordering) -> Ordering,
) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => directed(a.partial_cmp(&b).unwrap_or(Ordering::Equal)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}
