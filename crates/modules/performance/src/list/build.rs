//! Turns a snapshot into the flat rows.

use std::collections::HashMap;

use tt_core::fold::fold;
use tt_core::perf::{ProcessFacts, ProcessRecord, Reading, Unavailable};

use super::hold::Order;
use super::sort::{Sortable, compare};
use super::{
    Filter, GroupKey, ListState, Row, RowId, RowKind, Scope, Snapshot, display_name, group_key,
};

#[derive(Clone, Copy)]
struct Entry<'a> {
    record: &'a ProcessRecord,
    facts: Option<&'a ProcessFacts>,
}

struct Group<'a> {
    key: Option<GroupKey>,
    members: Vec<Entry<'a>>,
}

/// The rows, and the places they are at for a later hold.
pub(super) fn rows(
    state: &mut ListState,
    snapshot: Snapshot<'_>,
    held: &Order,
) -> (Vec<Row>, Order) {
    let needle = fold(state.filter.text.trim());
    let mut top: Vec<(Sortable, Vec<Sortable>)> = Vec::new();
    for group in groups(snapshot, state.group_by_app) {
        if !in_scope(&state.filter, &group.members) {
            continue;
        }
        let matching: Vec<Entry<'_>> = group
            .members
            .iter()
            .copied()
            .filter(|entry| matches(entry, &needle))
            .collect();
        let Some(first) = matching.first().copied() else {
            continue;
        };
        match group.key {
            Some(key) if group.members.len() > 1 => {
                for entry in &matching {
                    state.reveal(entry.record.identity, &key);
                }
                let expanded = !needle.is_empty() || state.expanded.contains(&key);
                let members = if expanded {
                    let rows = matching.iter();
                    rows.map(|e| process_row(*e, snapshot, RowKind::Member))
                        .collect()
                } else {
                    Vec::new()
                };
                let row = group_row(key, &group.members, snapshot, expanded);
                top.push((row, members));
            }
            _ => top.push((process_row(first, snapshot, RowKind::Process), Vec::new())),
        }
    }
    order(state, &mut top, held);
    let places = Order::of(&top);
    let rows = top
        .into_iter()
        .flat_map(|(row, members)| std::iter::once(row).chain(members))
        .map(|sortable| sortable.row)
        .collect();
    (rows, places)
}

/// Sorts, then puts the rows of the last view back in their places; new rows follow them.
fn order(state: &ListState, top: &mut [(Sortable, Vec<Sortable>)], held: &Order) {
    top.sort_by(|a, b| {
        Order::place(&held.top, &a.0)
            .cmp(&Order::place(&held.top, &b.0))
            .then_with(|| compare(state.sort, &a.0, &b.0))
    });
    for (_, members) in top {
        members.sort_by(|a, b| {
            Order::place(&held.members, a)
                .cmp(&Order::place(&held.members, b))
                .then_with(|| compare(state.sort, a, b))
        });
    }
}

fn groups(snapshot: Snapshot<'_>, grouped: bool) -> Vec<Group<'_>> {
    let mut groups: Vec<Group<'_>> = Vec::new();
    let mut index: HashMap<GroupKey, usize> = HashMap::new();
    for record in &snapshot.list.processes {
        let facts = snapshot.list.facts.get(&record.identity);
        let entry = Entry {
            record,
            facts: facts.map(AsRef::as_ref),
        };
        if !grouped {
            groups.push(Group {
                key: None,
                members: vec![entry],
            });
            continue;
        }
        let key = group_key(entry.record, entry.facts);
        let at = *index.entry(key.clone()).or_insert_with(|| {
            groups.push(Group {
                key: Some(key),
                members: Vec::new(),
            });
            groups.len() - 1
        });
        groups[at].members.push(entry);
    }
    for group in &mut groups {
        group.members.sort_by_key(|entry| entry.record.identity);
    }
    groups
}

/// An app with a window keeps all its processes under Apps.
fn in_scope(filter: &Filter, members: &[Entry<'_>]) -> bool {
    let windowed = members.iter().any(|entry| entry.record.has_window);
    match filter.scope {
        Scope::All => true,
        Scope::Apps => windowed,
        Scope::Background => !windowed,
    }
}

fn matches(entry: &Entry<'_>, needle: &str) -> bool {
    needle.is_empty()
        || fold(&entry.record.name).contains(needle)
        || fold(display_name(entry.record, entry.facts)).contains(needle)
        || entry.record.identity.pid.to_string().contains(needle)
}

fn process_row(entry: Entry<'_>, snapshot: Snapshot<'_>, kind: RowKind) -> Sortable {
    let identity = entry.record.identity;
    let rates = snapshot.rates.get(&identity);
    let missing = Unavailable::NotMeasuredYet;
    let row = Row {
        id: RowId::Process(identity),
        kind,
        name: display_name(entry.record, entry.facts).to_owned(),
        pid: Some(identity.pid),
        cpu: rates.map_or(Err(missing), |r| r.cpu_percent),
        memory: Ok(entry.record.private_working_set),
        io: rates.map_or(Err(missing), |r| r.io_bytes_per_s),
        gpu: rates.map_or(Err(missing), |r| r.gpu_percent),
        path: entry.facts.and_then(|facts| facts.path.clone().ok()),
        not_responding: entry.record.not_responding,
    };
    Sortable::new(row, identity.pid, vec![identity])
}

fn group_row(
    key: GroupKey,
    members: &[Entry<'_>],
    snapshot: Snapshot<'_>,
    expanded: bool,
) -> Sortable {
    let rows: Vec<Row> = members
        .iter()
        .map(|entry| process_row(*entry, snapshot, RowKind::Member).row)
        .collect();
    let lowest = members.first().map_or(0, |e| e.record.identity.pid);
    let name = rows.first().map(|row| row.name.clone()).unwrap_or_default();
    let row = Row {
        id: RowId::Group(key),
        kind: RowKind::Group {
            count: members.len(),
            expanded,
        },
        name,
        pid: None,
        cpu: sum(rows.iter().map(|r| r.cpu)).map(|v| v.min(100.0)),
        memory: sum(rows.iter().map(|r| r.memory)),
        io: sum(rows.iter().map(|r| r.io)),
        gpu: sum(rows.iter().map(|r| r.gpu)).map(|v| v.min(100.0)),
        path: rows.iter().find_map(|row| row.path.clone()),
        not_responding: rows.iter().any(|row| row.not_responding),
    };
    let processes = members.iter().map(|e| e.record.identity).collect();
    Sortable::new(row, lowest, processes)
}

/// The sum of the values that exist; the first reason when none does.
fn sum<T>(values: impl Iterator<Item = Reading<T>>) -> Reading<T>
where
    T: Copy + std::ops::Add<Output = T>,
{
    let mut total = None;
    let mut missing = None;
    for value in values {
        match value {
            Ok(value) => total = Some(total.map_or(value, |sum| sum + value)),
            Err(reason) => missing = missing.or(Some(reason)),
        }
    }
    total.ok_or(missing.unwrap_or(Unavailable::NotReported))
}
