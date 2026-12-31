//! Changing a parsed file in place: only what differs between the canonical form of its old and
//! new content is touched, so comments, unknown keys and layout stay.

use toml_edit::{ArrayOfTables, Item, Table, TableLike, Value};

pub(crate) fn set_value(table: &mut dyn TableLike, key: &str, mut value: Value) {
    match table.get_mut(key) {
        Some(Item::Value(old)) => {
            *value.decor_mut() = old.decor().clone();
            *old = value;
        }
        Some(item) => *item = Item::Value(value),
        None => {
            table.insert(key, Item::Value(value));
        }
    }
}

/// Canonical items only, so their written form decides.
fn same(a: &Item, b: &Item) -> bool {
    match (a, b) {
        (Item::Value(a), Item::Value(b)) => a.to_string() == b.to_string(),
        (Item::Table(a), Item::Table(b)) => same_table(a, b),
        (Item::ArrayOfTables(a), Item::ArrayOfTables(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| same_table(a, b))
        }
        _ => false,
    }
}

fn same_table(a: &Table, b: &Table) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|((ka, a), (kb, b))| ka == kb && same(a, b))
}

pub(crate) fn merge(document: &mut dyn TableLike, old: &Table, new: &Table) {
    for (key, item) in old.iter() {
        if !new.contains_key(key) {
            remove(document, key, item);
        }
    }
    for (key, item) in new.iter() {
        let before = old.get(key);
        if before.is_some_and(|before| same(before, item)) {
            continue;
        }
        merge_item(document, key, before, item);
    }
}

/// A table that goes away keeps what this version does not know about.
fn remove(document: &mut dyn TableLike, key: &str, before: &Item) {
    if let Some(old) = before.as_table()
        && let Some(current) = document.get_mut(key).and_then(Item::as_table_like_mut)
    {
        merge(current, old, &Table::new());
        if !current.is_empty() {
            return;
        }
    }
    document.remove(key);
}

fn merge_item(document: &mut dyn TableLike, key: &str, before: Option<&Item>, item: &Item) {
    match (document.get_mut(key), item) {
        (Some(Item::ArrayOfTables(rows)), Item::ArrayOfTables(new)) => {
            let empty = ArrayOfTables::new();
            let old = before.and_then(Item::as_array_of_tables).unwrap_or(&empty);
            merge_rows(rows, old, new);
        }
        (Some(current), Item::Table(new)) if current.is_table_like() => {
            let empty = Table::new();
            let old = before.and_then(Item::as_table).unwrap_or(&empty);
            if let Some(current) = current.as_table_like_mut() {
                merge(current, old, new);
            }
        }
        (_, Item::Value(value)) => set_value(document, key, value.clone()),
        (Some(current), _) => *current = item.clone(),
        (None, _) => {
            document.insert(key, item.clone());
        }
    }
}

/// For each new row, the old row it continues: the same content, else the same name, else the
/// same place.
fn pair_rows(old: &ArrayOfTables, new: &ArrayOfTables) -> Vec<Option<usize>> {
    let mut used = vec![false; old.len()];
    let mut pairs = vec![None; new.len()];
    let name = |table: &Table| {
        ["name", "variable"]
            .iter()
            .find_map(|key| table.get(key).and_then(Item::as_str).map(str::to_owned))
    };
    for pass in 0..3 {
        for (at, row) in new.iter().enumerate() {
            if pairs[at].is_some() {
                continue;
            }
            let found = match pass {
                0 => old
                    .iter()
                    .enumerate()
                    .find(|(i, o)| !used[*i] && same_table(o, row))
                    .map(|(i, _)| i),
                1 => old
                    .iter()
                    .enumerate()
                    .find(|(i, o)| !used[*i] && name(o) == name(row))
                    .map(|(i, _)| i),
                _ => (at < old.len() && !used[at] && old.len() == new.len()).then_some(at),
            };
            if let Some(i) = found {
                used[i] = true;
                pairs[at] = Some(i);
            }
        }
    }
    pairs
}

fn merge_rows(rows: &mut ArrayOfTables, old: &ArrayOfTables, new: &ArrayOfTables) {
    let current: Vec<Table> = rows.iter().cloned().collect();
    // The places in the document that the rows filled, handed out again in the new order.
    let mut places: Vec<isize> = current.iter().filter_map(Table::position).collect();
    places.sort_unstable();
    let pairs = pair_rows(old, new);
    rows.clear();
    for (at, row) in new.iter().enumerate() {
        let mut table = match pairs[at].and_then(|i| Some((current.get(i)?, old.get(i)?))) {
            Some((kept, before)) => {
                let mut kept = kept.clone();
                merge(&mut kept, before, row);
                kept
            }
            None => row.clone(),
        };
        table.set_position(places.get(at).or(places.last()).copied());
        rows.push(table);
    }
}
