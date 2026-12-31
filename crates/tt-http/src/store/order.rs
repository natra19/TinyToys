//! The order of the children of a folder.

use std::collections::HashMap;

use super::names::fold;

/// Sorts `items`: those named in `order` first, in that order, then the others by name. Names
/// that are listed but missing are ignored.
pub fn sort_by_order<T>(items: &mut [T], order: &[String], name: impl Fn(&T) -> &str) {
    let mut exact = HashMap::new();
    let mut folded = HashMap::new();
    for (at, listed) in order.iter().enumerate() {
        exact.entry(listed.as_str()).or_insert(at);
        folded.entry(fold(listed)).or_insert(at);
    }
    items.sort_by_cached_key(|item| {
        let name = name(item);
        let folded_name = fold(name);
        let at = exact
            .get(name)
            .or_else(|| folded.get(&folded_name))
            .copied()
            .unwrap_or(usize::MAX);
        (at, folded_name, name.to_owned())
    });
}
