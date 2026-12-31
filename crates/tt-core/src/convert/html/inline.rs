//! Inline content: styled runs of text, merged before they are written so that adjacent runs
//! with the same formatting share their markers.

use std::rc::Rc;

use super::Mode;
use super::budget::Budget;
use super::dom::Element;
use super::escape::{escape, escape_line_start, link_destination, safe_url};

/// Formatting in effect.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Marks {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    preformatted: bool,
    heading: bool,
    /// Shared, because every run of a link carries it.
    link: Option<Rc<str>>,
}

pub(super) fn is_code_element(name: &str) -> bool {
    matches!(name, "code" | "kbd" | "samp" | "tt")
}

impl Marks {
    /// The marks inside `element`. Inline CSS wins over the element name, which is how Google
    /// Docs turns off the `<b>` it wraps everything in.
    pub fn apply(&self, element: &Element) -> Marks {
        let name = element.name.as_str();
        let style = element.style;
        let mut marks = self.clone();
        marks.bold = style
            .bold
            .unwrap_or(marks.bold || matches!(name, "b" | "strong"));
        marks.italic = style
            .italic
            .unwrap_or(marks.italic || matches!(name, "i" | "em"));
        marks.strike |= style.strike || matches!(name, "s" | "del" | "strike");
        marks.code |= is_code_element(name) || (style.monospace && !element.block);
        marks.preformatted = style.preformatted.unwrap_or(marks.preformatted);
        if name == "a" {
            marks.link = element.url.as_deref().and_then(safe_url).map(Rc::from);
        }
        marks
    }

    pub fn in_heading(mut self) -> Marks {
        self.heading = true;
        self
    }

    /// Markdown markers, outermost first.
    fn markers(&self) -> impl Iterator<Item = &'static str> {
        [
            (self.strike, "~~"),
            // Headings are bold already.
            (self.bold && !self.heading, "**"),
            (self.italic, "*"),
        ]
        .into_iter()
        .filter_map(|(on, marker)| (on && !self.code).then_some(marker))
    }
}

enum Piece {
    /// Text and whether it is already Markdown.
    Run(String, Marks, bool),
    Break,
}

/// The content of one paragraph.
#[derive(Default)]
pub(super) struct Inline {
    pieces: Vec<Piece>,
    /// Whether the last character was collapsible whitespace.
    space: bool,
}

impl Inline {
    pub fn text(&mut self, text: &str, marks: &Marks) {
        if marks.preformatted {
            for (index, line) in text.split('\n').enumerate() {
                if index > 0 {
                    self.line_break();
                }
                self.add(line.replace('\r', ""), marks, false);
                self.space = false;
            }
            return;
        }
        let mut collapsed = String::with_capacity(text.len());
        for c in text.chars() {
            let is_space = c.is_ascii_whitespace();
            if !(is_space && self.space) {
                collapsed.push(if is_space { ' ' } else { c });
            }
            self.space = is_space;
        }
        self.add(collapsed, marks, false);
    }

    /// Adds text that is not escaped.
    pub fn raw(&mut self, text: &str, marks: &Marks) {
        self.add(text.to_owned(), marks, true);
        self.space = text.ends_with(' ');
    }

    fn add(&mut self, text: String, marks: &Marks, raw: bool) {
        if text.is_empty() {
            return;
        }
        match self.pieces.last_mut() {
            Some(Piece::Run(previous, m, r)) if m == marks && *r == raw => {
                previous.push_str(&text);
            }
            _ => self.pieces.push(Piece::Run(text, marks.clone(), raw)),
        }
    }

    pub fn line_break(&mut self) {
        self.pieces.push(Piece::Break);
        self.space = true;
    }

    pub fn image(&mut self, element: &Element, marks: &Marks, mode: Mode) {
        let alt = element.alt.as_deref().unwrap_or_default().trim();
        let source = element.url.as_deref().and_then(safe_url);
        match source.filter(|url| mode == Mode::Markdown && !url.starts_with("mailto:")) {
            Some(url) => {
                let alt = escape(alt, true);
                self.raw(&format!("![{alt}]({})", link_destination(&url)), marks);
            }
            None if mode == Mode::Markdown => self.text(alt, marks),
            None => {}
        }
    }

    /// The paragraphs of this content: two breaks in a row separate them.
    pub fn finish(self, mode: Mode, budget: &Budget) -> Vec<String> {
        let mut paragraphs = Vec::new();
        let mut lines: Vec<String> = Vec::new();
        let mut line: Vec<(String, Marks, bool)> = Vec::new();
        let ends = self.pieces.into_iter().chain([Piece::Break, Piece::Break]);
        for piece in ends {
            match piece {
                Piece::Run(text, marks, raw) => line.push((text, marks, raw)),
                Piece::Break => {
                    let text = write_line(&std::mem::take(&mut line), mode, budget);
                    // With its line break.
                    if !text.is_empty() && !budget.charge(text.len() + 2) {
                        break;
                    }
                    if !text.is_empty() {
                        lines.push(text);
                    } else if !lines.is_empty() {
                        let separator = if mode == Mode::Markdown { "\\\n" } else { "\n" };
                        paragraphs.push(std::mem::take(&mut lines).join(separator));
                    }
                }
            }
        }
        paragraphs
    }
}

fn write_line(runs: &[(String, Marks, bool)], mode: Mode, budget: &Budget) -> String {
    let preformatted = runs.iter().any(|(_, marks, _)| marks.preformatted);
    let text = match mode {
        Mode::Plain => runs.iter().map(|(text, ..)| text.as_str()).collect(),
        Mode::Markdown => write_markdown(runs, budget),
    };
    let text = text.replace('\u{A0}', " ");
    match (preformatted, text.trim().is_empty()) {
        (_, true) => String::new(),
        (true, false) => text.trim_end().to_owned(),
        (false, false) => text.trim().to_owned(),
    }
}

fn write_markdown(runs: &[(String, Marks, bool)], budget: &Budget) -> String {
    let mut out = String::new();
    for group in runs.chunk_by(|a, b| a.1.link == b.1.link) {
        // A link split by other links writes its URL again for every part.
        if !budget.fits(out.len()) {
            budget.charge(out.len());
            break;
        }
        let Some(url) = &group[0].1.link else {
            write_group(&mut out, group, false);
            continue;
        };
        let visible: String = group.iter().map(|(text, ..)| text.as_str()).collect();
        let label = visible.trim();
        if label.is_empty() {
            out.push_str(&visible);
        } else if label == &**url && !url.contains(['<', '>', ' ']) {
            out.push_str(&format!("<{url}>"));
        } else {
            let mut inner = String::new();
            write_group(&mut inner, group, true);
            let start = inner.len() - inner.trim_start().len();
            let end = inner.trim_end().len();
            out.push_str(&inner[..start]);
            out.push_str(&format!(
                "[{}]({})",
                &inner[start..end],
                link_destination(url)
            ));
            out.push_str(&inner[end..]);
        }
    }
    out
}

/// Writes runs with their markers. Whitespace stays outside the markers.
fn write_group(out: &mut String, runs: &[(String, Marks, bool)], in_link: bool) {
    let mut open: Vec<&str> = Vec::new();
    let mut pending = String::new();
    // Asked once: a long indented line must not be scanned again for every run.
    let mut at_line_start = !in_link && out.trim().is_empty();
    for (text, marks, raw) in runs {
        let core = text.trim();
        if core.is_empty() {
            pending.push_str(text);
            continue;
        }
        let start = text.len() - text.trim_start().len();
        let wanted: Vec<&str> = marks.markers().collect();
        let keep = open.iter().take_while(|m| wanted.contains(m)).count();
        open.drain(keep..).rev().for_each(|m| out.push_str(m));
        out.push_str(&pending);
        out.push_str(&text[..start]);
        for marker in wanted {
            if !open.contains(&marker) {
                out.push_str(marker);
                open.push(marker);
            }
        }
        if *raw {
            out.push_str(core);
        } else if marks.code {
            write_code(out, core);
        } else if at_line_start {
            out.push_str(&escape_line_start(core, escape(core, in_link)));
        } else {
            out.push_str(&escape(core, in_link));
        }
        at_line_start = false;
        pending = text[start + core.len()..].to_owned();
    }
    open.into_iter().rev().for_each(|m| out.push_str(m));
    out.push_str(&pending);
}

fn write_code(out: &mut String, code: &str) {
    let fence = "`".repeat(super::blocks::longest_backtick_run(code) + 1);
    let pad = if code.starts_with('`') || code.ends_with('`') {
        " "
    } else {
        ""
    };
    out.push_str(&format!("{fence}{pad}{code}{pad}{fence}"));
}
