//! "Copy as text": Markdown from the rows marked as copied, one `## Section` each, as the
//! pages show them. The text holds device names: never log it.

use tt_core::perf::system::{Section, SectionId};

use super::overview::{self, TileContent};
use super::state::SystemState;
use super::view::{Group, VENDOR_DISK, groups, is_hidden, vendor_disk_blocked};

/// The notice after copying.
pub const COPIED: &str = "System info copied";
const MISSING: &str = "Not available";

/// Every section that is shown.
pub fn all(state: &SystemState) -> String {
    let blocks: Vec<String> = SectionId::ALL
        .into_iter()
        .filter_map(|id| section(state, id))
        .collect();
    blocks.join("\n\n")
}

/// The overview page as it reads.
pub fn overview(state: &SystemState) -> String {
    let overview = overview::overview(state);
    let mut lines = vec![
        format!("## {}", overview::TITLE),
        format!("- PC: {}", plain(&overview.title)),
        format!("- Windows: {}", plain(&overview.subtitle)),
    ];
    for tile in overview.tiles {
        let text = match tile.content {
            TileContent::Facts { lines, details, .. } => {
                let all: Vec<String> = lines.iter().chain(&details).map(|l| plain(l)).collect();
                all.join("; ")
            }
            TileContent::State(_) => MISSING.to_owned(),
        };
        lines.push(format!("- {}: {text}", tile.title));
    }
    lines.join("\n")
}

/// One section; `None` for a hidden one. A section that is loading or failed has no values.
pub fn section(state: &SystemState, id: SectionId) -> Option<String> {
    match state.get(id).data() {
        Some(section) if is_hidden(section) => None,
        Some(section) => Some(block(section)),
        None => Some(format!("## {}\n- {MISSING}", id.title())),
    }
}

fn block(section: &Section) -> String {
    let mut lines = vec![format!("## {}", section.id().title())];
    for group in groups(section) {
        for line in group_lines(&group) {
            // several devices may share one driver
            if group.title.is_some() || !lines.contains(&line) {
                lines.push(line);
            }
        }
    }
    if vendor_disk_blocked(section) {
        lines.push(format!("- {VENDOR_DISK}"));
    }
    lines.join("\n")
}

fn group_lines(group: &Group) -> Vec<String> {
    let prefix = group
        .title
        .as_ref()
        .map_or_else(String::new, |title| format!("{title} "));
    let mut lines: Vec<String> = group
        .rows
        .iter()
        .filter(|row| row.copied)
        .map(|row| format!("- {prefix}{}: {}", row.label, plain(&row.value)))
        .collect();
    if let Some(missing) = group.missing_line(true) {
        lines.push(format!("- {prefix}{missing}"));
    }
    if let Some((note, true)) = &group.note {
        lines.push(format!("- {note}"));
    }
    lines
}

/// Characters that reorder the text around them.
fn reorders(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// One line of literal text: line breaks and control characters become spaces, bidirectional
/// controls are dropped and Markdown's inline syntax and entities are escaped.
fn plain(value: &str) -> String {
    let words: Vec<&str> = value
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect();
    let line = words.join(" ").replace(reorders, "");
    let mut escaped = String::with_capacity(line.len());
    let mut before = None;
    let mut rest = line.chars().peekable();
    while let Some(c) = rest.next() {
        let in_word = c == '_'
            && before.is_some_and(char::is_alphanumeric)
            && rest.peek().is_some_and(|next| next.is_alphanumeric());
        if matches!(
            c,
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '~' | '|' | '&'
        ) && !in_word
        {
            escaped.push('\\');
        }
        escaped.push(c);
        before = Some(c);
    }
    escaped
}

#[cfg(test)]
mod tests;
