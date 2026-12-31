//! The tree of a JSON or XML document: a flat arena in document order, and the list of visible
//! rows, so that a list view can ask for any row by its index.

mod copy;
mod from_json;
mod from_xml;
mod search;

pub use search::Hits;

#[cfg(test)]
mod tests;

use std::sync::atomic::AtomicBool;

use super::json::{Dialect, unescape};
use super::{Error, Format, MAX_INPUT, guard};

/// Most nodes of one tree.
pub const MAX_TREE_NODES: usize = 1_000_000;
/// Most rows "expand all" may produce.
pub const MAX_EXPANDED_ROWS: usize = 10_000;
/// Most characters of a value shown in a row.
pub const MAX_VALUE_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Object,
    Array,
    String,
    Number,
    Bool,
    Null,
    Element,
    Attribute,
    Text,
}

/// A node, stable for the life of the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(u32);

/// A range of the source (JSON) or of the string pool (XML).
#[derive(Debug, Clone, Copy, Default)]
struct Span {
    start: u32,
    end: u32,
}

impl Span {
    fn new(start: usize, end: usize) -> Self {
        // Both the input and the pool stay far below `u32::MAX`.
        let narrow = |at| u32::try_from(at).unwrap_or(u32::MAX);
        Span {
            start: narrow(start),
            end: narrow(end),
        }
    }

    fn of(self, text: &str) -> &str {
        text.get(self.start as usize..self.end as usize)
            .unwrap_or("")
    }
}

#[derive(Debug, Clone, Copy)]
struct Node {
    kind: NodeKind,
    parent: u32,
    /// One past the last node of the subtree.
    end: u32,
    children: u32,
    depth: u16,
    /// In an array the position from 0; in XML the position from 1 among same-named siblings,
    /// or 0 if there is only one.
    index: u32,
    name: Span,
    value: Span,
    /// The whole node in the source.
    source: Span,
    expanded: bool,
    duplicate: bool,
}

/// What one visible row shows. Content: show it, never log it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: NodeId,
    pub kind: NodeKind,
    pub depth: usize,
    /// Key, index, element name, `@attribute` or `#text`; `$` for a JSON root.
    pub name: String,
    /// Empty for a node shown by its child count.
    pub value: String,
    /// `Some` for a node with children, and for an empty object or array.
    pub children: Option<usize>,
    pub expanded: bool,
    pub duplicate: bool,
}

pub struct Tree {
    xml: bool,
    source: String,
    /// Names and unescaped values of XML.
    pool: String,
    nodes: Vec<Node>,
    visible: Vec<u32>,
}

impl Tree {
    /// The tree of a JSON, JSONC or XML text.
    ///
    /// # Errors
    /// Invalid input, a DOCTYPE, a limit, another format, or a set `cancel` flag.
    pub fn build(format: Format, text: &str, cancel: &AtomicBool) -> Result<Tree, Error> {
        if text.len() > MAX_INPUT {
            return Err(Error::InputTooLarge);
        }
        let text = text.trim_start_matches('\u{feff}');
        let mut tree = guard::contained(|| match format {
            Format::Json => from_json::build(text, Dialect::Json, cancel),
            Format::Jsonc => from_json::build(text, Dialect::Jsonc, cancel),
            Format::Xml => from_xml::build(text, cancel),
            Format::Yaml | Format::Toml | Format::Sql => Err(Error::NoTree),
        })?;
        // The root and its children start expanded.
        for node in &mut tree.nodes {
            node.expanded = node.depth < 2;
        }
        tree.refresh();
        Ok(tree)
    }

    /// The number of visible rows.
    #[must_use]
    pub fn len(&self) -> usize {
        self.visible.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.visible.is_empty()
    }

    /// The number of nodes, visible or not.
    #[must_use]
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// The visible row at `index`.
    #[must_use]
    pub fn row(&self, index: usize) -> Option<Row> {
        let id = *self.visible.get(index)?;
        let node = self.nodes[id as usize];
        let container =
            node.children > 0 || matches!(node.kind, NodeKind::Object | NodeKind::Array);
        let value = if container && node.kind != NodeKind::Element {
            ""
        } else {
            self.value_text(&node)
        };
        let cut = value
            .char_indices()
            .nth(MAX_VALUE_CHARS)
            .map_or(value.len(), |(at, _)| at);
        Some(Row {
            id: NodeId(id),
            kind: node.kind,
            depth: usize::from(node.depth),
            name: self.name(id),
            value: value[..cut].to_owned(),
            children: container.then_some(node.children as usize),
            expanded: node.expanded && node.children > 0,
            duplicate: node.duplicate,
        })
    }

    pub fn expand(&mut self, index: usize) {
        self.set_expanded(index, true);
    }

    pub fn collapse(&mut self, index: usize) {
        self.set_expanded(index, false);
    }

    fn set_expanded(&mut self, index: usize, expanded: bool) {
        let Some(&id) = self.visible.get(index) else {
            return;
        };
        let node = &mut self.nodes[id as usize];
        if node.expanded != expanded && node.children > 0 {
            node.expanded = expanded;
            self.refresh();
        }
    }

    /// # Errors
    /// `TooManyRows` above [`MAX_EXPANDED_ROWS`]; nothing changes then.
    pub fn expand_all(&mut self) -> Result<(), Error> {
        if self.nodes.len() > MAX_EXPANDED_ROWS {
            return Err(Error::TooManyRows);
        }
        self.nodes.iter_mut().for_each(|node| node.expanded = true);
        self.refresh();
        Ok(())
    }

    /// Folds everything below the root, at once.
    pub fn collapse_all(&mut self) {
        self.nodes
            .iter_mut()
            .skip(1)
            .for_each(|node| node.expanded = false);
        self.refresh();
    }

    /// The row of the parent of the row at `index`; `None` for the root.
    #[must_use]
    pub fn parent_row(&self, index: usize) -> Option<usize> {
        let id = *self.visible.get(index)?;
        if id == 0 {
            return None;
        }
        self.visible
            .binary_search(&self.nodes[id as usize].parent)
            .ok()
    }

    /// Expands the path to a node and returns its row.
    pub fn reveal(&mut self, id: NodeId) -> Option<usize> {
        let mut at = id.0;
        let mut changed = false;
        while at != 0 {
            at = self.nodes.get(at as usize)?.parent;
            let node = &mut self.nodes[at as usize];
            changed |= !node.expanded;
            node.expanded = true;
        }
        if changed {
            self.refresh();
        }
        self.visible.binary_search(&id.0).ok()
    }

    /// Lists the visible nodes, jumping over collapsed subtrees.
    fn refresh(&mut self) {
        self.visible.clear();
        let mut at = 0;
        while let Some(node) = self.nodes.get(at) {
            self.visible.push(at as u32);
            at = if node.expanded {
                at + 1
            } else {
                node.end as usize
            };
        }
    }

    fn name(&self, id: u32) -> String {
        let node = &self.nodes[id as usize];
        if self.xml {
            let name = node.name.of(&self.pool);
            return match node.kind {
                NodeKind::Attribute => format!("@{name}"),
                NodeKind::Text => "#text".to_owned(),
                _ => name.to_owned(),
            };
        }
        if id == 0 {
            return "$".to_owned();
        }
        match self.nodes[node.parent as usize].kind {
            NodeKind::Array => node.index.to_string(),
            _ => unescape(node.name.of(&self.source)),
        }
    }

    /// A scalar as shown: JSON as written, XML unescaped.
    fn value_text(&self, node: &Node) -> &str {
        node.value
            .of(if self.xml { &self.pool } else { &self.source })
    }

    fn push(&mut self, mut node: Node) -> Result<u32, Error> {
        if self.nodes.len() >= MAX_TREE_NODES {
            return Err(Error::TooManyItems);
        }
        let id = self.nodes.len() as u32;
        node.end = id + 1;
        if id != 0 {
            let parent = &mut self.nodes[node.parent as usize];
            parent.children += 1;
            node.depth = parent.depth + 1;
        }
        self.nodes.push(node);
        Ok(id)
    }

    /// Ends the subtree of `id` at the last node pushed.
    fn close(&mut self, id: u32) {
        let end = self.nodes.len() as u32;
        self.nodes[id as usize].end = end;
    }
}

impl Node {
    fn new(kind: NodeKind, parent: u32) -> Self {
        Node {
            kind,
            parent,
            end: 0,
            children: 0,
            depth: 0,
            index: 0,
            name: Span::default(),
            value: Span::default(),
            source: Span::default(),
            expanded: false,
            duplicate: false,
        }
    }
}
