//! Writes an analysed line as Markdown and proves that it parses back to the same thing.

use std::fmt::Write;

use pulldown_cmark::{Event, Tag, TagEnd};

use super::{Analysis, CODE, HIDDEN, Kind, Span, parser};

/// A formatted part of the shown text.
type Style = (Kind, usize, usize, String);

/// `StyledText` loses the address of a link that holds formatting, so that formatting is left
/// out. One flag per span.
fn formatting_in_links(analysis: &Analysis) -> Vec<bool> {
    // In order of position: links do not overlap each other.
    let links: Vec<&Span> = analysis
        .spans
        .iter()
        .filter(|s| s.kind == Kind::Link && s.shown())
        .collect();
    let inside = |span: &Span| {
        let before = links.partition_point(|l| l.open.end <= span.open.start);
        before > 0 && span.close.end <= links[before - 1].close.start
    };
    analysis
        .spans
        .iter()
        .map(|s| {
            let formatting = matches!(s.kind, Kind::Emphasis | Kind::Strong | Kind::Strikethrough);
            formatting && inside(s)
        })
        .collect()
}

pub(super) fn markdown(line: &str, analysis: &Analysis) -> Option<String> {
    let out = write_out(line, analysis);
    let shown = analysis.visible(line, 0..line.len());
    let mut expected = expected_styles(line, analysis);
    let (text, mut styles) = read_back(&out)?;
    expected.sort();
    styles.sort();
    (text == shown && styles == expected).then_some(out)
}

fn write_out(line: &str, analysis: &Analysis) -> String {
    // Text to put before the byte at an offset, and the ranges it replaces.
    let mut inserts: Vec<(usize, usize, String)> = Vec::new();
    for span in analysis.spans.iter().filter(|s| s.shown()) {
        match span.kind {
            Kind::Link => {
                let close = format!("]({})", destination(&span.url));
                inserts.push((span.close.start, span.close.end, close));
            }
            Kind::Code => {
                // The parser strips one space from each side; give it one to strip.
                let code = &line[span.open.end..span.close.start];
                if code.starts_with(' ') && code.ends_with(' ') && !code.trim().is_empty() {
                    inserts.push((span.open.end, span.open.end, " ".to_owned()));
                    inserts.push((span.close.start, span.close.start, " ".to_owned()));
                }
            }
            _ => {}
        }
    }
    for range in &analysis.bare {
        let url = analysis.visible(line, range.clone());
        inserts.push((range.start, range.start, "[".to_owned()));
        inserts.push((range.end, range.end, format!("]({})", destination(&url))));
    }
    // Stable: a link closed at an offset stays before one opened there.
    inserts.sort_by_key(|(start, end, _)| (*start, *end));

    let mut dropped = vec![false; line.len()];
    let in_links = formatting_in_links(analysis);
    for (span, _) in analysis.spans.iter().zip(&in_links).filter(|(_, x)| **x) {
        for range in [&span.open, &span.close] {
            dropped[range.clone()].fill(true);
        }
    }
    let leading = line.len() - line.trim_start_matches([' ', '\t']).len();
    let trailing = line.trim_end_matches([' ', '\t']).len();
    let mut out = String::with_capacity(line.len() * 2);
    let mut inserts = inserts.into_iter().peekable();
    let mut skip_to = 0;
    for (at, c) in line.char_indices() {
        while let Some((start, end, text)) = inserts.next_if(|i| i.0 <= at) {
            out.push_str(&text);
            skip_to = skip_to.max(end.max(start));
        }
        if at < skip_to {
            continue;
        }
        let flags = analysis.flags[at];
        // The backslash of an escape: the character after it is escaped below.
        if dropped[at] || (c == '\\' && flags & HIDDEN != 0) {
            continue;
        }
        if flags & (HIDDEN | CODE) != 0 {
            out.push(c);
        } else if (c == ' ' || c == '\t') && (at < leading || at >= trailing) {
            // The parser would drop white space at the ends of a line.
            let _ = write!(out, "&#{};", u32::from(c));
        } else {
            if c.is_ascii_punctuation() {
                out.push('\\');
            }
            out.push(c);
        }
    }
    out.extend(inserts.map(|(_, _, text)| text));
    out
}

fn destination(url: &str) -> String {
    let mut out = String::from("<");
    for c in url.chars() {
        if matches!(c, '<' | '>' | '\\' | '&') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('>');
    out
}

fn expected_styles(line: &str, analysis: &Analysis) -> Vec<Style> {
    let mut hidden_before = Vec::with_capacity(line.len() + 1);
    let mut hidden = 0;
    for flags in &analysis.flags {
        hidden_before.push(hidden);
        hidden += usize::from(flags & HIDDEN != 0);
    }
    hidden_before.push(hidden);
    let shown = |at: usize| at - hidden_before[at];
    let in_links = formatting_in_links(analysis);
    let spans = analysis.spans.iter().zip(in_links);
    let spans = spans.filter_map(|(s, left_out)| (s.shown() && !left_out).then_some(s));
    let spans = spans.map(|s| {
        let url = s.url.clone();
        (s.kind, shown(s.open.end), shown(s.close.start), url)
    });
    let bare = analysis.bare.iter().map(|r| {
        let url = analysis.visible(line, r.clone());
        (Kind::Link, shown(r.start), shown(r.end), url)
    });
    spans.chain(bare).collect()
}

/// What `StyledText` would show. `None` for anything outside the subset.
fn read_back(out: &str) -> Option<(String, Vec<Style>)> {
    let mut text = String::new();
    let mut styles = Vec::new();
    let mut open: Vec<(Kind, usize, String)> = Vec::new();
    let mut paragraphs = 0;
    for event in parser(out) {
        match event {
            Event::Start(Tag::Paragraph) => paragraphs += 1,
            Event::End(TagEnd::Paragraph) => {}
            Event::Start(Tag::Emphasis) => open.push((Kind::Emphasis, text.len(), String::new())),
            Event::Start(Tag::Strong) => open.push((Kind::Strong, text.len(), String::new())),
            Event::Start(Tag::Strikethrough) => {
                open.push((Kind::Strikethrough, text.len(), String::new()));
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                open.push((Kind::Link, text.len(), dest_url.into_string()));
            }
            Event::End(
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link,
            ) => {
                let (kind, start, url) = open.pop()?;
                styles.push((kind, start, text.len(), url));
            }
            Event::Text(t) => text.push_str(&t),
            Event::Code(t) => {
                let start = text.len();
                text.push_str(&t);
                styles.push((Kind::Code, start, text.len(), String::new()));
            }
            _ => return None,
        }
    }
    (paragraphs <= 1).then_some((text, styles))
}
