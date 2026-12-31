//! Which words of two paired lines differ.

use std::ops::Range;

use similar::{Algorithm, DiffTag, capture_diff_slices};
use unicode_segmentation::UnicodeSegmentation;

use super::{Options, Whitespace};

/// Lines longer than this, in characters, get no word highlight.
const MAX_CHARS: usize = 2000;
/// Lines with less in common than this get no word highlight.
const MIN_COMMON_PERCENT: usize = 30;

/// The differing parts of a left and a right line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WordDiff {
    pub left: Vec<Range<usize>>,
    pub right: Vec<Range<usize>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Word,
    Space,
    /// A word of its own.
    Single,
}

fn class(grapheme: &str) -> Class {
    match grapheme.chars().next() {
        Some(' ' | '\t') => Class::Space,
        Some(first) if is_cjk(first) => Class::Single,
        Some(first) if first.is_alphanumeric() || first == '_' => Class::Word,
        _ => Class::Single,
    }
}

fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{3040}'..='\u{30FF}' // kana
        | '\u{3100}'..='\u{312F}' // bopomofo
        | '\u{3400}'..='\u{4DBF}'
        | '\u{4E00}'..='\u{9FFF}'
        | '\u{AC00}'..='\u{D7AF}' // hangul syllables
        | '\u{F900}'..='\u{FAFF}'
        | '\u{FF66}'..='\u{FF9F}' // half-width kana
        | '\u{20000}'..='\u{3FFFF}')
}

/// Words with their place in `line`. Combining marks stay with their letter.
fn words(line: &str) -> Vec<(Range<usize>, Class)> {
    let mut words: Vec<(Range<usize>, Class)> = Vec::new();
    for (at, grapheme) in line.grapheme_indices(true) {
        let class = class(grapheme);
        match words.last_mut() {
            Some((range, last)) if *last == class && class != Class::Single => {
                range.end = at + grapheme.len();
            }
            _ => words.push((at..at + grapheme.len(), class)),
        }
    }
    words
}

/// The words that take part in the comparison, with their keys.
fn keys(line: &str, options: Options) -> (Vec<Range<usize>>, Vec<String>) {
    let mut words = words(line);
    let trailing = |word: &(Range<usize>, Class)| word.1 == Class::Space;
    match options.whitespace {
        Whitespace::Keep => {}
        Whitespace::Trailing if words.last().is_some_and(trailing) => drop(words.pop()),
        Whitespace::Trailing => {}
        Whitespace::All => words.retain(|word| word.1 != Class::Space),
    }
    words
        .into_iter()
        .map(|(range, _)| {
            let word = &line[range.clone()];
            let key = if options.ignore_case {
                word.to_lowercase()
            } else {
                word.to_owned()
            };
            (range, key)
        })
        .unzip()
}

/// `None` when a line is too long or the two have too little in common.
pub(super) fn diff(left: &str, right: &str, options: Options) -> Option<WordDiff> {
    if [left, right]
        .iter()
        .any(|line| line.chars().nth(MAX_CHARS).is_some())
    {
        return None;
    }
    let (ranges_left, keys_left) = keys(left, options);
    let (ranges_right, keys_right) = keys(right, options);
    let chars = |line: &str, ranges: &[Range<usize>]| -> usize {
        ranges.iter().map(|r| line[r.clone()].chars().count()).sum()
    };
    let total = chars(left, &ranges_left) + chars(right, &ranges_right);
    let mut common = 0;
    let mut result = WordDiff::default();
    for op in capture_diff_slices(Algorithm::Myers, &keys_left, &keys_right) {
        let (old, new) = (op.old_range(), op.new_range());
        if op.tag() == DiffTag::Equal {
            common += chars(left, &ranges_left[old]) + chars(right, &ranges_right[new]);
        } else {
            join(&mut result.left, &ranges_left[old]);
            join(&mut result.right, &ranges_right[new]);
        }
    }
    (common * 100 >= total * MIN_COMMON_PERCENT).then_some(result)
}

/// Appends `words`, merging those that touch.
fn join(ranges: &mut Vec<Range<usize>>, words: &[Range<usize>]) {
    for word in words {
        match ranges.last_mut() {
            Some(last) if last.end == word.start => last.end = word.end,
            _ => ranges.push(word.clone()),
        }
    }
}
