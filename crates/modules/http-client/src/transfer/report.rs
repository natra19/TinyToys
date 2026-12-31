//! What the report view says, and the same as text. Every word that came from a file is one
//! line without control or bidirectional characters.

use tt_http::import::{Bundle, Item};

use super::write::{Counts, Written};
use crate::trust::text;

/// Names listed before `and N more`.
const LISTED: usize = 6;

pub(crate) const NO_SCRIPTS: &str = "TinyToys never runs scripts.";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) title: String,
    pub(crate) summary: String,
    pub(crate) notes: Vec<String>,
    /// `Where` and what was not brought over.
    pub(crate) rows: Vec<(String, String)>,
    pub(crate) more: usize,
    pub(crate) scripts: bool,
}

fn counted(count: usize, one: &str) -> Option<String> {
    match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {one}s")),
    }
}

/// `a, b and c`.
fn listed(mut items: Vec<String>) -> String {
    let last = items.pop().unwrap_or_default();
    if items.is_empty() {
        last
    } else {
        format!("{} and {last}", items.join(", "))
    }
}

/// The first few names and `and N more`.
pub(crate) fn capped(mut names: Vec<String>) -> String {
    let more = names.len().saturating_sub(LISTED);
    names.truncate(LISTED);
    if more > 0 {
        names.push(format!("{more} more"));
    }
    listed(names)
}

fn summary(counts: Counts, name: &str) -> String {
    let parts: Vec<String> = [
        counted(counts.requests, "request"),
        counted(counts.folders, "folder"),
        counted(counts.environments, "environment"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() {
        return format!("The variables are now in {}.", text::name(name));
    }
    let total = counts.requests + counts.folders + counts.environments;
    let verb = if total == 1 { "is" } else { "are" };
    format!("{} {verb} now in {}.", listed(parts), text::name(name))
}

fn folder_secrets<'a>(items: &'a [Item], names: &mut Vec<&'a str>) {
    for item in items {
        if let Item::Folder(folder) = item {
            names.extend(folder.secrets.iter().map(|s| s.name.as_str()));
            folder_secrets(&folder.items, names);
        }
    }
}

/// Names only, never values. Sign-in values are stored under keys that mean nothing.
fn moved_secrets(bundle: &Bundle) -> Option<String> {
    let mut names: Vec<&str> = bundle.secrets.iter().map(|s| s.name.as_str()).collect();
    folder_secrets(&bundle.items, &mut names);
    for environment in &bundle.environments {
        names.extend(environment.secrets.iter().map(|s| s.name.as_str()));
    }
    let mut names: Vec<String> = names.into_iter().map(text::name).collect();
    names.sort();
    names.dedup();
    let more = names.len().saturating_sub(LISTED);
    names.truncate(LISTED);
    if more > 0 {
        names.push(format!("{more} more"));
    }
    names.extend(counted(bundle.auth_secrets.len(), "sign-in value"));
    (!names.is_empty()).then(|| {
        format!(
            "Stored as secrets on this PC, not in the files: {}.",
            listed(names)
        )
    })
}

pub(crate) fn shown(bundle: &Bundle, written: &Written) -> Shown {
    let report = &bundle.report;
    let mut notes = written.notes.clone();
    notes.extend(moved_secrets(bundle));
    Shown {
        title: report.title(),
        summary: summary(written.counts, &written.name),
        notes,
        rows: report
            .left_out
            .iter()
            .map(|entry| (text::shown(&entry.at, 120), text::shown(&entry.what, 200)))
            .collect(),
        more: report.more,
        scripts: report.scripts,
    }
}

impl Shown {
    /// For `Save report` and `Copy report`.
    pub(crate) fn to_text(&self) -> String {
        let mut out = format!("{}\n{}\n", self.title, self.summary);
        for note in &self.notes {
            out.push_str(note);
            out.push('\n');
        }
        if !self.rows.is_empty() {
            out.push_str("\nWhere\tNot brought over\n");
        }
        for (at, what) in &self.rows {
            out.push_str(&format!("{at}\t{what}\n"));
        }
        if self.more > 0 {
            out.push_str(&format!("…\t{} more\n", self.more));
        }
        if self.scripts {
            out.push_str(&format!("\n{NO_SCRIPTS}\n"));
        }
        out
    }
}
