//! JSON and XML colouring of any byte range of a large text. One pass at load keeps the
//! tokenizer state every few kilobytes, so that a row in a long comment, CDATA section or line
//! is coloured from the nearest mark instead of from the start.

mod json;
mod xml;

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

/// What the text is coloured as. Other formats are one colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    Plain,
    Json,
    Xml,
}

/// The colour of a token; the numbers are those of `ui/viewer/row.slint`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Class {
    #[default]
    Plain = 0,
    Key = 1,
    Str = 2,
    Number = 3,
    Literal = 4,
    Comment = 5,
    Punct = 6,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum State {
    #[default]
    Start,
    JsonString {
        key: bool,
    },
    JsonLineComment,
    JsonBlockComment,
    XmlName,
    XmlTag,
    XmlValue(u8),
    XmlComment,
    XmlCData,
    XmlInstruction,
    /// A DOCTYPE, with the depth of its `[` brackets.
    XmlDeclaration(u8),
}

/// One token from `at`, not much further than `limit`: its end (always past `at`), its class
/// and the state after it.
type Lexer = fn(&[u8], usize, State, usize) -> (usize, Class, State);

/// Distance between marks, in bytes.
const MARK_EVERY: usize = 4096;

#[derive(Debug)]
pub(crate) struct Syntax {
    lexer: Lexer,
    marks: Vec<(u32, State)>,
}

impl Syntax {
    pub(super) fn build(text: &str, language: Language, cancel: &AtomicBool) -> Option<Self> {
        let lexer: Lexer = match language {
            Language::Xml => xml::token,
            Language::Json | Language::Plain => json::token,
        };
        let bytes = text.as_bytes();
        let mut marks = vec![(0, State::Start)];
        let (mut at, mut state, mut next) = (0, State::Start, MARK_EVERY);
        while at < bytes.len() {
            let (end, _, after) = lexer(bytes, at, state, next);
            (at, state) = (end, after);
            if at >= next {
                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                marks.push((at as u32, state));
                next = at + MARK_EVERY;
            }
        }
        Some(Self { lexer, marks })
    }

    /// The tokens that cover `range`, clipped to it.
    pub(crate) fn spans(&self, text: &str, range: Range<usize>) -> Vec<(Range<usize>, Class)> {
        let bytes = text.as_bytes();
        let mark = self.marks.partition_point(|m| m.0 as usize <= range.start);
        let (at, mut state) = self.marks[mark.saturating_sub(1)];
        let mut at = at as usize;
        let mut spans = Vec::new();
        while at < range.end.min(bytes.len()) {
            // tokens before the range are skipped up to its start
            let limit = if at < range.start {
                range.start
            } else {
                range.end
            };
            let (end, class, after) = (self.lexer)(bytes, at, state, limit);
            if end > range.start {
                spans.push((at.max(range.start)..end.min(range.end), class));
            }
            (at, state) = (end, after);
        }
        spans
    }
}

#[cfg(test)]
mod tests;
