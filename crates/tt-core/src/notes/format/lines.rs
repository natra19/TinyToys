//! Heading and the three lists: toggle the markers of the selected lines.

use super::{Format, Outcome, change, finish};
use crate::notes::block::{Block, Line, parse_line, raw_lines};

fn is_kind(block: &Block, format: Format) -> bool {
    matches!(
        (block, format),
        (Block::Heading, Format::Heading)
            | (Block::Bullet { .. }, Format::Bulleted)
            | (Block::Numbered { .. }, Format::Numbered)
            | (Block::Check { .. }, Format::Checklist)
    )
}

/// The lines of the selection. A selection that ends at the start of a line leaves that line out,
/// and blank lines are skipped unless there is nothing else.
fn selected(text: &str, start: usize, end: usize) -> Vec<Line> {
    let mut lines: Vec<Line> = raw_lines(text)
        .skip_while(|r| r.end < start)
        .take_while(|r| r.start < end || r.start <= start)
        .map(|r| parse_line(text, r))
        .collect();
    if lines.iter().any(|l| l.block != Block::Blank) {
        lines.retain(|l| l.block != Block::Blank);
    }
    lines
}

pub(super) fn toggle(text: &str, selection: (usize, usize), format: Format) -> Outcome {
    let (start, end) = (selection.0.min(selection.1), selection.0.max(selection.1));
    let lines = selected(text, start, end);
    let remove = lines.iter().all(|l| is_kind(&l.block, format));
    // The next number of each indentation depth.
    let mut numbers: Vec<(usize, u32)> = Vec::new();
    let mut changes = Vec::new();
    for line in &lines {
        let whole = &text[line.range.clone()];
        let indent = whole.len() - whole.trim_start_matches([' ', '\t']).len();
        let marker_start = match line.block {
            Block::Blank => line.range.end,
            _ => line.range.start + indent,
        };
        let marker_end = match line.block {
            Block::Blank => line.range.end,
            Block::Paragraph => marker_start,
            _ => line.content.start,
        };
        let marker = match format {
            _ if remove => String::new(),
            Format::Numbered => {
                numbers.retain(|&(depth, _)| depth <= indent);
                let number = match numbers.last_mut() {
                    Some((depth, number)) if *depth == indent => {
                        *number += 1;
                        *number
                    }
                    _ => {
                        numbers.push((indent, 1));
                        1
                    }
                };
                format!("{number}. ")
            }
            _ if is_kind(&line.block, format) => continue,
            Format::Heading => "# ".to_owned(),
            Format::Bulleted => "- ".to_owned(),
            _ => "- [ ] ".to_owned(),
        };
        // A heading is not indented.
        let from = if format == Format::Heading && !remove {
            line.range.start.min(marker_start)
        } else {
            marker_start
        };
        if text[from..marker_end] != marker {
            changes.push(change(from, marker_end - from, marker));
        }
    }
    finish(text, changes, selection)
}
