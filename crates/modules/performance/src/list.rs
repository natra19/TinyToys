//! The rows of the Processes tab: filter, grouping, sorting, expansion, selection and order.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use tt_core::perf::{ProcessFacts, ProcessIdentity, ProcessList, ProcessRecord, Reading, Totals};

use crate::rates::ProcessRates;

mod build;
mod hold;
mod sort;

pub use hold::{HoldState, LIST_KEY_HOLD};
pub use sort::{Sort, SortKey};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    /// Owns a visible top-level window.
    Apps,
    Background,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub text: String,
    pub scope: Scope,
}

/// Processes with the same path (or name, if the path is unreadable) in the same session.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GroupKey {
    pub session_id: u32,
    pub app: AppKey,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AppKey {
    /// The lowercased executable path.
    Path(String),
    /// The lowercased image name.
    Name(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RowId {
    Process(ProcessIdentity),
    Group(GroupKey),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Process,
    Group {
        count: usize,
        expanded: bool,
    },
    /// A process inside an expanded group, listed after it.
    Member,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: RowId,
    pub kind: RowKind,
    /// The description, else the image name. A group's count is in `kind`.
    pub name: String,
    /// `None` for a group.
    pub pid: Option<u32>,
    pub cpu: Reading<f32>,
    pub memory: Reading<u64>,
    pub io: Reading<f64>,
    pub gpu: Reading<f32>,
    /// The executable, for the icon.
    pub path: Option<PathBuf>,
    /// An app window of the process, or of any member of the group, stopped answering.
    pub not_responding: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListView {
    pub rows: Vec<Row>,
    /// `None` when nothing is selected or the selection is filtered out.
    pub selected: Option<usize>,
}

/// One snapshot with the rates computed for it.
#[derive(Clone, Copy, Debug)]
pub struct Snapshot<'a> {
    pub list: &'a ProcessList,
    pub rates: &'a HashMap<ProcessIdentity, ProcessRates>,
}

/// The name a process is listed under.
pub fn display_name<'a>(record: &'a ProcessRecord, facts: Option<&'a ProcessFacts>) -> &'a str {
    facts
        .and_then(|facts| facts.description.as_deref())
        .filter(|description| !description.trim().is_empty())
        .unwrap_or(&record.name)
}

/// The group a process belongs to.
pub fn group_key(record: &ProcessRecord, facts: Option<&ProcessFacts>) -> GroupKey {
    let app = match facts.map(|facts| &facts.path) {
        Some(Ok(path)) => AppKey::Path(path.to_string_lossy().to_lowercase()),
        _ => AppKey::Name(record.name.to_lowercase()),
    };
    GroupKey {
        session_id: record.session_id,
        app,
    }
}

/// What the user chose in the list. Nothing of it is saved except `group_by_app`.
#[derive(Clone, Debug, Default)]
pub struct ListState {
    filter: Filter,
    sort: Sort,
    group_by_app: bool,
    expanded: HashSet<GroupKey>,
    selection: Option<RowId>,
    /// The places of the last rows, for the order hold.
    order: hold::Order,
}

impl ListState {
    pub fn new(group_by_app: bool) -> Self {
        Self {
            group_by_app,
            ..Self::default()
        }
    }

    pub fn filter(&self) -> &Filter {
        &self.filter
    }

    pub fn sort(&self) -> Sort {
        self.sort
    }

    pub fn group_by_app(&self) -> bool {
        self.group_by_app
    }

    pub fn selection(&self) -> Option<&RowId> {
        self.selection.as_ref()
    }

    /// A new filter reorders even while the order is held.
    pub fn set_filter(&mut self, filter: Filter) {
        if self.filter != filter {
            self.filter = filter;
            self.order = hold::Order::default();
        }
    }

    /// A header was chosen; reorders even while the order is held.
    pub fn choose_sort(&mut self, key: SortKey) {
        self.sort = self.sort.chosen(key);
        self.order = hold::Order::default();
    }

    pub fn set_group_by_app(&mut self, group: bool) {
        if self.group_by_app != group {
            self.group_by_app = group;
            self.order = hold::Order::default();
            if !group && matches!(self.selection, Some(RowId::Group(_))) {
                self.selection = None;
            }
        }
    }

    pub fn select(&mut self, row: Option<RowId>) {
        self.selection = row;
    }

    /// Opens or closes a group. Closing moves a selected member to its group. A text filter
    /// holds groups open, so nothing changes then.
    pub fn toggle(&mut self, key: &GroupKey, snapshot: Snapshot<'_>) {
        if !self.filter.text.trim().is_empty() {
            return;
        }
        if !self.expanded.remove(key) {
            self.expanded.insert(key.clone());
            return;
        }
        let Some(RowId::Process(selected)) = self.selection else {
            return;
        };
        let inside = snapshot.list.processes.iter().any(|record| {
            let facts = snapshot.list.facts.get(&record.identity);
            record.identity == selected && group_key(record, facts.map(AsRef::as_ref)) == *key
        });
        if inside {
            self.selection = Some(RowId::Group(key.clone()));
        }
    }

    /// The rows to show. `hold` keeps the previous order; values still update.
    pub fn rows(&mut self, snapshot: Snapshot<'_>, hold: bool) -> ListView {
        self.drop_vanished(snapshot);
        let previous = std::mem::take(&mut self.order);
        let held = if hold { previous } else { Default::default() };
        let (rows, order) = build::rows(self, snapshot, &held);
        self.order = order;
        let selected = self
            .selection
            .as_ref()
            .and_then(|id| rows.iter().position(|row| row.id == *id));
        ListView { rows, selected }
    }

    fn drop_vanished(&mut self, snapshot: Snapshot<'_>) {
        let list = snapshot.list;
        let key_of = |record: &ProcessRecord| {
            group_key(record, list.facts.get(&record.identity).map(AsRef::as_ref))
        };
        let exists = match &self.selection {
            None => return,
            Some(RowId::Process(identity)) => list
                .processes
                .iter()
                .any(|record| record.identity == *identity),
            Some(RowId::Group(key)) => {
                let mut members = list.processes.iter().filter(|r| key_of(r) == *key);
                match (members.next(), members.next()) {
                    (Some(_), Some(_)) => true,
                    // the group became the row of its one process
                    (Some(last), None) => {
                        self.selection = Some(RowId::Process(last.identity));
                        true
                    }
                    _ => false,
                }
            }
        };
        if !exists {
            self.selection = None;
        }
    }

    /// Expands the group of a selected process that would otherwise be hidden in it.
    fn reveal(&mut self, identity: ProcessIdentity, key: &GroupKey) {
        if self.selection == Some(RowId::Process(identity)) {
            self.expanded.insert(key.clone());
        }
    }
}

/// The status line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    pub processes: usize,
    pub cpu_percent: Reading<f32>,
    pub memory_used: Reading<u64>,
    pub memory_total: Reading<u64>,
    pub paused: bool,
}

impl Status {
    /// The count is of all processes, not of the filtered rows.
    pub fn new(list: &ProcessList, totals: Totals, paused: bool) -> Self {
        Self {
            processes: list.processes.len(),
            cpu_percent: totals.cpu_percent,
            memory_used: totals.memory_used,
            memory_total: totals.memory_total,
            paused,
        }
    }
}

#[cfg(test)]
mod tests;
