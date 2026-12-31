//! The inline subset of one line: which bytes are Markdown marks, and the line as text that
//! Slint's `StyledText` shows exactly that way.
//!
//! Slint parses with `pulldown-cmark`, so the same parser decides here what a mark is. Whatever is
//! not in the subset is escaped, and the result is parsed again to prove that it shows the line.

use std::ops::Range;

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};

mod emit;
#[cfg(test)]
mod tests;

/// Put before a line while it is analysed, so that nothing is read as a block.
const PREFIX: &str = "a ";
/// Slint's interpolation placeholder; it rejects a string that holds one.
const PLACEHOLDER: char = '\u{e541}';
const SCHEMES: [&str; 3] = ["http://", "https://", "mailto:"];

/// The byte belongs to a mark that is not shown.
const HIDDEN: u8 = 1;
/// The byte is code, a link, HTML or an image: no bare link starts there.
const NO_BARE_LINK: u8 = 2;
/// A backslash here does not escape anything.
const NO_ESCAPE: u8 = 4;
const BARE_LINK: u8 = 8;
const CODE: u8 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Emphasis,
    Strong,
    Strikethrough,
    Code,
    Link,
}

/// A formatted part of a line: its two marks, as ranges of the line.
pub(super) struct Span {
    pub kind: Kind,
    pub open: Range<usize>,
    pub close: Range<usize>,
    /// Destination of a link.
    pub url: String,
}

impl Span {
    /// Whether the marks are hidden. A link with a scheme that is not allowed is shown as typed.
    fn shown(&self) -> bool {
        self.kind != Kind::Link || is_allowed(&self.url)
    }
}

pub(super) struct Analysis {
    /// Every span, including links that are shown as typed.
    pub spans: Vec<Span>,
    /// Bare links.
    bare: Vec<Range<usize>>,
    flags: Vec<u8>,
}

fn is_allowed(url: &str) -> bool {
    SCHEMES.iter().any(|scheme| {
        let scheme = scheme.trim_end_matches('/');
        url.get(..scheme.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(scheme))
    })
}

fn parser(text: &str) -> Parser<'_> {
    Parser::new_ext(text, Options::ENABLE_STRIKETHROUGH)
}

fn mark(flags: &mut [u8], range: Range<usize>, flag: u8) {
    for byte in &mut flags[range] {
        *byte |= flag;
    }
}

/// `line` must hold no line break.
pub(super) fn analyze(line: &str) -> Analysis {
    let mut analysis = Analysis {
        spans: Vec::new(),
        bare: Vec::new(),
        flags: vec![0; line.len()],
    };
    if line.contains(['\r', '\n']) {
        return analysis;
    }
    read_events(line, &mut analysis);
    find_bare_links(line, &mut analysis);
    hide_marks(line, &mut analysis);
    analysis
}

fn read_events(line: &str, analysis: &mut Analysis) {
    let source = format!("{PREFIX}{line}");
    let shift = PREFIX.len();
    let flags = &mut analysis.flags;
    // The open link: its range, type, destination and the end of its text so far.
    let mut link: Option<(Range<usize>, LinkType, String, usize)> = None;
    let mut image: Option<Range<usize>> = None;
    for (event, range) in parser(&source).into_offset_iter() {
        let range = range.start.saturating_sub(shift)..range.end.saturating_sub(shift);
        if let Some(outer) = &image {
            if matches!(event, Event::End(_)) && range == *outer {
                image = None;
            }
            continue;
        }
        if let Some((outer, _, _, text_end)) = &mut link
            && range != *outer
        {
            *text_end = (*text_end).max(range.end);
        }
        match event {
            Event::Start(Tag::Image { .. }) => {
                mark(flags, range.clone(), NO_BARE_LINK | NO_ESCAPE);
                image = Some(range);
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => {
                let text_start = range.start + 1;
                link = Some((range, link_type, dest_url.into_string(), text_start));
            }
            Event::End(pulldown_cmark::TagEnd::Link) => {
                if let Some((outer, link_type, url, text_end)) = link.take() {
                    mark(flags, outer.clone(), NO_BARE_LINK);
                    if link_type == LinkType::Inline && line[text_end..].starts_with(']') {
                        mark(flags, text_end..outer.end, NO_ESCAPE);
                        analysis.spans.push(Span {
                            kind: Kind::Link,
                            open: outer.start..outer.start + 1,
                            close: text_end..outer.end,
                            url,
                        });
                    } else {
                        // An autolink in angle brackets: the address itself becomes a bare link.
                        for byte in &mut flags[outer] {
                            *byte &= !NO_BARE_LINK;
                        }
                    }
                }
            }
            Event::Start(Tag::Emphasis) => push_span(&mut analysis.spans, Kind::Emphasis, range, 1),
            Event::Start(Tag::Strong) => push_span(&mut analysis.spans, Kind::Strong, range, 2),
            // A single tilde is not in the subset.
            Event::Start(Tag::Strikethrough) if line[range.clone()].starts_with("~~") => {
                push_span(&mut analysis.spans, Kind::Strikethrough, range, 2);
            }
            Event::Code(_) => {
                let code = &line[range.clone()];
                let ticks = code.len() - code.trim_start_matches('`').len();
                mark(flags, range.clone(), NO_BARE_LINK | NO_ESCAPE);
                mark(flags, range.start + ticks..range.end - ticks, CODE);
                push_span(&mut analysis.spans, Kind::Code, range, ticks);
            }
            Event::InlineHtml(_) | Event::Html(_) => mark(flags, range, NO_BARE_LINK | NO_ESCAPE),
            _ => {}
        }
    }
}

fn push_span(spans: &mut Vec<Span>, kind: Kind, range: Range<usize>, width: usize) {
    spans.push(Span {
        kind,
        open: range.start..range.start + width,
        close: range.end - width..range.end,
        url: String::new(),
    });
}

fn find_bare_links(line: &str, analysis: &mut Analysis) {
    let bytes = line.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let scheme = SCHEMES.iter().find(|s| {
            bytes[at..]
                .get(..s.len())
                .is_some_and(|b| b.eq_ignore_ascii_case(s.as_bytes()))
        });
        let free = analysis.flags[at] & NO_BARE_LINK == 0;
        let boundary = at == 0 || !bytes[at - 1].is_ascii_alphanumeric();
        let Some(scheme) = scheme.filter(|_| free && boundary) else {
            at += 1;
            continue;
        };
        let end = bare_link_end(line, at, &analysis.flags);
        if end > at + scheme.len() {
            mark(&mut analysis.flags, at..end, BARE_LINK);
            analysis.bare.push(at..end);
        }
        at = end.max(at + 1);
    }
}

/// Stops at white space, angle brackets and backticks, then drops trailing punctuation.
fn bare_link_end(line: &str, start: usize, flags: &[u8]) -> usize {
    let length = line[start..]
        .char_indices()
        .find(|&(i, c)| {
            c.is_whitespace()
                || c.is_control()
                || matches!(c, '<' | '>' | '`')
                || flags[start + i] & NO_BARE_LINK != 0
        })
        .map_or(line.len() - start, |(i, _)| i);
    let url = &line[start..start + length];
    let count = |c: char| url.matches(c).count();
    let mut extra_round = count(')').saturating_sub(count('('));
    let mut extra_square = count(']').saturating_sub(count('['));
    let mut end = url.len();
    while let Some(last) = url[..end].chars().next_back() {
        let drop = match last {
            '.' | ',' | ':' | ';' | '!' | '?' | '\'' | '"' | '*' | '_' | '~' | '\\' => true,
            ')' if extra_round > 0 => {
                extra_round -= 1;
                true
            }
            ']' if extra_square > 0 => {
                extra_square -= 1;
                true
            }
            _ => false,
        };
        if !drop {
            break;
        }
        end -= last.len_utf8();
    }
    start + end
}

fn hide_marks(line: &str, analysis: &mut Analysis) {
    let flags = &mut analysis.flags;
    // A mark inside a bare link is part of the address.
    analysis.spans.retain(|span| {
        let mut bytes = flags[span.open.clone()]
            .iter()
            .chain(&flags[span.close.clone()]);
        !bytes.any(|f| f & BARE_LINK != 0)
    });
    for span in analysis.spans.iter().filter(|s| s.shown()) {
        mark(flags, span.open.clone(), HIDDEN);
        mark(flags, span.close.clone(), HIDDEN);
    }
    let bytes = line.as_bytes();
    let mut at = 0;
    while at + 1 < bytes.len() {
        let escapes = bytes[at] == b'\\'
            && bytes[at + 1].is_ascii_punctuation()
            && flags[at] & (NO_ESCAPE | HIDDEN) == 0;
        if escapes {
            flags[at] |= HIDDEN;
            at += 1;
        }
        at += 1;
    }
}

impl Analysis {
    /// Whether `range` shows anything but white space.
    pub(super) fn has_text(&self, line: &str, range: Range<usize>) -> bool {
        !self.visible(line, range).trim().is_empty()
    }

    /// The characters of `range` that are shown.
    fn visible(&self, line: &str, range: Range<usize>) -> String {
        line[range.clone()]
            .char_indices()
            .filter(|(i, _)| self.flags[range.start + i] & HIDDEN == 0)
            .map(|(_, c)| c)
            .collect()
    }
}

/// The line without its marks.
pub(super) fn plain(line: &str) -> String {
    analyze(line).visible(line, 0..line.len())
}

/// The links of a line that can be opened, in the order they appear: the text shown and the
/// destination.
pub fn links(line_content: &str) -> Vec<(String, String)> {
    let analysis = analyze(line_content);
    let marked = analysis
        .spans
        .iter()
        .filter(|s| s.kind == Kind::Link && s.shown())
        .map(|s| {
            let text = analysis.visible(line_content, s.open.end..s.close.start);
            (s.open.start, text, s.url.clone())
        });
    let bare = analysis.bare.iter().map(|range| {
        let url = line_content[range.clone()].to_owned();
        (range.start, url.clone(), url)
    });
    let mut all: Vec<_> = marked.chain(bare).collect();
    all.sort_by_key(|link| link.0);
    all.into_iter().map(|(_, text, url)| (text, url)).collect()
}

/// The line as Markdown for Slint's `StyledText`: the supported marks stay, everything else is
/// escaped and links are kept only for `http`, `https` and `mailto`. `None` if the line cannot be
/// written that way: draw it as plain text.
pub fn styled(line_content: &str) -> Option<String> {
    if line_content.contains(['\r', '\n', PLACEHOLDER]) {
        return None;
    }
    emit::markdown(line_content, &analyze(line_content))
}
