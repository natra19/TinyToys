//! All apps directory, alphabetical letter index, and unified search across Pinned + All apps.

use std::collections::{HashMap, HashSet};

use crate::fold::fold;

use super::model::comparable_path;
use super::{Board, BoardSlot, ItemRef, Target};

#[cfg(test)]
mod tests;

/// Raw installed app entry supplied by the shell enumerator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledApp {
    pub name: String,
    pub app_id: String,
    pub exe_path: Option<String>,
}

/// One deduplicated, sorted entry in the All apps directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectoryApp {
    pub name: String,
    pub app_id: String,
    pub exe_path: Option<String>,
    /// Shown only when two unrelated apps share the same display name and a useful distinction
    /// is available.
    pub detail: Option<String>,
    pub bucket: char,
}

/// One entry in the alphabetical jump strip (`#`, `A`..`Z`, plus any non-Latin initials).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LetterBucket {
    pub letter: char,
    pub enabled: bool,
    /// Index of the first app in this bucket, or `None` when disabled.
    pub first_app: Option<usize>,
}

/// Sorted All apps directory and its letter index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Directory {
    pub apps: Vec<DirectoryApp>,
    pub letters: Vec<LetterBucket>,
}

/// Bucket character for an app's display name: folded ASCII `A..=Z`, uppercase non-Latin letter,
/// or `'#'` for digits and symbols.
pub fn letter_bucket(name: &str) -> char {
    let Some(first) = name.trim().chars().next() else {
        return '#';
    };
    let folded = fold(&first.to_string());
    if let Some(ch) = folded.chars().next() {
        if ch.is_ascii_alphabetic() {
            return ch.to_ascii_uppercase();
        }
        if ch.is_alphabetic() {
            return ch.to_uppercase().next().unwrap_or('#');
        }
    }
    '#'
}

/// Deduplicates, sorts (case and accent folded), disambiguates duplicate names, and builds the
/// letter index for installed apps.
pub fn build_directory(raw: &[InstalledApp]) -> Directory {
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_exes: HashSet<String> = HashSet::new();
    let mut unique: Vec<&InstalledApp> = Vec::new();
    for app in raw {
        let id_key = app.app_id.to_lowercase();
        if !seen_ids.insert(id_key) {
            continue;
        }
        if let Some(exe) = app.exe_path.as_deref().and_then(canonical_exe)
            && !seen_exes.insert(exe)
        {
            continue;
        }
        unique.push(app);
    }

    unique.sort_by(|a, b| {
        let fa = fold(&a.name);
        let fb = fold(&b.name);
        let ba = letter_bucket(&a.name);
        let bb = letter_bucket(&b.name);
        bucket_rank(ba)
            .cmp(&bucket_rank(bb))
            .then_with(|| fa.cmp(&fb))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.app_id.cmp(&b.app_id))
    });

    // Count duplicate display names so we only add a subtle detail when needed.
    let mut name_counts: HashMap<String, usize> = HashMap::new();
    for app in &unique {
        *name_counts.entry(fold(&app.name)).or_default() += 1;
    }

    let apps: Vec<DirectoryApp> = unique
        .into_iter()
        .map(|app| {
            let dup = name_counts.get(&fold(&app.name)).copied().unwrap_or(0) > 1;
            let detail = dup.then(|| disambiguator(app)).flatten();
            DirectoryApp {
                name: app.name.clone(),
                app_id: app.app_id.clone(),
                exe_path: app.exe_path.clone(),
                detail,
                bucket: letter_bucket(&app.name),
            }
        })
        .collect();

    let letters = build_letters(&apps);
    Directory { apps, letters }
}

fn bucket_rank(bucket: char) -> (u8, char) {
    if bucket == '#' {
        (0, '#')
    } else if bucket.is_ascii_uppercase() {
        (1, bucket)
    } else {
        (2, bucket)
    }
}

fn build_letters(apps: &[DirectoryApp]) -> Vec<LetterBucket> {
    let mut first_by: HashMap<char, usize> = HashMap::new();
    let mut extra_letters: Vec<char> = Vec::new();
    for (i, app) in apps.iter().enumerate() {
        first_by.entry(app.bucket).or_insert(i);
        if app.bucket != '#'
            && !app.bucket.is_ascii_uppercase()
            && !extra_letters.contains(&app.bucket)
        {
            extra_letters.push(app.bucket);
        }
    }
    let mut letters = Vec::new();
    if let Some(&first) = first_by.get(&'#') {
        letters.push(LetterBucket {
            letter: '#',
            enabled: true,
            first_app: Some(first),
        });
    }
    for letter in 'A'..='Z' {
        let first_app = first_by.get(&letter).copied();
        letters.push(LetterBucket {
            letter,
            enabled: first_app.is_some(),
            first_app,
        });
    }
    for letter in extra_letters {
        let first_app = first_by.get(&letter).copied();
        letters.push(LetterBucket {
            letter,
            enabled: first_app.is_some(),
            first_app,
        });
    }
    letters
}

fn disambiguator(app: &InstalledApp) -> Option<String> {
    if let Some(exe) = app.exe_path.as_deref() {
        let normalized = exe.replace('/', "\\");
        let parts: Vec<&str> = normalized.split('\\').filter(|p| !p.is_empty()).collect();
        if parts.len() >= 2 {
            let folder = parts[parts.len() - 2];
            if !folder.eq_ignore_ascii_case("bin") && !folder.eq_ignore_ascii_case("system32") {
                return Some(folder.to_owned());
            }
        }
    }
    app.app_id
        .split('_')
        .next()
        .filter(|prefix| !prefix.is_empty() && !prefix.contains('\\') && *prefix != app.name)
        .map(str::to_owned)
}

fn canonical_exe(path: &str) -> Option<String> {
    const IGNORED: [&str; 8] = [
        "java",
        "javaw",
        "python",
        "pythonw",
        "rundll32",
        "mmc",
        "applicationframehost",
        "update",
    ];
    let path = comparable_path(path);
    let file = path.rsplit('\\').next()?;
    let stem = file.strip_suffix(".exe").unwrap_or(file);
    (!IGNORED.contains(&stem)).then_some(path)
}

/// One pinned match from unified search, carrying its folder name when it lives in a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedMatch {
    pub at: ItemRef,
    /// `Some(folder_name)` when this pin lives inside a folder; `None` for a loose pin.
    pub folder_name: Option<String>,
}

/// Unified search results: pinned items in board order first, then unpinned installed apps in
/// alphabetical order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchResults {
    pub pinned: Vec<PinnedMatch>,
    /// Indices into `directory.apps` for unpinned matches.
    pub apps: Vec<usize>,
}

/// Searches both pinned items (loose pins and folder members, in board order) and unpinned
/// installed apps (in alphabetical order), ignoring case and diacritics.
///
/// Pinned items match by their display name OR (for renamed app pins) by the installed app's
/// original name. Unpinned installed apps already pinned anywhere on the board are excluded.
pub fn search_all(board: &Board, directory: &Directory, query: &str) -> SearchResults {
    let query = fold(query.trim());
    if query.is_empty() {
        return SearchResults::default();
    }

    // Lookup installed app names by lowercase app_id so renamed pins still match original name.
    let installed_names: HashMap<String, String> = directory
        .apps
        .iter()
        .map(|app| (app.app_id.to_lowercase(), fold(&app.name)))
        .collect();

    let mut pinned_app_ids: HashSet<String> = HashSet::new();
    let mut pinned_exes: HashSet<String> = HashSet::new();
    let mut pinned = Vec::new();

    // Traverse in visual board order (loose pins and folders interleaved via `slots`).
    for slot in board.slots() {
        match slot {
            BoardSlot::Pin(at) => {
                if let Some(item) = board
                    .groups
                    .get(at.group)
                    .and_then(|g| g.items.get(at.item))
                {
                    record_pinned_target(&item.target, &mut pinned_app_ids, &mut pinned_exes);
                    if item_matches(item, &query, &installed_names) {
                        pinned.push(PinnedMatch {
                            at,
                            folder_name: None,
                        });
                    }
                }
            }
            BoardSlot::Folder(g) => {
                if let Some(group) = board.groups.get(g) {
                    for (i, item) in group.items.iter().enumerate() {
                        record_pinned_target(&item.target, &mut pinned_app_ids, &mut pinned_exes);
                        if item_matches(item, &query, &installed_names) {
                            pinned.push(PinnedMatch {
                                at: ItemRef::new(g, i),
                                folder_name: Some(group.name.clone()),
                            });
                        }
                    }
                }
            }
        }
    }

    let apps: Vec<usize> = directory
        .apps
        .iter()
        .enumerate()
        .filter(|(_, app)| {
            let already_pinned = pinned_app_ids.contains(&app.app_id.to_lowercase())
                || app
                    .exe_path
                    .as_deref()
                    .and_then(canonical_exe)
                    .is_some_and(|exe| pinned_exes.contains(&exe));
            !already_pinned && fold(&app.name).contains(&query)
        })
        .map(|(i, _)| i)
        .collect();

    SearchResults { pinned, apps }
}

fn record_pinned_target(
    target: &Target,
    app_ids: &mut HashSet<String>,
    exes: &mut HashSet<String>,
) {
    match target {
        Target::App(id) => {
            app_ids.insert(id.to_lowercase());
        }
        Target::File(path) => {
            if let Some(exe) = canonical_exe(path) {
                exes.insert(exe);
            }
        }
        Target::Action(_) | Target::Folder(_) => {}
    }
}

fn item_matches(
    item: &super::Item,
    folded_query: &str,
    installed_names: &HashMap<String, String>,
) -> bool {
    if fold(item.display_name()).contains(folded_query) {
        return true;
    }
    if let Target::App(id) = &item.target
        && let Some(orig) = installed_names.get(&id.to_lowercase())
        && orig.contains(folded_query)
    {
        return true;
    }
    false
}
