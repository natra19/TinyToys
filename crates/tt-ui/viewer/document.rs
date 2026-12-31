//! One source text with its line index and colour state.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::syntax::{Language, Syntax};

/// Which of the two texts of a comparison.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Left,
    Right,
}

impl Side {
    pub(crate) fn index(self) -> usize {
        match self {
            Side::Left => 0,
            Side::Right => 1,
        }
    }
}

/// How often the loops of the viewer look at the cancel flag.
pub(crate) const CANCEL_EVERY: usize = 4096;

/// Where every line of a text starts. A line ends at `\n` or `\r\n`; a final line break does
/// not start another line.
#[derive(Debug, Default)]
pub struct LineIndex {
    starts: Vec<u32>,
}

impl LineIndex {
    /// `None` when cancelled. Texts are at most 64 MiB, so offsets fit `u32`.
    pub fn build(text: &str, cancel: &AtomicBool) -> Option<Self> {
        let mut starts = vec![0];
        for (at, _) in text.match_indices('\n') {
            if at + 1 < text.len() {
                starts.push((at + 1) as u32);
            }
            if starts.len().is_multiple_of(CANCEL_EVERY) && cancel.load(Ordering::Relaxed) {
                return None;
            }
        }
        Some(Self { starts })
    }

    /// Never zero: an empty text is one empty line.
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// Bytes of line `line` in `text`, without its line break.
    fn range(&self, text: &str, line: usize) -> std::ops::Range<usize> {
        let Some(&start) = self.starts.get(line) else {
            return text.len()..text.len();
        };
        let start = start as usize;
        let end = self
            .starts
            .get(line + 1)
            .map_or(text.len(), |&next| next as usize);
        let body = &text[start..end];
        let body = body
            .strip_suffix('\n')
            .map_or(body, |b| b.strip_suffix('\r').unwrap_or(b));
        start..start + body.len()
    }
}

/// A source text ready to be shown. Cheap to clone.
#[derive(Clone, Debug)]
pub struct Document {
    text: Arc<str>,
    lines: Arc<LineIndex>,
    syntax: Option<Arc<Syntax>>,
}

impl Document {
    /// Indexes lines and colour state; `None` when cancelled. Run it on a worker for large texts.
    pub fn new(text: Arc<str>, language: Language, cancel: &AtomicBool) -> Option<Self> {
        let lines = Arc::new(LineIndex::build(&text, cancel)?);
        let syntax = match language {
            Language::Plain => None,
            Language::Json | Language::Xml => {
                Some(Arc::new(Syntax::build(&text, language, cancel)?))
            }
        };
        Some(Self {
            text,
            lines,
            syntax,
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// The line without its line break; empty past the end.
    pub fn line(&self, line: usize) -> &str {
        &self.text[self.lines.range(&self.text, line)]
    }

    /// The offset in the whole text of byte `byte` of line `line`.
    pub(crate) fn offset(&self, line: usize, byte: usize) -> usize {
        let range = self.lines.range(&self.text, line);
        range.start.saturating_add(byte).min(range.end)
    }

    /// The line break the text uses, from the first one.
    pub(crate) fn eol(&self) -> &'static str {
        match self.text.find('\n') {
            Some(at) if !self.text[..at].ends_with('\r') => "\n",
            _ => "\r\n",
        }
    }

    pub(crate) fn syntax(&self) -> Option<&Syntax> {
        self.syntax.as_deref()
    }
}
