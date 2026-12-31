//! The runs of one visual row: stretches of one colour, background and glyph width.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use super::syntax::Class;
use super::wrap::{Segment, is_hidden, width_at};

/// The most runs a row is drawn with; the rest becomes one plain run.
const MAX_RUNS: usize = 64;

/// The background of a run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Back {
    #[default]
    None = 0,
    RemovedWord = 1,
    AddedWord = 2,
    Selected = 3,
}

/// Wide glyphs are narrower or wider than two cells, by script; each kind gets its own run so
/// that the spacing that puts them on the column grid is the same for all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Width {
    Narrow,
    Ideograph,
    Kana,
    Emoji,
}

fn width_kind(grapheme: &str, columns: usize) -> Width {
    if columns < 2 || grapheme.starts_with('\t') {
        return Width::Narrow;
    }
    let first = grapheme.chars().next().unwrap_or_default();
    match first {
        '\u{3000}'..='\u{30ff}' => Width::Kana,
        '\u{2300}'..='\u{2bff}' | '\u{1f000}'..='\u{1faff}' => Width::Emoji,
        _ => Width::Ideograph,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) text: String,
    pub(crate) col: usize,
    pub(crate) cols: usize,
    /// Wide glyphs, whose spacing is set to fill `cols`; 0 for a run that needs none.
    pub(crate) glyphs: usize,
    pub(crate) class: Class,
    pub(crate) back: Back,
}

/// What colours a line. Ranges are bytes of the line, in order.
#[derive(Default)]
pub(crate) struct Paint<'a> {
    pub(crate) spans: &'a [(Range<usize>, Class)],
    pub(crate) words: &'a [Range<u32>],
    pub(crate) word_back: Back,
    pub(crate) selected: Option<Range<usize>>,
    /// Shows `␍` after the last row of the line.
    pub(crate) cr: bool,
}

impl Paint<'_> {
    fn style(&self, at: usize, span: &mut usize, word: &mut usize) -> (Class, Back) {
        while self.spans.get(*span).is_some_and(|s| s.0.end <= at) {
            *span += 1;
        }
        while self.words.get(*word).is_some_and(|w| w.end as usize <= at) {
            *word += 1;
        }
        let selected = self.selected.as_ref().is_some_and(|s| s.contains(&at));
        let changed = self
            .words
            .get(*word)
            .is_some_and(|w| w.start as usize <= at);
        let back = match (selected, changed) {
            (true, _) => Back::Selected,
            (false, true) => self.word_back,
            _ => Back::None,
        };
        // on a word or selection background the text is ink
        let class = match self.spans.get(*span) {
            Some(s) if back == Back::None && s.0.start <= at => s.1,
            _ => Class::Plain,
        };
        (class, back)
    }
}

struct Builder {
    runs: Vec<Run>,
    kind: Width,
}

impl Builder {
    fn push(&mut self, grapheme: &str, col: usize, cols: usize, style: (Class, Back), kind: Width) {
        let full = self.runs.len() == MAX_RUNS;
        let same = self
            .runs
            .last()
            .is_some_and(|r| (r.class, r.back) == style && self.kind == kind);
        if !same && !full {
            self.runs.push(Run {
                text: String::new(),
                col,
                cols: 0,
                glyphs: 0,
                class: style.0,
                back: style.1,
            });
            self.kind = kind;
        }
        let Some(run) = self.runs.last_mut() else {
            return;
        };
        if full && !same {
            (run.class, run.back) = (Class::Plain, Back::None);
        }
        match grapheme.chars().next() {
            Some('\t') => run.text.extend(std::iter::repeat_n(' ', cols)),
            Some(c) if is_hidden(c) => run.text.push('·'),
            _ => run.text.push_str(grapheme),
        }
        run.cols += cols;
        run.glyphs += usize::from(kind != Width::Narrow);
    }
}

pub(crate) fn runs(line: &str, segment: Segment, columns: usize, paint: &Paint<'_>) -> Vec<Run> {
    let mut built = Builder {
        runs: Vec::new(),
        kind: Width::Narrow,
    };
    let (mut col, mut span, mut word) = (0, 0, 0);
    for (offset, grapheme) in line[segment.start..segment.end].grapheme_indices(true) {
        let width = width_at(grapheme, col, columns);
        let style = paint.style(segment.start + offset, &mut span, &mut word);
        built.push(grapheme, col, width, style, width_kind(grapheme, width));
        col += width;
    }
    // a selection that runs on past the line shows as one cell after it
    if segment.end == line.len() {
        if paint.cr {
            built.push("␍", col, 1, (Class::Punct, Back::None), Width::Narrow);
            col += 1;
        }
        let beyond = paint
            .selected
            .as_ref()
            .is_some_and(|s| s.contains(&line.len()));
        if beyond && col < columns {
            built.push(" ", col, 1, (Class::Plain, Back::Selected), Width::Narrow);
        }
    }
    built.runs
}

#[cfg(test)]
mod tests;
