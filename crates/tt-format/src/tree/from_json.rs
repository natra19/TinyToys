//! Fills the arena from the tokens of JSON or JSONC.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

use super::{Node, NodeKind, Span, Tree};
use crate::Error;
use crate::json::{Dialect, Event, Kind, identity, walk};

pub(super) fn build(text: &str, dialect: Dialect, cancel: &AtomicBool) -> Result<Tree, Error> {
    let mut tree = Tree {
        xml: false,
        source: text.to_owned(),
        pool: String::new(),
        nodes: Vec::new(),
        visible: Vec::new(),
    };
    // Each open node with the keys seen in it.
    let mut open: Vec<(u32, HashMap<String, u32>)> = Vec::new();
    let mut key = None;
    walk(text, dialect, cancel, &mut |event| {
        let (token, kind) = match event {
            Event::Key(token) => {
                key = Some(token);
                return Ok(());
            }
            Event::Close(token) => {
                if let Some((id, _)) = open.pop() {
                    tree.close(id);
                    tree.nodes[id as usize].source.end = Span::new(0, token.end).end;
                }
                return Ok(());
            }
            Event::Open(token) if token.kind == Kind::OpenObject => (token, NodeKind::Object),
            Event::Open(token) => (token, NodeKind::Array),
            Event::Scalar(token) => (token, scalar_kind(token.kind)),
        };
        let parent = open.last().map_or(0, |(id, _)| *id);
        let mut node = Node::new(kind, parent);
        node.source = Span::new(token.start, token.end);
        if matches!(event, Event::Scalar(_)) {
            node.value = node.source;
        }
        node.index = tree.nodes.get(parent as usize).map_or(0, |p| p.children);
        let name = key.take();
        if let Some(name) = name {
            node.name = Span::new(name.start, name.end);
        }
        let id = tree.push(node)?;
        if let (Some(name), Some((_, keys))) = (name, open.last_mut()) {
            let first = *keys.entry(identity(name.text(text))).or_insert(id);
            if first != id {
                tree.nodes[first as usize].duplicate = true;
                tree.nodes[id as usize].duplicate = true;
            }
        }
        if matches!(event, Event::Open(_)) {
            open.push((id, HashMap::new()));
        }
        Ok(())
    })?;
    Ok(tree)
}

fn scalar_kind(kind: Kind) -> NodeKind {
    match kind {
        Kind::String => NodeKind::String,
        Kind::Number => NodeKind::Number,
        Kind::True | Kind::False => NodeKind::Bool,
        _ => NodeKind::Null,
    }
}
