//! XML to JSON: attributes `@name`, text `#text`, repeated elements an array.
//!
//! DTDs are rejected, so there are no custom or external entities. Depth and node count are
//! limited.

use std::collections::HashMap;

use roxmltree::{Document, Error, Node, ParsingOptions};
use serde::ser::{Serialize, SerializeMap, Serializer};

use crate::convert::ConvertError;
use crate::xml_guard::{MAX_DEPTH, MAX_NODES, exceeds_limits};

pub(super) enum Value {
    Text(String),
    List(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Serialize for Value {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Value::Text(text) => serializer.serialize_str(text),
            Value::List(items) => items.serialize(serializer),
            Value::Object(entries) => {
                let mut map = serializer.serialize_map(Some(entries.len()))?;
                for (key, value) in entries {
                    map.serialize_entry(key, value)?;
                }
                map.end()
            }
        }
    }
}

/// `Ok(None)` if the text is not well-formed XML.
pub(super) fn parse(text: &str) -> Result<Option<Value>, ConvertError> {
    let text = text.trim();
    if !text.starts_with('<') {
        return Ok(None);
    }
    if exceeds_limits(text) {
        return Err(ConvertError::TooComplex);
    }
    let options = ParsingOptions {
        nodes_limit: MAX_NODES,
        ..ParsingOptions::default()
    };
    let document = match Document::parse_with_options(text, options) {
        Ok(document) => document,
        Err(Error::NodesLimitReached) => return Err(ConvertError::TooComplex),
        Err(_) => return Ok(None),
    };
    let root = document.root_element();
    let entry = (name(text, root).to_owned(), element(text, root, 1)?);
    Ok(Some(Value::Object(vec![entry])))
}

fn element(source: &str, node: Node<'_, '_>, depth: usize) -> Result<Value, ConvertError> {
    if depth > MAX_DEPTH {
        return Err(ConvertError::TooComplex);
    }
    let mut entries: Vec<(String, Value)> = node
        .attributes()
        .map(|a| {
            let key = &source[a.range_qname()];
            (format!("@{key}"), Value::Text(a.value().to_owned()))
        })
        .collect();
    let mut children: Vec<(String, Vec<Value>)> = Vec::new();
    let mut positions: HashMap<String, usize> = HashMap::new();
    let mut text = String::new();
    for child in node.children() {
        if child.is_element() {
            let key = name(source, child).to_owned();
            let position = *positions.entry(key.clone()).or_insert_with(|| {
                children.push((key, Vec::new()));
                children.len() - 1
            });
            children[position]
                .1
                .push(element(source, child, depth + 1)?);
        } else if child.is_text() {
            text.push_str(child.text().unwrap_or_default());
        }
    }
    if entries.is_empty() && children.is_empty() {
        return Ok(Value::Text(text));
    }
    if !text.trim().is_empty() {
        entries.push(("#text".to_owned(), Value::Text(text.trim().to_owned())));
    }
    entries.extend(children.into_iter().map(|(key, mut values)| {
        let value = match values.len() {
            1 => values.swap_remove(0),
            _ => Value::List(values),
        };
        (key, value)
    }));
    Ok(Value::Object(entries))
}

/// The name as written in the source. Looking the prefix up from the namespace could pick
/// another, much longer one.
fn name<'a>(source: &'a str, node: Node<'_, '_>) -> &'a str {
    let tag = &source[node.range().start + 1..];
    let end = tag.find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>');
    &tag[..end.unwrap_or(tag.len())]
}
