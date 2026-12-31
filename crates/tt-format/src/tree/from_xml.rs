//! Fills the arena from a `roxmltree` document. Comments, processing instructions and
//! namespace declarations are not nodes.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use roxmltree::Node as XmlNode;

use super::{Node, NodeKind, Span, Tree};
use crate::Error;
use crate::xml::{parse_document, scan};

pub(super) fn build(text: &str, cancel: &AtomicBool) -> Result<Tree, Error> {
    // The scan limits the depth, which bounds the recursion of the parser and of `element`.
    if scan(text, cancel)?.doctype {
        return Err(Error::Doctype);
    }
    let document = parse_document(text)?;
    let mut tree = Tree {
        xml: true,
        source: text.trim_start().to_owned(),
        pool: String::new(),
        nodes: Vec::new(),
        visible: Vec::new(),
    };
    element(&mut tree, document.root_element(), 0, cancel)?;
    Ok(tree)
}

fn pooled(tree: &mut Tree, text: &str) -> Span {
    let start = tree.pool.len();
    tree.pool.push_str(text);
    Span::new(start, tree.pool.len())
}

fn element(
    tree: &mut Tree,
    xml: XmlNode<'_, '_>,
    parent: u32,
    cancel: &AtomicBool,
) -> Result<u32, Error> {
    if tree.nodes.len().is_multiple_of(4096) && cancel.load(Ordering::Relaxed) {
        return Err(Error::Cancelled);
    }
    let range = xml.range();
    let mut node = Node::new(NodeKind::Element, parent);
    node.source = Span::new(range.start, range.end);
    let name = qualified_name(&tree.source[range]).to_owned();
    node.name = pooled(tree, &name);
    let only_text = !xml.children().any(|child| child.is_element());
    if only_text {
        let text: String = xml
            .children()
            .filter(|c| c.is_text())
            .filter_map(|c| c.text())
            .collect();
        node.value = pooled(tree, &text);
    }
    let id = tree.push(node)?;
    for attribute in xml.attributes() {
        let mut node = Node::new(NodeKind::Attribute, id);
        let name = tree.source[attribute.range_qname()].to_owned();
        node.name = pooled(tree, &name);
        node.value = pooled(tree, attribute.value());
        tree.push(node)?;
    }
    if !only_text {
        children(tree, xml, id, cancel)?;
    }
    tree.close(id);
    Ok(id)
}

/// Child elements and non-blank text, numbered among same-named siblings.
fn children(
    tree: &mut Tree,
    xml: XmlNode<'_, '_>,
    parent: u32,
    cancel: &AtomicBool,
) -> Result<(), Error> {
    let mut ids = Vec::new();
    for child in xml.children() {
        if child.is_element() {
            ids.push(element(tree, child, parent, cancel)?);
        } else if let Some(text) = child
            .text()
            .filter(|t| child.is_text() && !t.trim().is_empty())
        {
            let mut node = Node::new(NodeKind::Text, parent);
            node.value = pooled(tree, text);
            ids.push(tree.push(node)?);
        }
    }
    // Text nodes have an empty name, which no element has.
    let mut counts: HashMap<&str, (u32, u32)> = HashMap::new();
    for &id in &ids {
        counts
            .entry(tree.nodes[id as usize].name.of(&tree.pool))
            .or_default()
            .0 += 1;
    }
    for &id in &ids {
        let name = tree.nodes[id as usize].name.of(&tree.pool);
        if let Some((total, seen)) = counts.get_mut(name)
            && *total > 1
        {
            *seen += 1;
            tree.nodes[id as usize].index = *seen;
        }
    }
    Ok(())
}

/// The name as written in the source, with its prefix.
fn qualified_name(element: &str) -> &str {
    let tag = element.get(1..).unwrap_or("");
    let end = tag.find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>');
    &tag[..end.unwrap_or(tag.len())]
}
