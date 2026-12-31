//! Lists: `ul`, `ol` and the styled paragraphs Word uses instead.

use super::Mode;
use super::blocks::{Writer, join, line_count};
use super::dom::{Element, Node};
use super::inline::Marks;

pub(super) fn list(writer: &mut Writer, element: &Element, marks: &Marks) {
    writer.flush(false);
    let ordered = element.name == "ol";
    let mut number = element.number.unwrap_or(1);
    let mut lines: Vec<String> = Vec::new();
    let mut indent = 2;
    for child in &element.children {
        let item = match child {
            Node::Element(item) if item.name == "li" => Some(item),
            _ => None,
        };
        let mut content = Writer::new(writer.mode, writer.budget);
        match item {
            Some(item) if !item.style.hidden => {
                content.nodes(&item.children, &marks.apply(item));
            }
            Some(_) => continue,
            None => content.nodes(std::slice::from_ref(child), marks),
        }
        let text = item_text(content);
        if text.is_empty() {
            continue;
        }
        // The longest marker is "4294967295. ".
        if !writer.budget.charge(12 * line_count(&text)) {
            break;
        }
        if item.is_some() {
            let marker = if ordered {
                format!("{number}. ")
            } else {
                "- ".to_owned()
            };
            number = number.saturating_add(1);
            indent = marker.len();
            lines.push(prefixed(&marker, &text));
        } else {
            // A list directly inside a list (Google Docs) belongs to the item before it.
            lines.push(prefixed(&" ".repeat(indent), &text));
        }
    }
    writer.push(lines.join("\n"), true);
}

/// A list item without a list around it.
pub(super) fn orphan_item(writer: &mut Writer, element: &Element, marks: &Marks) {
    writer.flush(false);
    let mut content = Writer::new(writer.mode, writer.budget);
    content.nodes(&element.children, marks);
    let text = item_text(content);
    if !text.is_empty() && writer.budget.charge(2 * line_count(&text)) {
        writer.push(prefixed("- ", &text), false);
    }
}

/// Keeps a list tight: an item's paragraphs are not separated from its nested list.
fn item_text(content: Writer) -> String {
    let mut blocks = content.finish();
    for block in &mut blocks {
        let starts_list = block.text.starts_with("- ") || block.text.starts_with("1. ");
        block.spaced &= !starts_list;
    }
    let mut out = String::new();
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            out.push_str(if block.spaced { "\n\n" } else { "\n" });
        }
        out.push_str(&block.text);
    }
    out
}

fn prefixed(marker: &str, text: &str) -> String {
    let indent = " ".repeat(marker.len());
    let mut out = String::from(marker);
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
            if !line.is_empty() {
                out.push_str(&indent);
            }
        }
        out.push_str(line);
    }
    out
}

/// Renders the run of Word list paragraphs at the start of `nodes`. Returns how many nodes it
/// used, 0 if there is no such list.
pub(super) fn word_list(writer: &mut Writer, nodes: &[Node], marks: &Marks) -> usize {
    let mut used = 0;
    let mut lines = Vec::new();
    // Marker width per level, and the next number of each level.
    let mut levels: Vec<(usize, u32)> = Vec::new();
    for (index, node) in nodes.iter().enumerate() {
        let element = match node {
            Node::Element(element) => element,
            // Whitespace between the paragraphs.
            Node::Text(text) if used > 0 && text.trim().is_empty() => continue,
            Node::Text(_) => break,
        };
        let Some(level) = element.style.word_list_level else {
            break;
        };
        used = index + 1;
        let level = usize::from(level.clamp(1, 9));
        let mut content = Writer::new(writer.mode, writer.budget);
        content.nodes(&element.children, &marks.apply(element));
        let text = join(&content.finish());
        if text.is_empty() {
            continue;
        }
        levels.truncate(level);
        levels.resize(level, (2, 1));
        let ordered = marker_of(element).is_some_and(|m| is_number(&m));
        let marker = match levels.last_mut() {
            Some((width, number)) if ordered => {
                let marker = format!("{number}. ");
                (*width, *number) = (marker.len(), number.saturating_add(1));
                marker
            }
            _ => "- ".to_owned(),
        };
        let indent: usize = levels[..level - 1].iter().map(|(width, _)| width).sum();
        if !writer
            .budget
            .charge((marker.len() + indent) * line_count(&text))
        {
            break;
        }
        let item = prefixed(&marker, &text);
        lines.push(prefixed(&" ".repeat(indent), &item));
    }
    if used > 0 {
        writer.flush(writer.mode == Mode::Markdown);
        writer.push(lines.join("\n"), true);
    }
    used
}

/// The text of the bullet or number Word wrote for this paragraph.
fn marker_of(element: &Element) -> Option<String> {
    element.children.iter().find_map(|child| match child {
        Node::Element(e) if e.style.word_list_marker => Some(text_of(e)),
        Node::Element(e) => marker_of(e),
        Node::Text(_) => None,
    })
}

fn text_of(element: &Element) -> String {
    element
        .children
        .iter()
        .map(|child| match child {
            Node::Text(text) => text.clone(),
            Node::Element(e) => text_of(e),
        })
        .collect()
}

/// `1.`, `a)`, `iv.` and the like; bullets are single symbols.
fn is_number(marker: &str) -> bool {
    let marker = marker.trim_matches(|c: char| c.is_whitespace());
    marker
        .strip_suffix(['.', ')'])
        .is_some_and(|body| !body.is_empty() && body.chars().all(|c| c.is_alphanumeric()))
}
