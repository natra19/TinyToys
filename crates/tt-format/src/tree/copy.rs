//! "Copy path" and "Copy value".

use std::sync::atomic::AtomicBool;

use super::{Node, NodeKind, Tree};
use crate::json::{unescape, write};
use crate::{Error, Indent, guard};

impl Tree {
    /// `$.items[0]["first name"]` for JSON, `/order/item[2]/@id` for XML.
    #[must_use]
    pub fn path(&self, index: usize) -> Option<String> {
        let mut id = *self.visible.get(index)?;
        let mut steps = Vec::new();
        loop {
            let node = &self.nodes[id as usize];
            if self.xml {
                steps.push(self.xml_step(node));
            } else if id != 0 {
                steps.push(self.json_step(node));
            }
            if id == 0 {
                break;
            }
            id = node.parent;
        }
        if !self.xml {
            steps.push("$".to_owned());
        }
        steps.reverse();
        Some(steps.concat())
    }

    fn json_step(&self, node: &Node) -> String {
        if self.nodes[node.parent as usize].kind == NodeKind::Array {
            return format!("[{}]", node.index);
        }
        let key = unescape(node.name.of(&self.source));
        let plain = key.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '$')
            && key
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '$');
        if plain {
            format!(".{key}")
        } else {
            format!("[{}]", quote(&key))
        }
    }

    fn xml_step(&self, node: &Node) -> String {
        let name = node.name.of(&self.pool);
        let name = match node.kind {
            NodeKind::Attribute => return format!("/@{name}"),
            NodeKind::Text => "text()",
            _ => name,
        };
        match node.index {
            0 => format!("/{name}"),
            n => format!("/{name}[{n}]"),
        }
    }

    /// JSON: a string unescaped, another scalar as written, an object or array as its source
    /// re-indented. XML: an attribute or text unescaped, an element as its source.
    ///
    /// # Errors
    /// A row that is not there gives an empty text; re-indenting may exceed the output limit.
    pub fn copy_value(&self, index: usize, indent: Indent) -> Result<String, Error> {
        let Some(&id) = self.visible.get(index) else {
            return Ok(String::new());
        };
        let node = &self.nodes[id as usize];
        let source = node.source.of(&self.source);
        match node.kind {
            NodeKind::String => Ok(unescape(source)),
            NodeKind::Number | NodeKind::Bool | NodeKind::Null => Ok(source.to_owned()),
            NodeKind::Attribute | NodeKind::Text => Ok(node.value.of(&self.pool).to_owned()),
            NodeKind::Element => Ok(source.to_owned()),
            NodeKind::Object | NodeKind::Array => {
                let line_break = guard::line_break(&self.source);
                let cancel = AtomicBool::new(false);
                write(source, Some(indent.unit()), line_break, &cancel)
            }
        }
    }
}

/// A JSON string with minimal escapes.
fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
