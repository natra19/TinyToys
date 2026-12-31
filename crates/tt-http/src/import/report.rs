//! `Where | Not brought over`. Entries name items and kinds of things, never values. The report
//! is also where everything an import makes is charged: one budget for all importers.

use std::collections::HashSet;

/// Entries kept; the rest are only counted.
const MAX_ENTRIES: usize = 1_000;
const MAX_CELL: usize = 200;
/// Bytes of content one import may make, however often the file repeats itself.
const MAX_MADE: usize = 32 * 1024 * 1024;
/// What every row, variable or request costs on top of its text.
const ITEM: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LeftOut {
    pub at: String,
    pub what: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub left_out: Vec<LeftOut>,
    /// Entries above the 1,000 that are listed.
    pub more: usize,
    /// A script was found: show `TinyToys never runs scripts.`
    pub scripts: bool,
    listed: HashSet<LeftOut>,
    /// Bytes of content made so far, and whether that is all there may be.
    made: usize,
    full: bool,
}

/// Characters of a text that are looked at for one cell or name.
const PREFIX: usize = 2_000;

/// One word of a name without what could be a credential of a URL: the user, the query and a
/// fragment with values.
fn without_credentials(word: &str) -> String {
    let start = word.find("://").map_or(0, |at| at + 3);
    let end = word[start..]
        .find(['/', '?', '#'])
        .map_or(word.len(), |at| start + at);
    let mut out = word[..start].to_owned();
    let authority = &word[start..end];
    match authority.rfind('@') {
        // `ann@example.com` is an address; a password or a scheme makes it a URL's user.
        Some(at) if start > 0 || authority[..at].contains(':') => {
            out.push_str(&authority[at + 1..]);
        }
        _ => out.push_str(authority),
    }
    let rest = &word[end..];
    let cut = rest
        .find(['?', '#'])
        .filter(|&at| start > 0 || rest[at..].contains('='));
    out.push_str(&rest[..cut.unwrap_or(rest.len())]);
    out
}

/// A name or a `Where`: one bounded line without credentials of URLs.
pub(crate) fn cell(text: &str) -> String {
    let end = text
        .char_indices()
        .nth(PREFIX)
        .map_or(text.len(), |(at, _)| at);
    let mut prefix = &text[..end];
    // A word cut in the middle may have lost the `@` that shows it holds a password.
    if end < text.len()
        && let Some(space) = prefix.rfind(char::is_whitespace)
    {
        prefix = &prefix[..space];
    } else if end < text.len() && prefix.contains("://") {
        prefix = &prefix[..prefix.find("://").unwrap_or(0)];
    }
    let words: Vec<String> = prefix.split(' ').map(without_credentials).collect();
    words
        .join(" ")
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_CELL)
        .collect()
}

/// A word taken from a file (a type or flag name), cut to what such a word looks like.
pub(super) fn word(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii_alphanumeric() || "-_.$@ ".contains(*c))
        .take(40)
        .collect()
}

impl Report {
    pub(crate) fn add(&mut self, at: &str, what: impl Into<String>) {
        let entry = LeftOut {
            at: cell(at),
            what: what.into(),
        };
        if self.listed.contains(&entry) {
            return;
        }
        if self.left_out.len() < MAX_ENTRIES {
            self.listed.insert(entry.clone());
            self.left_out.push(entry);
        } else {
            self.more += 1;
        }
    }

    /// To be asked before content of `bytes` is copied: `false` once the budget is spent.
    pub(crate) fn charge(&mut self, bytes: usize) -> bool {
        if !self.full {
            self.made = self.made.saturating_add(bytes).saturating_add(ITEM);
            if self.made > MAX_MADE {
                self.full = true;
                self.add(
                    "",
                    "more content than an import may make: the rest is left out",
                );
            }
        }
        !self.full
    }

    pub(crate) fn is_full(&self) -> bool {
        self.full
    }

    pub(crate) fn script(&mut self, at: &str, what: &str) {
        self.scripts = true;
        self.add(at, what);
    }

    pub fn count(&self) -> usize {
        self.left_out.len() + self.more
    }

    pub fn title(&self) -> String {
        match self.count() {
            0 => "Imported".to_owned(),
            1 => "Imported with 1 thing left out".to_owned(),
            n => format!("Imported with {n} things left out"),
        }
    }

    /// For `Save report` and `Copy report`.
    pub fn to_text(&self) -> String {
        let mut out = format!("{}\n", self.title());
        if !self.left_out.is_empty() {
            out.push_str("\nWhere\tNot brought over\n");
        }
        for entry in &self.left_out {
            out.push_str(&format!("{}\t{}\n", entry.at, entry.what));
        }
        if self.more > 0 {
            out.push_str(&format!("…\t{} more\n", self.more));
        }
        if self.scripts {
            out.push_str("\nTinyToys never runs scripts.\n");
        }
        out
    }
}
