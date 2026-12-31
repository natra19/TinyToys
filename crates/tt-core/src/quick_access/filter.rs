//! Filtering pinned items by name, ignoring case and diacritics.

use crate::fold::fold;

use super::{Board, ItemRef};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilteredGroup {
    pub group: usize,
    /// Indices into the group's items.
    pub items: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filtered {
    /// The groups to show, in board order.
    pub groups: Vec<FilteredGroup>,
    /// The item to select.
    pub first: Option<ItemRef>,
}

/// Whether `name` contains the filter text, ignoring case and diacritics.
pub fn matches_name(name: &str, query: &str) -> bool {
    fold(name).contains(&fold(query.trim()))
}

/// A blank query keeps every group, empty ones too.
pub fn filter(board: &Board, query: &str) -> Filtered {
    let query = fold(query.trim());
    let groups: Vec<FilteredGroup> = board
        .groups
        .iter()
        .enumerate()
        .map(|(group, entry)| {
            let items = entry
                .items
                .iter()
                .enumerate()
                .filter(|(_, item)| fold(item.display_name()).contains(&query))
                .map(|(i, _)| i)
                .collect();
            FilteredGroup { group, items }
        })
        .filter(|group| query.is_empty() || !group.items.is_empty())
        .collect();
    let first = groups.iter().find_map(|g| {
        let item = *g.items.first()?;
        Some(ItemRef::new(g.group, item))
    });
    Filtered { groups, first }
}
