//! The grouped list of one opening, its filtered view and the selection moves in it.

use std::collections::HashMap;

use crate::fold::fold;

use super::listing::{Snapshot, app_identity, app_name, listed, short_title};

#[cfg(test)]
pub(crate) mod tests;

/// One tab inside a window. `Debug` prints only lengths and flags, never `title`.
#[derive(Clone, PartialEq, Eq)]
pub struct WindowTab {
    pub title: String,
    pub active: bool,
}

impl std::fmt::Debug for WindowTab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowTab")
            .field("title_len", &self.title.len())
            .field("active", &self.active)
            .finish()
    }
}

/// Known tabs of one window in strip order. `Debug` prints only counts/flags, never titles.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct WindowTabs {
    pub items: Vec<WindowTab>,
    /// True when the strip was cut short (show `"n+"`).
    pub truncated: bool,
}

impl WindowTabs {
    /// Badge text shown at the right of a window row once tabs are known (`None` for < 2).
    #[must_use]
    pub fn badge(&self) -> Option<String> {
        let count = self.items.len();
        if count < 2 {
            return None;
        }
        Some(if self.truncated {
            format!("{count}+")
        } else {
            count.to_string()
        })
    }
}

impl std::fmt::Debug for WindowTabs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowTabs")
            .field("count", &self.items.len())
            .field("truncated", &self.truncated)
            .finish()
    }
}

/// Indices of tabs in `tabs` matching `query` (ignoring case and diacritics), or all indices
/// when `query` is empty.
#[must_use]
pub fn matching_tabs(tabs: &WindowTabs, query: &str) -> Vec<usize> {
    if tabs.items.len() < 2 {
        return Vec::new();
    }
    if query.is_empty() {
        return (0..tabs.items.len()).collect();
    }
    let needle = fold(query);
    tabs.items
        .iter()
        .enumerate()
        .filter(|(_, tab)| fold(&tab.title).contains(&needle))
        .map(|(idx, _)| idx)
        .collect()
}

/// Number of quiet app hues used by the Columns layout.
const HUES: u64 = 9;

/// A stable hue index (`0..9`) for an app identity (FNV-1a so it stays fixed across builds).
pub fn app_hue(identity: &str) -> u8 {
    let hash = identity.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    (hash % HUES) as u8
}

/// One listed window.
#[derive(Clone, PartialEq, Eq)]
pub struct Window {
    /// The window to activate and to preview.
    pub id: isize,
    pub pid: u32,
    /// Full title: tooltip, accessible name and filter.
    pub title: String,
    /// Title shown in the row.
    pub label: String,
    pub minimized: bool,
    pub elevated: bool,
    pub hung: bool,
    pub on_screen: bool,
    pub monitor: isize,
}

impl std::fmt::Debug for Window {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Window").finish_non_exhaustive()
    }
}

/// One app's group of windows.
#[derive(Clone, PartialEq, Eq)]
pub struct App {
    pub identity: String,
    pub name: String,
    /// Stable hue index (`0..9`) for per-column tinting in the Columns layout.
    pub hue: u8,
    pub windows: Vec<Window>,
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The identity and name may hold a path.
        f.debug_struct("App")
            .field("windows", &self.windows.len())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowList {
    pub apps: Vec<App>,
    /// Ids in stacking order, foreground first: what "previous window" counts in.
    order: Vec<isize>,
    foreground_listed: bool,
}

impl WindowList {
    pub fn build(snapshot: &Snapshot, excluded: &[isize]) -> Self {
        let mut list = Self::default();
        for entry in listed(snapshot, excluded) {
            let root = &snapshot.windows[entry.root];
            let target = &snapshot.windows[entry.target];
            let identity = app_identity(root);
            let column = match list.apps.iter().position(|a| a.identity == identity) {
                Some(column) => column,
                None => {
                    list.apps.push(App {
                        hue: app_hue(&identity),
                        name: app_name(root),
                        identity,
                        windows: Vec::new(),
                    });
                    list.apps.len() - 1
                }
            };
            let app = &mut list.apps[column];
            let title = if target.title.is_empty() {
                &root.title
            } else {
                &target.title
            };
            app.windows.push(Window {
                id: target.window,
                pid: target.pid,
                label: short_title(title, &app.name).to_owned(),
                title: title.clone(),
                minimized: root.minimized,
                elevated: target.elevated,
                hung: root.hung || target.hung,
                on_screen: target.on_screen,
                monitor: target.monitor,
            });
            list.foreground_listed |= entry.is_foreground;
            list.order.push(target.window);
        }
        list
    }

    /// Takes the names and elevation marks of a later, slower reading. Windows, their order
    /// and their columns stay as they are.
    pub fn enrich(&mut self, snapshot: &Snapshot) {
        let by_id = |id| snapshot.windows.iter().find(|w| w.window == id);
        for app in &mut self.apps {
            let first = app.windows.first().and_then(|w| by_id(w.id));
            if let Some(raw) = first.filter(|raw| app_identity(raw) == app.identity) {
                app.name = app_name(raw);
            }
            for window in &mut app.windows {
                if let Some(raw) = by_id(window.id).filter(|raw| raw.pid == window.pid) {
                    window.elevated = raw.elevated;
                    window.label = short_title(&window.title, &app.name).to_owned();
                }
            }
        }
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn window(&self, id: isize) -> Option<(&App, &Window)> {
        self.apps
            .iter()
            .find_map(|app| app.windows.iter().find(|w| w.id == id).map(|w| (app, w)))
    }

    /// The second window in stacking order; the first when the foreground window is not
    /// listed or there is only one.
    pub fn previous(&self) -> Option<isize> {
        let second = usize::from(self.foreground_listed);
        self.order.get(second).or(self.order.first()).copied()
    }

    pub fn remove(&mut self, id: isize) {
        if self.order.first() == Some(&id) {
            self.foreground_listed = false;
        }
        self.order.retain(|&other| other != id);
        for app in &mut self.apps {
            app.windows.retain(|w| w.id != id);
        }
        self.apps.retain(|app| !app.windows.is_empty());
    }

    /// The windows whose full title or app name holds `query`, ignoring case and diacritics.
    pub fn view(&self, query: &str) -> View {
        self.view_with_tabs(query, &HashMap::new())
    }

    /// Like [`view`](Self::view), also keeping windows that have at least one already-known
    /// tab whose title matches `query`.
    pub fn view_with_tabs(&self, query: &str, tabs: &HashMap<isize, WindowTabs>) -> View {
        let needle = fold(query);
        let columns = self.apps.iter().enumerate().filter_map(|(index, app)| {
            let by_app = fold(&app.name).contains(&needle);
            let windows: Vec<isize> = app
                .windows
                .iter()
                .filter(|w| {
                    by_app
                        || fold(&w.title).contains(&needle)
                        || (!needle.is_empty()
                            && tabs.get(&w.id).is_some_and(|wt| {
                                wt.items.len() >= 2
                                    && wt.items.iter().any(|t| fold(&t.title).contains(&needle))
                            }))
                })
                .map(|w| w.id)
                .collect();
            (!windows.is_empty()).then_some(Column {
                app: index,
                windows,
            })
        });
        View {
            columns: columns.collect(),
        }
    }
}

/// A column of the filtered list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    /// Index into `WindowList::apps`.
    pub app: usize,
    pub windows: Vec<isize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub columns: Vec<Column>,
}

impl View {
    /// The flat list: column by column in the order shown.
    pub fn flat(&self) -> Vec<isize> {
        self.columns
            .iter()
            .flat_map(|c| c.windows.iter().copied())
            .collect()
    }

    /// Column and row of a window.
    pub fn position(&self, id: isize) -> Option<(usize, usize)> {
        self.columns.iter().enumerate().find_map(|(c, column)| {
            let row = column.windows.iter().position(|&w| w == id)?;
            Some((c, row))
        })
    }

    /// Next or previous in the flat list, wrapping.
    pub fn step(&self, id: isize, back: bool) -> Option<isize> {
        let flat = self.flat();
        let at = flat.iter().position(|&w| w == id)?;
        let by = if back { flat.len() - 1 } else { 1 };
        flat.get((at + by) % flat.len()).copied()
    }

    /// The neighbouring app, in the same row where it has one. Stops at the ends.
    pub fn column_step(&self, id: isize, back: bool) -> Option<isize> {
        let (column, row) = self.position(id)?;
        let next = if back {
            column.saturating_sub(1)
        } else {
            (column + 1).min(self.columns.len() - 1)
        };
        let windows = &self.columns[next].windows;
        windows.get(row.min(windows.len() - 1)).copied()
    }

    /// Up or down inside the app, wrapping.
    pub fn row_step(&self, id: isize, up: bool) -> Option<isize> {
        let (column, row) = self.position(id)?;
        let windows = &self.columns[column].windows;
        let by = if up { windows.len() - 1 } else { 1 };
        windows.get((row + by) % windows.len()).copied()
    }

    /// The window with digit `1..=9` in the flat list.
    pub fn digit(&self, digit: u8) -> Option<isize> {
        let at = usize::from(digit).checked_sub(1)?;
        self.flat().get(at).copied().filter(|_| digit <= 9)
    }
}
