//! Pure tab-strip tree walking, filtering, and re-identification logic.

use std::collections::{HashMap, VecDeque};

use super::{MAX_DEPTH, MAX_VISITED_NODES, Tab, Tabs};

/// UIA `ControlType` numeric identifiers (verified at compile time in `uia.rs`).
pub(crate) const CT_EDIT: i32 = 50004;
pub(crate) const CT_LIST: i32 = 50008;
pub(crate) const CT_MENU: i32 = 50009;
pub(crate) const CT_MENU_BAR: i32 = 50010;
pub(crate) const CT_STATUS_BAR: i32 = 50017;
pub(crate) const CT_TAB: i32 = 50018;
pub(crate) const CT_TAB_ITEM: i32 = 50019;
pub(crate) const CT_TOOL_BAR: i32 = 50021;
pub(crate) const CT_TREE: i32 = 50023;
pub(crate) const CT_DATA_GRID: i32 = 50028;
pub(crate) const CT_DOCUMENT: i32 = 50030;
pub(crate) const CT_TABLE: i32 = 50036;

/// One `TabItem` read from a single cached query on a container.
pub(crate) struct RawTab<N> {
    pub(crate) node: N,
    pub(crate) title: String,
    pub(crate) active: bool,
    pub(crate) runtime_id: Vec<i32>,
}

/// Minimal abstraction over a UIA tree so pure logic can be tested over a fake tree.
pub(crate) trait TabTree {
    type Node: Clone;

    fn root(&self) -> Option<Self::Node>;
    fn control_type(&self, node: &Self::Node) -> Option<i32>;
    /// First child in control view, read lazily one sibling at a time.
    fn first_child(&self, node: &Self::Node) -> Option<Self::Node>;
    /// Next sibling in control view.
    fn next_sibling(&self, node: &Self::Node) -> Option<Self::Node>;
    /// Direct `TabItem` children of `container`, read in one cached call without
    /// descending into any child subtree.
    fn cached_tab_items(&self, container: &Self::Node) -> Vec<RawTab<Self::Node>>;
    /// Primary activation (`LegacyIAccessible::DoDefaultAction`).
    fn activate_default(&self, node: &Self::Node) -> bool;
    /// Fallback activation (`SelectionItem::Select`).
    fn activate_select(&self, node: &Self::Node) -> bool;
}

/// Controls whose subtrees never hold a window tab strip and may contain thousands of nodes
/// (such as File Explorer's file list or a web page `Document`).
pub(crate) const fn is_skipped_subtree(control_type: i32) -> bool {
    matches!(
        control_type,
        CT_DOCUMENT
            | CT_LIST
            | CT_DATA_GRID
            | CT_TABLE
            | CT_TREE
            | CT_MENU
            | CT_MENU_BAR
            | CT_TOOL_BAR
            | CT_STATUS_BAR
            | CT_EDIT
    )
}

/// Case-insensitive file-name allowlist check, parameterized on `windows_11` for tests.
pub(crate) fn supports_for_os(process: &str, class_name: Option<&str>, windows_11: bool) -> bool {
    let file_name = process.rsplit(['\\', '/']).next().unwrap_or("");
    let stem = file_name
        .strip_suffix(".exe")
        .or_else(|| file_name.strip_suffix(".EXE"))
        .or_else(|| {
            if file_name.len() >= 4 && file_name[file_name.len() - 4..].eq_ignore_ascii_case(".exe")
            {
                Some(&file_name[..file_name.len() - 4])
            } else {
                None
            }
        })
        .unwrap_or(file_name);

    if stem.is_empty() {
        return false;
    }

    if stem.eq_ignore_ascii_case("chrome")
        || stem.eq_ignore_ascii_case("msedge")
        || stem.eq_ignore_ascii_case("brave")
        || stem.eq_ignore_ascii_case("firefox")
        || stem.eq_ignore_ascii_case("windowsterminal")
    {
        return true;
    }

    if stem.eq_ignore_ascii_case("notepad") {
        return windows_11;
    }

    if stem.eq_ignore_ascii_case("explorer") {
        return windows_11 && class_name.is_none_or(|c| c.eq_ignore_ascii_case("CabinetWClass"));
    }

    false
}

/// Reads the tab list from `tree` using a bounded breadth-first chrome-only walk.
pub(crate) fn read_tabs<T: TabTree>(tree: &T, is_cancelled: impl Fn() -> bool) -> Tabs {
    read_tabs_with_visited(tree, is_cancelled).0
}

/// Like [`read_tabs`], also returning how many chrome nodes were visited during the search.
pub(crate) fn read_tabs_with_visited<T: TabTree>(
    tree: &T,
    is_cancelled: impl Fn() -> bool,
) -> (Tabs, usize) {
    let (raw, visited) = find_first_strip(tree, 2, &is_cancelled);
    if raw.len() < 2 {
        return (Tabs::empty(), visited);
    }

    let mut counts: HashMap<&str, usize> = HashMap::with_capacity(raw.len());
    for item in &raw {
        *counts.entry(item.title.as_str()).or_insert(0) += 1;
    }

    let strip_len = raw.len();
    let items: Vec<Tab> = raw
        .iter()
        .enumerate()
        .map(|(index, item)| Tab {
            title: item.title.clone(),
            active: item.active,
            runtime_id: item.runtime_id.clone(),
            index,
            strip_len,
            title_unique: counts.get(item.title.as_str()).copied().unwrap_or(0) == 1,
        })
        .collect();

    let truncated = !items.iter().any(|t| t.active);
    (Tabs { items, truncated }, visited)
}

/// Re-identifies `target` in `tree` and activates it if and only if the match is certain.
pub(crate) fn select_tab<T: TabTree>(
    tree: &T,
    target: &Tab,
    is_cancelled: impl Fn() -> bool,
) -> bool {
    if is_cancelled() {
        return false;
    }
    let (raw, _) = find_first_strip(tree, 1, &is_cancelled);
    let Some(idx) = match_candidate(&raw, target) else {
        return false;
    };
    if is_cancelled() {
        return false;
    }
    let node = &raw[idx].node;
    tree.activate_default(node) || tree.activate_select(node)
}

/// Breadth-first chrome-only search with lazy sibling iteration, visited-node cap, and
/// per-node cancellation checks. Reads each `Tab` container on arrival and stops at the
/// first one yielding at least `min_tabs` non-empty tabs.
fn find_first_strip<T: TabTree>(
    tree: &T,
    min_tabs: usize,
    is_cancelled: &impl Fn() -> bool,
) -> (Vec<RawTab<T::Node>>, usize) {
    if is_cancelled() {
        return (Vec::new(), 0);
    }
    let Some(root) = tree.root() else {
        return (Vec::new(), 0);
    };
    let mut visited = 0usize;
    let mut queue = VecDeque::new();
    if let Some(found) = visit_node(
        tree,
        root,
        0,
        min_tabs,
        &mut visited,
        &mut queue,
        is_cancelled,
    ) {
        return (found, visited);
    }

    while let Some((parent, depth)) = queue.pop_front() {
        if is_cancelled() || visited >= MAX_VISITED_NODES {
            return (Vec::new(), visited);
        }
        let mut sibling = tree.first_child(&parent);
        while let Some(child) = sibling {
            if is_cancelled() || visited >= MAX_VISITED_NODES {
                return (Vec::new(), visited);
            }
            let next_node = child.clone();
            if let Some(found) = visit_node(
                tree,
                child,
                depth + 1,
                min_tabs,
                &mut visited,
                &mut queue,
                is_cancelled,
            ) {
                return (found, visited);
            }
            if is_cancelled() || visited >= MAX_VISITED_NODES {
                return (Vec::new(), visited);
            }
            sibling = tree.next_sibling(&next_node);
        }
    }
    (Vec::new(), visited)
}

fn visit_node<T: TabTree>(
    tree: &T,
    node: T::Node,
    depth: usize,
    min_tabs: usize,
    visited: &mut usize,
    queue: &mut VecDeque<(T::Node, usize)>,
    is_cancelled: &impl Fn() -> bool,
) -> Option<Vec<RawTab<T::Node>>> {
    if is_cancelled() || *visited >= MAX_VISITED_NODES {
        return None;
    }
    *visited += 1;
    let ct = tree.control_type(&node)?;
    if ct == CT_TAB {
        let items = read_container_tabs(tree, &node, depth, visited, is_cancelled);
        return (items.len() >= min_tabs).then_some(items);
    }
    if is_skipped_subtree(ct) || depth >= MAX_DEPTH {
        return None;
    }
    queue.push_back((node, depth));
    None
}

/// Reads `TabItem`s from a `Tab` container without ever entering a skipped subtree.
///
/// Tries direct children first (one cached call on Chrome, Firefox, WinUI `TabView`).
/// If a wrapper element sits between `Tab` and `TabItem` (as in Edge's `EdgeTabStrip`),
/// walks non-skipped children lazily within `MAX_DEPTH` and `MAX_VISITED_NODES`.
fn read_container_tabs<T: TabTree>(
    tree: &T,
    container: &T::Node,
    depth: usize,
    visited: &mut usize,
    is_cancelled: &impl Fn() -> bool,
) -> Vec<RawTab<T::Node>> {
    if is_cancelled() {
        return Vec::new();
    }
    let direct = filter_non_empty(tree.cached_tab_items(container));
    if !direct.is_empty() || depth >= MAX_DEPTH {
        return direct;
    }
    let mut sibling = tree.first_child(container);
    while let Some(child) = sibling {
        if is_cancelled() || *visited >= MAX_VISITED_NODES {
            return Vec::new();
        }
        *visited += 1;
        let next = child.clone();
        if let Some(ct) = tree.control_type(&child)
            && ct != CT_TAB_ITEM
            && !is_skipped_subtree(ct)
        {
            let nested = read_container_tabs(tree, &child, depth + 1, visited, is_cancelled);
            if !nested.is_empty() {
                return nested;
            }
        }
        if is_cancelled() || *visited >= MAX_VISITED_NODES {
            return Vec::new();
        }
        sibling = tree.next_sibling(&next);
    }
    Vec::new()
}

fn filter_non_empty<N>(items: Vec<RawTab<N>>) -> Vec<RawTab<N>> {
    items
        .into_iter()
        .filter(|item| !item.title.trim().is_empty())
        .collect()
}

/// Identifies `target` among current live candidates, or `None` when uncertain.
fn match_candidate<N>(candidates: &[RawTab<N>], target: &Tab) -> Option<usize> {
    if !target.runtime_id.is_empty() {
        let rid_matches: Vec<usize> = candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.runtime_id.is_empty() && c.runtime_id == target.runtime_id)
            .map(|(i, _)| i)
            .collect();
        if rid_matches.len() == 1 {
            return Some(rid_matches[0]);
        }
        if rid_matches.len() > 1 {
            return None;
        }
    }

    // Fallback by title and position. Never match a candidate whose non-empty runtime id
    // disagrees with target's non-empty runtime id (that proves it is a different element).
    let compatible = |c: &RawTab<N>| {
        target.runtime_id.is_empty() || c.runtime_id.is_empty() || c.runtime_id == target.runtime_id
    };
    let title_matches: Vec<usize> = candidates
        .iter()
        .enumerate()
        .filter(|(_, c)| compatible(c) && c.title == target.title)
        .map(|(i, _)| i)
        .collect();

    if title_matches.is_empty() {
        return None;
    }
    if target.title_unique && title_matches.len() == 1 {
        return Some(title_matches[0]);
    }
    if candidates.len() == target.strip_len
        && let Some(c) = candidates.get(target.index)
        && compatible(c)
        && c.title == target.title
    {
        return Some(target.index);
    }
    None
}
