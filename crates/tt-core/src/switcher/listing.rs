//! Which of the top-level windows are listed, and how an app is told apart and named.

use std::collections::HashMap;
use std::path::PathBuf;

#[cfg(test)]
mod tests;

const CORE_WINDOW_CLASS: &str = "Windows.UI.Core.CoreWindow";
/// Owner chains are short; the bound only guards against a cycle.
const MAX_OWNERS: usize = 16;
const SEPARATORS: [&str; 3] = [" - ", " \u{2013} ", " \u{2014} "];

/// What was read about one top-level window. Holds titles and paths: never log it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct RawWindow {
    pub window: isize,
    pub pid: u32,
    pub title: String,
    pub class: String,
    /// The direct owner, 0 when unowned.
    pub owner: isize,
    /// `GetLastActivePopup`; the window itself or 0 when it has none.
    pub last_active_popup: isize,
    pub visible: bool,
    pub cloaked: bool,
    pub tool_window: bool,
    pub app_window: bool,
    pub no_activate: bool,
    pub topmost: bool,
    /// Has the `ITaskList_Deleted` property.
    pub task_list_deleted: bool,
    pub minimized: bool,
    /// False when the window lies entirely outside every monitor.
    pub on_screen: bool,
    /// The monitor handle, 0 when on none.
    pub monitor: isize,
    pub elevated: bool,
    pub hung: bool,
    /// AppUserModelID set on the window.
    pub window_app_id: Option<String>,
    /// AppUserModelID of the process (of the hosted app for a Store app).
    pub process_app_id: Option<String>,
    pub exe: Option<PathBuf>,
    /// File description of the exe.
    pub description: Option<String>,
    /// AppsFolder display name of the AppUserModelID.
    pub display_name: Option<String>,
}

impl std::fmt::Debug for RawWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawWindow").finish_non_exhaustive()
    }
}

/// All top-level windows in stacking order (top first) and the one in the foreground.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub windows: Vec<RawWindow>,
    pub foreground: isize,
}

/// A window of the list before grouping: indexes into the snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listed {
    /// The window the listing rules were checked on.
    pub root: usize,
    /// The window to show and activate: the last active visible popup, or `root`.
    pub target: usize,
    pub is_foreground: bool,
}

fn shown(w: &RawWindow) -> bool {
    w.visible && !w.cloaked && w.class != CORE_WINDOW_CLASS && !w.task_list_deleted
}

fn candidate(w: &RawWindow) -> bool {
    let unowned_or_app = w.owner == 0 || w.app_window;
    let taskbar = w.app_window || !(w.tool_window || w.no_activate);
    shown(w) && unowned_or_app && taskbar
}

fn root_owner(snapshot: &Snapshot, index: &HashMap<isize, usize>, window: isize) -> isize {
    let mut current = window;
    for _ in 0..MAX_OWNERS {
        match index.get(&current).map(|&i| snapshot.windows[i].owner) {
            Some(owner) if owner != 0 => current = owner,
            _ => break,
        }
    }
    current
}

/// The listed windows in the order shown: the foreground one first, other topmost windows
/// after the normal ones, otherwise the stacking order. `excluded` are our own popups.
pub fn listed(snapshot: &Snapshot, excluded: &[isize]) -> Vec<Listed> {
    let windows = &snapshot.windows;
    let index: HashMap<isize, usize> = windows
        .iter()
        .enumerate()
        .map(|(i, w)| (w.window, i))
        .collect();
    let front = snapshot.foreground;
    let front_root = root_owner(snapshot, &index, front);
    let mut found: Vec<(u8, usize, Listed)> = Vec::new();
    for (root, w) in windows.iter().enumerate() {
        if !candidate(w) || excluded.contains(&w.window) {
            continue;
        }
        let target = index
            .get(&w.last_active_popup)
            .copied()
            .filter(|&i| {
                let popup = &windows[i];
                // A popup with its own taskbar button is listed by itself.
                shown(popup) && !popup.app_window && !excluded.contains(&popup.window)
            })
            .unwrap_or(root);
        if windows[target].title.is_empty() && w.title.is_empty() {
            continue;
        }
        let is_foreground = front != 0
            && (windows[target].window == front || w.window == front || w.window == front_root);
        let rank = match (is_foreground, w.topmost) {
            (true, _) => 0,
            (false, false) => 1,
            (false, true) => 2,
        };
        let entry = Listed {
            root,
            target,
            is_foreground,
        };
        found.push((rank, root.min(target), entry));
    }
    found.sort_by_key(|&(rank, position, _)| (rank, position));
    // Two entries may both belong to the foreground owner group; only one is in front.
    let mut entries: Vec<Listed> = found.into_iter().map(|(_, _, entry)| entry).collect();
    if let Some(exact) = entries
        .iter()
        .position(|e| windows[e.target].window == front)
    {
        entries[..=exact].rotate_right(1);
    }
    entries
}

/// Window AppUserModelID, else the process's, else the exe path.
pub fn app_identity(w: &RawWindow) -> String {
    let id = w.window_app_id.as_ref().or(w.process_app_id.as_ref());
    match (id, &w.exe) {
        (Some(id), _) if !id.is_empty() => format!("id:{}", id.to_lowercase()),
        (_, Some(exe)) => format!("exe:{}", exe.to_string_lossy().to_lowercase()),
        _ => format!("pid:{}", w.pid),
    }
}

/// AppsFolder name, else the file description, else the file name without `.exe`.
pub fn app_name(w: &RawWindow) -> String {
    let stem = w.exe.as_ref().and_then(|exe| exe.file_stem());
    let raw = [w.display_name.as_deref(), w.description.as_deref()]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|name| !name.is_empty())
        .map(str::to_owned)
        .or_else(|| stem.map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "App".to_owned());
    if eq_ignoring_zw(&raw, "Windows Explorer") {
        "File Explorer".to_owned()
    } else {
        raw
    }
}

fn is_zero_width(ch: char) -> bool {
    matches!(ch, '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}')
}

fn strip_zw_and_space_end(s: &str) -> &str {
    s.trim_end_matches(|c: char| c.is_whitespace() || is_zero_width(c))
}

fn clean_lower(s: &str) -> String {
    s.chars()
        .filter(|&c| !is_zero_width(c))
        .collect::<String>()
        .trim()
        .to_lowercase()
}

fn eq_ignoring_zw(a: &str, b: &str) -> bool {
    clean_lower(a) == clean_lower(b)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AppKind {
    Browser(&'static [&'static str]),
    Explorer,
    Other,
}

fn classify_app(app: &str) -> AppKind {
    let lower = clean_lower(app);
    match lower.as_str() {
        "microsoft edge" | "edge" | "msedge" => AppKind::Browser(&["microsoft edge", "edge"]),
        "google chrome" | "chrome" => AppKind::Browser(&["google chrome", "chrome"]),
        "brave" | "brave browser" => AppKind::Browser(&["brave", "brave browser"]),
        "mozilla firefox" | "firefox" => AppKind::Browser(&["mozilla firefox", "firefox"]),
        "opera" => AppKind::Browser(&["opera"]),
        "vivaldi" => AppKind::Browser(&["vivaldi"]),
        "arc" => AppKind::Browser(&["arc"]),
        "file explorer" | "windows explorer" | "explorer" => AppKind::Explorer,
        _ => AppKind::Other,
    }
}

fn matches_app_suffix(tail: &str, app_lower: &str, kind: AppKind) -> bool {
    let tail_clean = clean_lower(tail);
    if tail_clean == app_lower {
        return true;
    }
    match kind {
        AppKind::Browser(aliases) => aliases.iter().any(|&a| tail_clean == a),
        AppKind::Explorer => tail_clean == "file explorer" || tail_clean == "windows explorer",
        AppKind::Other => false,
    }
}

fn is_known_browser_profile(segment: &str) -> bool {
    let clean = clean_lower(segment);
    if matches!(
        clean.as_str(),
        "personal" | "work" | "guest" | "inprivate" | "incognito" | "private browsing"
    ) {
        return true;
    }
    for prefix in ["profile ", "person "] {
        if let Some(rest) = clean.strip_prefix(prefix)
            && !rest.is_empty()
            && rest.bytes().all(|b| b.is_ascii_digit())
        {
            return true;
        }
    }
    false
}

/// Strips a trailing `" and <N> more page(s)"` suffix (English Edge format) if a non-empty
/// title precedes it.
fn strip_more_pages(s: &str) -> Option<&str> {
    let trimmed = strip_zw_and_space_end(s);
    let lower = trimmed.to_ascii_lowercase();
    let before_word = lower
        .strip_suffix(" more pages")
        .or_else(|| lower.strip_suffix(" more page"))?;
    let cut_before_word = before_word.len();
    let before_digits = before_word.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &before_word[before_digits.len()..];
    if digits.is_empty() || digits.bytes().all(|b| b == b'0') {
        return None;
    }
    let before_and = before_digits
        .strip_suffix(" and ")
        .or_else(|| before_digits.strip_suffix(" and\u{200b} "))
        .or_else(|| before_digits.strip_suffix("\u{200b} and "))?;
    let cut = before_and.len().min(cut_before_word);
    let result = strip_zw_and_space_end(&trimmed[..cut]);
    (!result.is_empty()).then_some(result)
}

/// Splits `s` at its rightmost separator (`" - "`, `" – "`, `" — "`) with a non-empty left side.
fn rsplit_separator(s: &str) -> Option<(&str, &str)> {
    SEPARATORS
        .iter()
        .filter_map(|sep| {
            let at = s.rfind(sep)?;
            (at > 0).then_some((at, sep.len()))
        })
        .max_by_key(|&(at, _)| at)
        .map(|(at, len)| (&s[..at], &s[at + len..]))
}

/// The title without a trailing separator and app name; the column names the app already.
///
/// For known browsers, also strips a certain browser profile segment and Edge's English
/// `"and N more pages"` suffix (handling zero-width spaces such as `Microsoft\u{200b} Edge`),
/// without guessing on arbitrary title text. For File Explorer / Windows Explorer, also
/// strips `- File Explorer`.
pub fn short_title<'a>(title: &'a str, app: &str) -> &'a str {
    let app_lower = clean_lower(app);
    let kind = classify_app(app);

    let stripped = SEPARATORS
        .iter()
        .flat_map(|separator| {
            title
                .match_indices(separator)
                .map(move |(at, _)| (at, at + separator.len()))
        })
        .find(|&(at, rest)| at > 0 && matches_app_suffix(&title[rest..], &app_lower, kind))
        .map(|(at, _)| strip_zw_and_space_end(&title[..at]));

    let Some(mut rest) = stripped else {
        return title;
    };

    if matches!(kind, AppKind::Browser(_)) {
        // Strip a certain profile segment before the browser name: either a known browser
        // profile name ("Personal", "Work", "Profile 1", "InPrivate", ...) or any profile
        // segment directly following Edge's "and N more pages".
        if let Some((before_profile, profile)) = rsplit_separator(rest) {
            if let Some(without_pages) = strip_more_pages(before_profile) {
                return without_pages;
            }
            if is_known_browser_profile(profile) {
                rest = strip_zw_and_space_end(before_profile);
            }
        }
        if let Some(without_pages) = strip_more_pages(rest) {
            return without_pages;
        }
    }

    rest
}
