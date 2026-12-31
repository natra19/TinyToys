//! Proposing folder names and picking default folder hues.

use crate::fold::fold;

use super::Color;

#[cfg(test)]
mod tests;

/// Maximum characters for an automatic `"A & B"` folder name.
pub const MAX_COMBINED_NAME: usize = 26;

/// Order in which new folders pick their first unused hue.
pub const FOLDER_COLOR_ORDER: [Color; 9] = [
    Color::Lilac,
    Color::Teal,
    Color::Blue,
    Color::Green,
    Color::Sand,
    Color::Rose,
    Color::Olive,
    Color::Plum,
    Color::Neutral,
];

/// Proposes `"<first> & <second>"` (target-first order) when at most 26 characters and unique
/// among `existing`; otherwise returns the first free `"Group 1"`, `"Group 2"`, etc.
pub fn propose_folder_name(first: &str, second: &str, existing: &[&str]) -> String {
    let is_taken = |name: &str| {
        let folded = fold(name);
        existing.iter().any(|other| fold(other) == folded)
    };
    let (a, b) = (first.trim(), second.trim());
    if !a.is_empty() && !b.is_empty() {
        let combined = format!("{a} & {b}");
        if combined.chars().count() <= MAX_COMBINED_NAME && !is_taken(&combined) {
            return combined;
        }
    }
    next_numbered_name(existing)
}

/// First free `"Group 1"`, `"Group 2"`, ...
pub fn next_numbered_name(existing: &[&str]) -> String {
    for n in 1usize.. {
        let candidate = format!("Group {n}");
        let folded = fold(&candidate);
        if existing.iter().all(|other| fold(other) != folded) {
            return candidate;
        }
    }
    "Group".to_owned()
}

/// Picks the first unused hue from [`FOLDER_COLOR_ORDER`], or rotates by `folder_count` when
/// every hue is already in use.
pub fn next_folder_color(used: &[Color], folder_count: usize) -> Color {
    FOLDER_COLOR_ORDER
        .iter()
        .copied()
        .find(|color| !used.contains(color))
        .unwrap_or(FOLDER_COLOR_ORDER[folder_count % FOLDER_COLOR_ORDER.len()])
}
