//! Bold, italic, strikethrough, code and link: wrap the selection or remove the marks.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use super::{Change, Format, Outcome, change, finish};
use crate::notes::block::{Line, parse_line, raw_lines};
use crate::notes::inline::{Analysis, Kind, Span, analyze};

/// The part of one line that a mark applies to, with that line's analysis. Offsets are relative
/// to the line content, which starts at `base`.
struct Segment<'a> {
    content: &'a str,
    base: usize,
    range: Range<usize>,
    analysis: Analysis,
}

fn style(format: Format) -> (Kind, &'static str) {
    match format {
        Format::Bold => (Kind::Strong, "**"),
        Format::Italic => (Kind::Emphasis, "*"),
        Format::Strikethrough => (Kind::Strikethrough, "~~"),
        _ => (Kind::Code, "`"),
    }
}

/// The lines that `start..end` touches, with the selected part of each content, trimmed.
fn segments(text: &str, start: usize, end: usize) -> Vec<Segment<'_>> {
    raw_lines(text)
        .skip_while(|r| r.end < start)
        .take_while(|r| r.start <= end)
        .filter_map(|range| {
            let Line { content, .. } = parse_line(text, range);
            let from = start.max(content.start);
            let to = end.min(content.end);
            let selected = text.get(from..to)?;
            let from = from + selected.len() - selected.trim_start().len();
            let length = selected.trim().len();
            (length > 0).then(|| {
                let line = &text[content.clone()];
                Segment {
                    content: line,
                    base: content.start,
                    range: from - content.start..from - content.start + length,
                    analysis: analyze(line),
                }
            })
        })
        .collect()
}

/// The word around a caret that has letters or digits on both sides.
fn word_at(text: &str, at: usize) -> Option<Range<usize>> {
    let is_word = |g: &str| g.chars().next().is_some_and(char::is_alphanumeric);
    let before: usize = text[..at]
        .graphemes(true)
        .rev()
        .take_while(|g| is_word(g))
        .map(str::len)
        .sum();
    let after: usize = text[at..]
        .graphemes(true)
        .take_while(|g| is_word(g))
        .map(str::len)
        .sum();
    (before > 0 && after > 0).then_some(at - before..at + after)
}

fn run_before(text: &str, mark: char) -> usize {
    text.len() - text.trim_end_matches(mark).len()
}

fn run_after(text: &str, mark: char) -> usize {
    text.len() - text.trim_start_matches(mark).len()
}

/// Length of the mark of `kind` found right before and after `range`, parsed or not.
fn literal_marks(text: &str, range: &Range<usize>, kind: Kind) -> Option<usize> {
    let marks: &[char] = match kind {
        Kind::Strong | Kind::Emphasis => &['*', '_'],
        Kind::Strikethrough => &['~'],
        _ => &['`'],
    };
    marks.iter().find_map(|&mark| {
        let left = run_before(&text[..range.start], mark);
        let right = run_after(&text[range.end..], mark);
        match kind {
            Kind::Strong | Kind::Strikethrough => (left.min(right) >= 2).then_some(2),
            Kind::Emphasis => (left % 2 == 1 && right % 2 == 1).then_some(1),
            _ => (left > 0 && left == right).then_some(left),
        }
    })
}

pub(super) fn toggle(text: &str, selection: (usize, usize), format: Format) -> Outcome {
    let (kind, mark) = style(format);
    let (mut start, mut end) = (selection.0.min(selection.1), selection.0.max(selection.1));
    if start == end {
        match word_at(text, start) {
            Some(word) => (start, end) = (word.start, word.end),
            None => return empty_pair(text, start, kind, mark),
        }
    }
    let segments = segments(text, start, end);
    let covering = |s: &Segment| {
        s.analysis
            .spans
            .iter()
            .enumerate()
            .filter(|(_, p)| p.kind == kind)
            .filter(|(_, p)| p.open.start <= s.range.start && s.range.end <= p.close.end)
            .max_by_key(|(_, p)| p.open.start)
            .map(|(i, _)| i)
    };
    let formatted =
        |s: &Segment| covering(s).is_some() || literal_marks(s.content, &s.range, kind).is_some();
    let remove = segments.iter().all(&formatted);
    let mut changes = Vec::new();
    for segment in &segments {
        let base = segment.base;
        if !remove {
            if !formatted(segment) {
                wrap(segment, kind, mark, &mut changes);
            }
        } else if let Some(i) = covering(segment) {
            unwrap(segment, &segment.analysis.spans[i], &mut changes);
        } else if let Some(width) = literal_marks(segment.content, &segment.range, kind) {
            changes.push(change(base + segment.range.start - width, width, ""));
            changes.push(change(base + segment.range.end, width, ""));
        }
    }
    finish(text, changes, selection)
}

/// No word at the caret: remove an empty pair around it, or insert one.
fn empty_pair(text: &str, at: usize, kind: Kind, mark: &str) -> Outcome {
    if let Some(width) = literal_marks(text, &(at..at), kind) {
        let changes = vec![change(at - width, 2 * width, "")];
        return finish(text, changes, (at, at));
    }
    let mut out = String::with_capacity(text.len() + 2 * mark.len());
    out.push_str(&text[..at]);
    out.push_str(mark);
    out.push_str(mark);
    out.push_str(&text[at..]);
    Outcome {
        text: out,
        selection: (at + mark.len(), at + mark.len()),
    }
}

/// Removes the format from a segment inside `span`, keeping it on the rest of the span.
fn unwrap(segment: &Segment, span: &Span, changes: &mut Vec<Change>) {
    let Segment {
        content,
        base,
        range,
        analysis,
    } = segment;
    // The selection may reach into the marks of the span.
    let inside = |at: usize| at.clamp(span.open.end, span.close.start);
    let left = &content[span.open.end..inside(range.start)];
    let left_end = span.open.end + left.trim_end().len();
    let right = &content[inside(range.end)..span.close.start];
    let right_start = span.close.start - right.trim_start().len();
    // Marks of other formats and spaces alone are nothing to keep formatted.
    let split_left = analysis.has_text(content, span.open.end..left_end);
    let split_right = analysis.has_text(content, right_start..span.close.start);
    let original = &content[span.open.clone()];
    // An underscore does not work inside a word, so a split span uses asterisks.
    let used = if split_left || split_right {
        original.replace('_', "*")
    } else {
        original.to_owned()
    };
    let rewrite = |r: &Range<usize>, keep: bool| {
        let text = if keep { used.as_str() } else { "" };
        change(base + r.start, r.len(), text)
    };
    if !split_left || used != original {
        changes.push(rewrite(&span.open, split_left));
    }
    if split_left {
        changes.push(change(base + left_end, 0, used.clone()));
    }
    if split_right {
        changes.push(change(base + right_start, 0, used.clone()));
    }
    if !split_right || used != original {
        changes.push(rewrite(&span.close, split_right));
    }
}

/// Wraps a segment, taking in the spans of the same format that it overlaps or touches.
fn wrap(segment: &Segment, kind: Kind, mark: &str, changes: &mut Vec<Change>) {
    let Segment {
        content,
        base,
        range,
        ..
    } = segment;
    let blank = |from: usize, to: usize| content.get(from..to).is_none_or(|s| s.trim().is_empty());
    let (mut start, mut end) = (range.start, range.end);
    let mut spans: Vec<&Span> = segment
        .analysis
        .spans
        .iter()
        .filter(|s| s.kind == kind)
        .collect();
    spans.sort_by_key(|s| s.open.start);
    let mut taken = vec![false; spans.len()];
    // Forwards takes in what follows, backwards what precedes.
    for i in (0..spans.len()).chain((0..spans.len()).rev()) {
        let span = spans[i];
        if !taken[i] && blank(end, span.open.start) && blank(span.close.end, start) {
            start = start.min(span.open.start);
            end = end.max(span.close.end);
            taken[i] = true;
        }
    }
    let absorbed = spans.iter().zip(&taken).filter(|(_, taken)| **taken);
    let mut marks: Vec<&Range<usize>> = absorbed.flat_map(|(s, _)| [&s.open, &s.close]).collect();
    marks.sort_by_key(|r| r.start);
    // The text without those marks, to choose a fence for.
    let mut inside = String::with_capacity(end - start);
    let mut done = start;
    for r in &marks {
        inside.push_str(&content[done..r.start.max(done)]);
        done = r.end.max(done);
    }
    inside.push_str(&content[done..end]);
    let (open, close) = if kind == Kind::Code {
        code_fence(&inside)
    } else {
        (mark.to_owned(), mark.to_owned())
    };
    changes.push(change(base + start, 0, open));
    changes.extend(marks.iter().map(|r| change(base + r.start, r.len(), "")));
    changes.push(change(base + end, 0, close));
}

/// Backticks long enough to hold `code`.
fn code_fence(code: &str) -> (String, String) {
    let longest = code.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let ticks = "`".repeat(longest + 1);
    let open_pad = if code.starts_with('`') { " " } else { "" };
    let close_pad = if code.ends_with('`') { " " } else { "" };
    let pad = if open_pad.is_empty() && close_pad.is_empty() {
        ""
    } else {
        " "
    };
    (format!("{ticks}{pad}"), format!("{pad}{ticks}"))
}

/// Unwraps the link around the selection, or makes one from it.
pub(super) fn link(text: &str, selection: (usize, usize)) -> Outcome {
    let (mut start, mut end) = (selection.0.min(selection.1), selection.0.max(selection.1));
    let around = raw_lines(text)
        .find(|r| r.end >= start)
        .map(|r| parse_line(text, r).content);
    if let Some(content) = around.filter(|c| c.start <= start && end <= c.end) {
        let line = &text[content.clone()];
        let (from, to) = (start - content.start, end - content.start);
        let found = analyze(line)
            .spans
            .into_iter()
            .filter(|s| s.kind == Kind::Link)
            .find(|s| s.open.start <= from && to <= s.close.end && from < s.close.end);
        if let Some(span) = found {
            // Without link text the address stays.
            let kept = if span.open.end == span.close.start {
                span.url.as_str()
            } else {
                ""
            };
            let changes = vec![
                change(content.start + span.open.start, span.open.len(), kept),
                change(content.start + span.close.start, span.close.len(), ""),
            ];
            return finish(text, changes, selection);
        }
    }
    if start == end
        && let Some(word) = word_at(text, start)
    {
        (start, end) = (word.start, word.end);
    }
    let range = match segments(text, start, end).first() {
        Some(s) if start != end => s.base + s.range.start..s.base + s.range.end,
        _ => start..start,
    };
    let chosen = &text[range.clone()];
    let is_url = ["http://", "https://", "mailto:"]
        .iter()
        .any(|s| chosen.starts_with(s))
        && !chosen.contains(char::is_whitespace);
    let (new, caret) = if is_url {
        (format!("[]({chosen})"), 1)
    } else if chosen.is_empty() {
        ("[]()".to_owned(), 1)
    } else {
        (format!("[{chosen}]()"), chosen.len() + 3)
    };
    let mut out = String::with_capacity(text.len() + 4);
    out.push_str(&text[..range.start]);
    out.push_str(&new);
    out.push_str(&text[range.end..]);
    Outcome {
        text: out,
        selection: (range.start + caret, range.start + caret),
    }
}
