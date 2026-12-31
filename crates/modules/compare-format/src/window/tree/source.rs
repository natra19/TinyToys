//! A [`Tree`] as the rows of a viewer.

use std::collections::HashSet;
use std::sync::{Arc, RwLock};

use crate::viewer::{Class, Found, Layout, Node, Row, RowSource, Side};
use tt_format::tree::{NodeId, NodeKind, Row as TreeRow, Tree};

pub(super) struct TreeSource {
    tree: Arc<RwLock<Tree>>,
    hits: Arc<HashSet<NodeId>>,
}

impl TreeSource {
    pub(super) fn new(tree: Arc<RwLock<Tree>>, hits: Arc<HashSet<NodeId>>) -> Self {
        Self { tree, hits }
    }
}

/// What a row without a value of its own says about its children.
fn summary(row: &TreeRow) -> String {
    let Some(count) = row.children else {
        return row.value.clone();
    };
    let plural = |one: &str| {
        if count == 1 {
            format!("1 {one}")
        } else {
            format!("{count} {one}s")
        }
    };
    match row.kind {
        NodeKind::Object => format!("{{{}}}", plural("key")),
        NodeKind::Array => format!("[{}]", plural("item")),
        _ if row.value.is_empty() && count > 0 => plural("child node"),
        _ => row.value.clone(),
    }
}

/// The colour of a value: its type, or secondary for what is only a count of children.
fn value_class(row: &TreeRow) -> Class {
    match row.kind {
        NodeKind::String | NodeKind::Attribute => Class::Str,
        NodeKind::Number => Class::Number,
        NodeKind::Bool | NodeKind::Null => Class::Literal,
        NodeKind::Object | NodeKind::Array => Class::Punct,
        _ => Class::Plain,
    }
}

impl RowSource for TreeSource {
    fn layout(&self) -> Layout {
        Layout::Tree
    }

    fn len(&self) -> usize {
        self.tree.read().map_or(0, |tree| tree.len())
    }

    fn row(&self, index: usize) -> Row {
        let row = self.tree.read().ok().and_then(|tree| tree.row(index));
        // gone when a node above was folded and the viewer has not indexed again yet
        let Some(row) = row else {
            return Row::Node(Node::default());
        };
        let open = row.children.filter(|&n| n > 0).map(|_| row.expanded);
        let ink = value_class(&row) as u8;
        Row::Node(Node {
            depth: u16::try_from(row.depth).unwrap_or(u16::MAX),
            open,
            value: summary(&row),
            hit: !self.hits.is_empty() && self.hits.contains(&row.id),
            name: row.name,
            duplicate: row.duplicate,
            ink,
        })
    }

    fn toggled(&self, index: usize) -> Option<Arc<dyn RowSource>> {
        {
            let mut tree = self.tree.try_write().ok()?;
            let row = tree.row(index)?;
            row.children.filter(|&n| n > 0)?;
            if row.expanded {
                tree.collapse(index);
            } else {
                tree.expand(index);
            }
        }
        Some(Arc::new(Self::new(self.tree.clone(), self.hits.clone())))
    }

    fn find(&self, _: Side, line: u32) -> Option<Found> {
        let row = usize::try_from(line).ok()?;
        (row < self.len()).then_some(Found::Row(row))
    }
}
