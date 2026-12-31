//! Block level rendering: paragraphs, headings, quotes and code blocks.

use super::Mode;
use super::budget::Budget;
use super::dom::{Element, Node};
use super::inline::{Inline, Marks, is_code_element};
use super::{list, table};
use crate::convert::{ConvertError, MAX_TEXT_BYTES};

/// A rendered block.
pub(super) struct Block {
    pub text: String,
    /// Paragraph-like blocks get a blank line around them in plain text too.
    pub spaced: bool,
}

pub(super) fn render(nodes: &[Node], mode: Mode) -> Result<String, ConvertError> {
    let budget = Budget::new();
    let mut writer = Writer::new(mode, &budget);
    writer.nodes(nodes, &Marks::default());
    let text = join(&writer.finish());
    if budget.is_exhausted() || text.len() > MAX_TEXT_BYTES {
        return Err(ConvertError::TooLarge);
    }
    Ok(text)
}

pub(super) fn join(blocks: &[Block]) -> String {
    let mut out = String::new();
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            let blank_line = block.spaced || blocks[index - 1].spaced;
            out.push_str(if blank_line { "\n\n" } else { "\n" });
        }
        out.push_str(&block.text);
    }
    out
}

/// Collects blocks; inline content gathers until the next block boundary.
pub(super) struct Writer<'a> {
    pub mode: Mode,
    pub budget: &'a Budget,
    pub blocks: Vec<Block>,
    pub inline: Inline,
}

impl<'a> Writer<'a> {
    pub fn new(mode: Mode, budget: &'a Budget) -> Self {
        Writer {
            mode,
            budget,
            blocks: Vec::new(),
            inline: Inline::default(),
        }
    }

    pub fn finish(mut self) -> Vec<Block> {
        self.flush(false);
        self.blocks
    }

    /// Ends the current paragraph.
    pub fn flush(&mut self, spaced: bool) {
        let inline = std::mem::take(&mut self.inline);
        for text in inline.finish(self.mode, self.budget) {
            self.push(text, spaced);
        }
    }

    pub fn push(&mut self, text: String, spaced: bool) {
        // Markdown always needs a blank line between blocks.
        let spaced = spaced || self.mode == Mode::Markdown;
        // The separator; the text itself was charged when it was written.
        if !text.is_empty() && self.budget.charge(2) {
            self.blocks.push(Block { text, spaced });
        }
    }

    pub fn nodes(&mut self, nodes: &[Node], marks: &Marks) {
        let mut index = 0;
        while index < nodes.len() && !self.budget.is_exhausted() {
            let used = list::word_list(self, &nodes[index..], marks);
            if used > 0 {
                index += used;
                continue;
            }
            match &nodes[index] {
                Node::Text(text) => self.inline.text(text, marks),
                Node::Element(element) => self.element(element, marks),
            }
            index += 1;
        }
    }

    fn element(&mut self, element: &Element, marks: &Marks) {
        if element.style.hidden || element.style.word_list_marker {
            return;
        }
        if !element.block {
            self.inline_element(element, marks);
            return;
        }
        let inner = marks.apply(element);
        match element.name.as_str() {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.heading(element, inner),
            "pre" => self.code_block(element),
            "div" if element.style.monospace && element.style.preformatted == Some(true) => {
                self.code_block(element);
            }
            "blockquote" => self.quote(element, &inner),
            "ul" | "ol" => list::list(self, element, &inner),
            "li" => list::orphan_item(self, element, &inner),
            "table" => table::table(self, element, &inner),
            "hr" => {
                self.flush(false);
                if self.mode == Mode::Markdown {
                    self.push("---".to_owned(), true);
                }
            }
            name => {
                let spaced = matches!(name, "p" | "dl" | "figure");
                self.flush(false);
                self.nodes(&element.children, &inner);
                self.flush(spaced);
            }
        }
    }

    fn inline_element(&mut self, element: &Element, marks: &Marks) {
        match element.name.as_str() {
            "br" => self.inline.line_break(),
            "img" => self.inline.image(element, marks, self.mode),
            "input" => {
                if let Some(checked) = element.checkbox {
                    let mark = if checked { "[x] " } else { "[ ] " };
                    self.inline.raw(mark, marks);
                }
            }
            _ => self.nodes(&element.children, &marks.apply(element)),
        }
    }

    fn heading(&mut self, element: &Element, marks: Marks) {
        self.flush(false);
        let mut content = Writer::new(self.mode, self.budget);
        content.nodes(&element.children, &marks.in_heading());
        let text = join(&content.finish())
            .replace("\\\n", " ")
            .replace('\n', " ");
        if text.is_empty() {
            return;
        }
        let level = usize::from(element.name.as_bytes()[1] - b'0');
        match self.mode {
            Mode::Markdown => self.push(format!("{} {text}", "#".repeat(level)), true),
            Mode::Plain => self.push(text, true),
        }
    }

    fn quote(&mut self, element: &Element, marks: &Marks) {
        self.flush(false);
        let mut content = Writer::new(self.mode, self.budget);
        content.nodes(&element.children, marks);
        let text = join(&content.finish());
        if self.mode == Mode::Plain || text.is_empty() {
            self.push(text, true);
            return;
        }
        if !self.budget.charge(3 * line_count(&text)) {
            return;
        }
        let quoted: Vec<String> = text
            .split('\n')
            .map(|line| format!("> {line}").trim_end().to_owned())
            .collect();
        self.push(quoted.join("\n"), true);
    }

    fn code_block(&mut self, element: &Element) {
        self.flush(false);
        let mut code = String::new();
        raw_text(&element.children, &mut code);
        let code = code.replace('\u{A0}', " ").replace('\r', "");
        let code = code.trim_matches('\n');
        if code.trim().is_empty() || !self.budget.charge(code.len()) {
            return;
        }
        if self.mode == Mode::Plain {
            self.push(code.to_owned(), true);
            return;
        }
        let fence = "`".repeat(longest_backtick_run(code).max(2) + 1);
        let language = language(element).unwrap_or_default();
        if self.budget.charge(2 * fence.len() + language.len()) {
            self.push(format!("{fence}{language}\n{code}\n{fence}"), true);
        }
    }
}

pub(super) fn line_count(text: &str) -> usize {
    text.bytes().filter(|b| *b == b'\n').count() + 1
}

pub(super) fn longest_backtick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

/// Text of a code block, where each inner `div` or `p` is a line.
fn raw_text(nodes: &[Node], out: &mut String) {
    for node in nodes {
        match node {
            Node::Text(text) => out.push_str(text),
            Node::Element(element) if element.name == "br" => out.push('\n'),
            Node::Element(element) if element.style.hidden => {}
            Node::Element(element) => {
                let line = matches!(element.name.as_str(), "div" | "p" | "li" | "tr");
                if line && !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                raw_text(&element.children, out);
                if line && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
        }
    }
}

/// From a `language-x` class on the block or on the `code` element inside it.
fn language(element: &Element) -> Option<String> {
    let of = |e: &Element| {
        let classes = e.class.as_deref()?.split_whitespace();
        classes
            .filter_map(|class| class.strip_prefix("language-"))
            .find(|name| {
                name.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-#_".contains(c))
            })
            .map(str::to_owned)
    };
    of(element).or_else(|| {
        element.children.iter().find_map(|child| match child {
            Node::Element(e) if is_code_element(&e.name) => of(e),
            _ => None,
        })
    })
}
