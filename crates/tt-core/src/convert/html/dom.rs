//! A small forgiving tree built from the HTML tokenizer. Not a full HTML5 tree builder: that
//! one is quadratic in the nesting depth and needs no depth limit, both wrong for untrusted
//! clipboard data.

use std::collections::HashMap;

use html5gum::{DefaultEmitter, StartTag, Token, Tokenizer};

use super::style::{self, Style};

/// Elements deeper than this are not created; their content joins the deepest one.
const MAX_DEPTH: usize = 64;

pub(super) enum Node {
    Text(String),
    Element(Element),
}

#[derive(Default)]
pub(super) struct Element {
    pub name: String,
    pub style: Style,
    /// `href` of a link or `src` of an image.
    pub url: Option<String>,
    pub alt: Option<String>,
    pub class: Option<String>,
    /// `start` of a list, `colspan` of a cell.
    pub number: Option<u32>,
    pub checkbox: Option<bool>,
    pub children: Vec<Node>,
    /// Whether this is a block element or contains one.
    pub block: bool,
}

/// Returns the root's children.
pub(super) fn parse(html: &str) -> Vec<Node> {
    let mut emitter = DefaultEmitter::default();
    emitter.naively_switch_states(true);
    let mut builder = Builder {
        stack: vec![Element::default()],
        overflow: HashMap::new(),
        dropped: None,
    };
    for Ok(token) in Tokenizer::new_with_emitter(html, emitter) {
        match token {
            Token::StartTag(tag) => builder.start(&tag),
            Token::EndTag(tag) => builder.end(&String::from_utf8_lossy(&tag.name)),
            Token::String(text) => builder.text(&String::from_utf8_lossy(&text.value)),
            Token::Comment(_) | Token::Doctype(_) | Token::Error(_) => {}
            Token::ProcessingInstruction(_) => {}
        }
    }
    while builder.stack.len() > 1 {
        builder.pop();
    }
    builder
        .stack
        .pop()
        .map(|root| root.children)
        .unwrap_or_default()
}

struct Builder {
    stack: Vec<Element>,
    /// Open tags skipped by the depth limit, so their end tags close nothing else.
    overflow: HashMap<String, usize>,
    /// Name and nesting count of an element whose content is discarded.
    dropped: Option<(String, usize)>,
}

impl Builder {
    fn start(&mut self, tag: &StartTag<()>) {
        let name = String::from_utf8_lossy(&tag.name).into_owned();
        if let Some((dropped, count)) = &mut self.dropped {
            *count += usize::from(*dropped == name);
            return;
        }
        if is_dropped(&name) {
            if !tag.self_closing {
                self.dropped = Some((name, 1));
            }
            return;
        }
        self.close_implied(&name);
        let element = element(name, tag);
        if is_void(&element.name) {
            self.append(Node::Element(element));
        } else if self.stack.len() > MAX_DEPTH {
            *self.overflow.entry(element.name).or_default() += 1;
        } else {
            self.stack.push(element);
        }
    }

    fn end(&mut self, name: &str) {
        if let Some((dropped, count)) = &mut self.dropped {
            if dropped == name {
                *count -= 1;
                if *count == 0 {
                    self.dropped = None;
                }
            }
            return;
        }
        if let Some(count) = self.overflow.get_mut(name).filter(|count| **count > 0) {
            *count -= 1;
            return;
        }
        // A stray end tag must not close a table around it.
        let barrier: &[&str] = match name {
            "table" => &[],
            "tr" | "td" | "th" | "tbody" | "thead" | "tfoot" => &["table"],
            _ => &["table", "td", "th"],
        };
        self.close_nearest(&[name], barrier);
    }

    fn text(&mut self, text: &str) {
        if self.dropped.is_none() {
            self.append(Node::Text(text.to_owned()));
        }
    }

    /// Closes what HTML closes by itself when `name` opens, and opens missing table parts.
    fn close_implied(&mut self, name: &str) {
        match name {
            "li" => self.close_nearest(&["li"], &["ul", "ol", "table", "td"]),
            "dt" | "dd" => self.close_nearest(&["dt", "dd"], &["dl", "table", "td"]),
            "tr" => {
                self.close_nearest(&["tr"], &["table"]);
                self.require(&["table", "tbody", "thead", "tfoot"], "table");
            }
            "td" | "th" => {
                self.close_nearest(&["td", "th"], &["tr", "table"]);
                self.require(&["tr"], "tr");
            }
            _ => {}
        }
        if is_block(name) {
            self.close_nearest(&["p"], &["table", "td", "th", "li", "blockquote", "div"]);
        }
    }

    /// Opens `missing` unless the current element is one of `parents`.
    fn require(&mut self, parents: &[&str], missing: &str) {
        let current = self.stack.last().map(|e| e.name.as_str());
        if current.is_some_and(|name| parents.contains(&name)) || self.stack.len() >= MAX_DEPTH {
            return;
        }
        if missing == "tr" {
            self.require(&["table", "tbody", "thead", "tfoot"], "table");
        }
        self.stack.push(Element {
            name: missing.to_owned(),
            block: true,
            ..Element::default()
        });
    }

    fn close_nearest(&mut self, names: &[&str], barrier: &[&str]) {
        let found = self
            .stack
            .iter()
            .skip(1)
            .rev()
            .map(|e| e.name.as_str())
            .take_while(|name| names.contains(name) || !barrier.contains(name))
            .position(|name| names.contains(&name));
        if let Some(from_top) = found {
            for _ in 0..=from_top {
                self.pop();
            }
        }
    }

    fn pop(&mut self) {
        if let Some(element) = self.stack.pop() {
            self.append(Node::Element(element));
        }
    }

    fn append(&mut self, node: Node) {
        let Some(parent) = self.stack.last_mut() else {
            return;
        };
        if let Node::Element(child) = &node {
            parent.block |= child.block;
        }
        match (parent.children.last_mut(), node) {
            (Some(Node::Text(previous)), Node::Text(text)) => previous.push_str(&text),
            (_, node) => parent.children.push(node),
        }
    }
}

fn element(name: String, tag: &StartTag<()>) -> Element {
    let attribute = |key: &str| {
        tag.attributes
            .get(key.as_bytes())
            .map(|value| String::from_utf8_lossy(&value.value).into_owned())
    };
    let is_checkbox =
        name == "input" && attribute("type").is_some_and(|t| t.eq_ignore_ascii_case("checkbox"));
    Element {
        style: attribute("style")
            .map(|css| style::parse(&css))
            .unwrap_or_default(),
        url: attribute(if name == "img" { "src" } else { "href" }),
        alt: attribute("alt"),
        class: attribute("class"),
        number: attribute(if name == "ol" { "start" } else { "colspan" })
            .and_then(|n| n.trim().parse().ok()),
        checkbox: is_checkbox.then(|| attribute("checked").is_some()),
        block: is_block(&name),
        children: Vec::new(),
        name,
    }
}

fn is_dropped(name: &str) -> bool {
    matches!(
        name,
        "script"
            | "style"
            | "title"
            | "noscript"
            | "template"
            | "svg"
            | "iframe"
            | "object"
            | "xml"
            | "select"
            | "textarea"
    )
}

fn is_void(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "body"
            | "caption"
            | "center"
            | "dd"
            | "details"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "html"
            | "li"
            | "main"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "summary"
            | "table"
            | "tbody"
            | "td"
            | "tfoot"
            | "th"
            | "thead"
            | "tr"
            | "ul"
    )
}
