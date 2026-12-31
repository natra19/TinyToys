//! Recent apps: local Quick Access launch history (app id + UTC seconds only), merging with
//! open windows in Z-order (Option 1), and honest relative time formatting.

use std::collections::{HashMap, HashSet};

use toml::{Table, Value};

use super::directory::InstalledApp;
use super::model::comparable_path;
use super::{OpenWindow, Pinned, matching_windows};

#[cfg(test)]
mod tests;

/// Maximum number of apps shown in the Recent view.
pub const MAX_RECENT: usize = 12;

/// One recorded app launch from Quick Access. Stores ONLY app identity and UTC timestamp —
/// never names, window titles, documents or document paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentLaunch {
    pub app_id: String,
    pub launched_at: u64,
}

/// One merged row shown in the Recent view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentEntry {
    pub app_id: String,
    pub name: String,
    /// True when the app currently has an open window.
    pub running: bool,
    /// Real UTC timestamp if started from Quick Access; `None` for open windows not started
    /// from Quick Access (never invent a time).
    pub launched_at: Option<u64>,
}

/// Parses `quick-access-recent.toml`. Invalid or corrupt entries are silently ignored.
pub fn parse_recent(bytes: &[u8]) -> Vec<RecentLaunch> {
    let Some(text) = std::str::from_utf8(bytes).ok() else {
        return Vec::new();
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Ok(doc) = text.parse::<Table>() else {
        return Vec::new();
    };
    let Some(Value::Array(entries)) = doc.get("entry") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for entry in entries {
        let Some(table) = entry.as_table() else {
            continue;
        };
        let Some(app_id) = table
            .get("app_id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some(ts) = table
            .get("launched_at")
            .and_then(Value::as_integer)
            .and_then(|v| u64::try_from(v).ok())
        else {
            continue;
        };
        if seen.insert(app_id.to_lowercase()) {
            out.push(RecentLaunch {
                app_id: app_id.to_owned(),
                launched_at: ts,
            });
        }
        if out.len() >= MAX_RECENT {
            break;
        }
    }
    out
}

/// Serializes launch history as version 1 TOML containing ONLY `app_id` and `launched_at`.
pub fn to_toml_recent(entries: &[RecentLaunch]) -> Result<String, toml::ser::Error> {
    let mut doc = Table::new();
    doc.insert("version".into(), Value::Integer(1));
    let rows: Vec<Value> = entries
        .iter()
        .take(MAX_RECENT)
        .filter_map(|e| {
            let ts = i64::try_from(e.launched_at).ok()?;
            let mut row = Table::new();
            row.insert("app_id".into(), Value::String(e.app_id.clone()));
            row.insert("launched_at".into(), Value::Integer(ts));
            Some(Value::Table(row))
        })
        .collect();
    if !rows.is_empty() {
        doc.insert("entry".into(), Value::Array(rows));
    }
    toml::to_string(&doc)
}

/// Records a confirmed app launch from Quick Access: deduplicates, moves to front, caps at
/// [`MAX_RECENT`].
pub fn record_launch(entries: &mut Vec<RecentLaunch>, app_id: &str, now_secs: u64) {
    if app_id.is_empty() {
        return;
    }
    let key = app_id.to_lowercase();
    entries.retain(|e| e.app_id.to_lowercase() != key);
    entries.insert(
        0,
        RecentLaunch {
            app_id: app_id.to_owned(),
            launched_at: now_secs,
        },
    );
    entries.truncate(MAX_RECENT);
}

/// Removes one app from the saved launch list. Returns `true` if removed.
pub fn remove_launch(entries: &mut Vec<RecentLaunch>, app_id: &str) -> bool {
    let key = app_id.to_lowercase();
    let before = entries.len();
    entries.retain(|e| e.app_id.to_lowercase() != key);
    entries.len() != before
}

/// Merges open windows (in Windows' Z-order, most recently focused first) with Quick Access's
/// saved launch history (newest first).
///
/// - Only installed apps matched by identity are included.
/// - TinyToys itself (matched by `own_exe` or name `"TinyToys"`) is always excluded.
/// - Each app appears at most once, capped at [`MAX_RECENT`] (12).
/// - Open apps show `running = true` and `launched_at = None` (no invented time) unless also
///   present in `launches`, in which case the real Quick Access launch time is kept; apps from
///   `launches` alone show `running = false` and their real launch time.
pub fn merge_recent(
    open_windows: &[OpenWindow],
    launches: &[RecentLaunch],
    installed: &[InstalledApp],
    own_exe: Option<&str>,
) -> Vec<RecentEntry> {
    let own_exe_norm = own_exe.map(comparable_path);
    let is_self_app = |app: &InstalledApp| {
        if app.name.eq_ignore_ascii_case("tinytoys")
            || app.app_id.to_lowercase().contains("tinytoys")
        {
            return true;
        }
        if let (Some(own), Some(exe)) = (&own_exe_norm, app.exe_path.as_deref()) {
            return comparable_path(exe) == *own;
        }
        false
    };
    let is_self_window = |w: &OpenWindow| {
        if let (Some(own), Some(exe)) = (&own_exe_norm, w.exe_path.as_deref())
            && comparable_path(exe) == *own
        {
            return true;
        }
        w.app_user_model_id
            .as_deref()
            .is_some_and(|id| id.to_lowercase().contains("tinytoys"))
            || w.process_app_user_model_id
                .as_deref()
                .is_some_and(|id| id.to_lowercase().contains("tinytoys"))
    };

    let launch_times: HashMap<String, u64> = launches
        .iter()
        .map(|l| (l.app_id.to_lowercase(), l.launched_at))
        .collect();

    let installed_by_id: HashMap<String, &InstalledApp> = installed
        .iter()
        .filter(|app| !is_self_app(app))
        .map(|app| (app.app_id.to_lowercase(), app))
        .collect();

    let candidates: Vec<(&InstalledApp, Pinned)> = installed
        .iter()
        .filter(|app| !is_self_app(app))
        .map(|app| {
            (
                app,
                Pinned {
                    app_id: Some(app.app_id.clone()),
                    exe_path: app.exe_path.clone(),
                },
            )
        })
        .collect();

    let mut seen: HashSet<String> = HashSet::new();
    let mut result: Vec<RecentEntry> = Vec::new();

    // 1. Open windows in Z-order (most recently used first).
    for window in open_windows {
        if is_self_window(window) {
            continue;
        }
        let slice = std::slice::from_ref(window);
        let matched = candidates
            .iter()
            .find(|(_, pinned)| !matching_windows(pinned, slice).is_empty())
            .map(|(app, _)| *app);
        let Some(app) = matched else {
            continue;
        };
        let key = app.app_id.to_lowercase();
        if !seen.insert(key.clone()) {
            continue;
        }
        result.push(RecentEntry {
            app_id: app.app_id.clone(),
            name: app.name.clone(),
            running: true,
            launched_at: launch_times.get(&key).copied(),
        });
        if result.len() >= MAX_RECENT {
            return result;
        }
    }

    // 2. Apps started from Quick Access (newest first), matched to installed apps.
    for launch in launches {
        let key = launch.app_id.to_lowercase();
        if !seen.insert(key.clone()) {
            continue;
        }
        let Some(app) = installed_by_id.get(&key) else {
            continue;
        };
        result.push(RecentEntry {
            app_id: app.app_id.clone(),
            name: app.name.clone(),
            running: false,
            launched_at: Some(launch.launched_at),
        });
        if result.len() >= MAX_RECENT {
            break;
        }
    }

    result
}

/// Formats a real Quick Access launch timestamp relative to `now_secs`.
/// `short_date` formats older timestamps as a short local date (e.g. `"Dec 28"`).
pub fn format_relative_time(
    launched_at: u64,
    now_secs: u64,
    short_date: impl FnOnce(u64) -> String,
) -> String {
    let elapsed = now_secs.saturating_sub(launched_at);
    if elapsed < 60 {
        return "Just now".to_owned();
    }
    let mins = elapsed / 60;
    if mins < 60 {
        return format!("{mins} min ago");
    }
    let hours = mins / 60;
    if hours < 24 {
        return if hours == 1 {
            "1 hour ago".to_owned()
        } else {
            format!("{hours} hours ago")
        };
    }
    if hours < 48 {
        return "Yesterday".to_owned();
    }
    short_date(launched_at)
}
