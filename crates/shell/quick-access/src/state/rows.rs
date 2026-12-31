//! The lines of All apps, Recent and the search results.

use std::collections::HashSet;

use tt_core::quick_access::{Directory, InstalledApp, text};
use tt_core::quick_access::{
    ItemRef, OpenWindow, Target, format_relative_time, matches_name, merge_recent, search_all,
};
use tt_win::shell_items::ShellTarget;

use super::{DirState, Sel, State, Tab};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Row {
    /// A heading; `true` for a letter of All apps.
    Heading(String, bool),
    /// A pin among the search results, with the folder it lives in.
    Pin { at: ItemRef, folder: Option<String> },
    App {
        app_id: String,
        name: String,
        detail: String,
        time: String,
        pinned: bool,
        running: bool,
    },
}

impl Row {
    pub(crate) fn sel(&self) -> Option<Sel> {
        match self {
            Self::Heading(..) => None,
            Self::Pin { at, .. } => Some(Sel::pin(*at)),
            Self::App { app_id, .. } => Some(Sel::App(app_id.clone())),
        }
    }
}

impl State {
    /// The ids of the apps on the board, in lower case.
    fn pinned_ids(&self) -> HashSet<String> {
        let items = self.board().groups.iter().flat_map(|group| &group.items);
        items
            .filter_map(|item| match &item.target {
                Target::App(id) => Some(id.to_lowercase()),
                _ => None,
            })
            .collect()
    }

    /// Where an app is pinned.
    pub(crate) fn pin_of(&self, app_id: &str) -> Option<ItemRef> {
        let wanted = Target::App(app_id.to_owned());
        self.board()
            .groups
            .iter()
            .enumerate()
            .find_map(|(g, group)| {
                let i = group
                    .items
                    .iter()
                    .position(|item| item.target.same_as(&wanted))?;
                Some(ItemRef::new(g, i))
            })
    }

    pub(crate) fn directory(&self) -> Option<&Directory> {
        match &self.apps {
            DirState::Ready(directory) => Some(directory),
            _ => None,
        }
    }

    /// The name of an installed app, else its pin's, else its id.
    pub(crate) fn app_name(&self, app_id: &str) -> String {
        let found = self.directory().and_then(|d| {
            let app = d
                .apps
                .iter()
                .find(|app| app.app_id.eq_ignore_ascii_case(app_id));
            app.map(|app| app.name.clone())
        });
        found.unwrap_or_else(|| {
            let pin = self.pin_of(app_id).and_then(|at| self.item(at));
            pin.map_or_else(|| app_id.to_owned(), |item| item.display_name().to_owned())
        })
    }

    pub(crate) fn app_exe(&self, app_id: &str) -> Option<String> {
        let apps = &self.directory()?.apps;
        let app = apps
            .iter()
            .find(|app| app.app_id.eq_ignore_ascii_case(app_id))?;
        app.exe_path.clone()
    }

    fn app_running(&self, app_id: &str, exe: Option<&str>) -> bool {
        let target = ShellTarget::App(app_id.to_owned());
        !self.windows.is_empty() && !self.windows_of(&target, exe).is_empty()
    }

    /// Empty on the board of tiles.
    pub(crate) fn rows(&self) -> Vec<Row> {
        if self.filtering() {
            return self.result_rows();
        }
        match self.tab {
            Tab::Pinned => Vec::new(),
            Tab::All => self.all_rows(),
            Tab::Recent => self.recent_rows(),
        }
    }

    fn all_rows(&self) -> Vec<Row> {
        let Some(directory) = self.directory() else {
            return Vec::new();
        };
        let pinned = self.pinned_ids();
        let mut rows = Vec::new();
        let mut letter = None;
        for app in &directory.apps {
            if letter != Some(app.bucket) {
                letter = Some(app.bucket);
                rows.push(Row::Heading(app.bucket.to_string(), true));
            }
            rows.push(Row::App {
                app_id: app.app_id.clone(),
                name: app.name.clone(),
                detail: app.detail.clone().unwrap_or_default(),
                time: String::new(),
                pinned: pinned.contains(&app.app_id.to_lowercase()),
                running: false,
            });
        }
        rows
    }

    pub(crate) fn recent_entries(&self) -> Vec<tt_core::quick_access::RecentEntry> {
        let Some(directory) = self.directory().filter(|_| self.recent_on) else {
            return Vec::new();
        };
        let installed: Vec<InstalledApp> = directory
            .apps
            .iter()
            .map(|app| InstalledApp {
                name: app.name.clone(),
                app_id: app.app_id.clone(),
                exe_path: app.exe_path.clone(),
            })
            .collect();
        let windows: Vec<OpenWindow> = self.windows.iter().map(|w| w.facts.clone()).collect();
        let own = std::env::current_exe().ok();
        let own = own.map(|path| path.to_string_lossy().into_owned());
        merge_recent(&windows, &self.launches, &installed, own.as_deref())
    }

    fn recent_rows(&self) -> Vec<Row> {
        let entries = self.recent_entries();
        if entries.is_empty() {
            return Vec::new();
        }
        let pinned = self.pinned_ids();
        let mut rows = vec![Row::Heading(text::RECENT_HEADING.to_owned(), false)];
        rows.extend(entries.into_iter().map(|entry| {
            let time = entry.launched_at.map_or_else(String::new, |at| {
                format_relative_time(at, self.now, short_date)
            });
            Row::App {
                pinned: pinned.contains(&entry.app_id.to_lowercase()),
                app_id: entry.app_id,
                name: entry.name,
                detail: String::new(),
                time,
                running: entry.running,
            }
        }));
        rows
    }

    fn result_rows(&self) -> Vec<Row> {
        let empty = Directory::default();
        let directory = self.directory().unwrap_or(&empty);
        let found = search_all(self.board(), directory, &self.query);
        let mut rows = Vec::new();
        let mut pins: Vec<Row> = found
            .pinned
            .into_iter()
            .map(|m| Row::Pin {
                at: m.at,
                folder: m.folder_name,
            })
            .collect();
        // an action is also found by what it does
        for (g, group) in self.board().groups.iter().enumerate() {
            for (i, item) in group.items.iter().enumerate() {
                let at = ItemRef::new(g, i);
                let by_action = matches!(item.target, Target::Action(action)
                    if matches_name(action.name(), &self.query));
                let held = pins.iter().any(|row| row.sel() == Some(Sel::pin(at)));
                if by_action && !held {
                    let folder = (!self.board().is_loose(g)).then(|| group.name.clone());
                    pins.push(Row::Pin { at, folder });
                }
            }
        }
        if !pins.is_empty() {
            rows.push(Row::Heading("Pinned".to_owned(), false));
            rows.append(&mut pins);
        }
        if !found.apps.is_empty() {
            rows.push(Row::Heading("All apps".to_owned(), false));
            rows.extend(found.apps.into_iter().map(|i| {
                let app = &directory.apps[i];
                Row::App {
                    app_id: app.app_id.clone(),
                    name: app.name.clone(),
                    detail: app.detail.clone().unwrap_or_default(),
                    time: String::new(),
                    pinned: false,
                    running: self.app_running(&app.app_id, app.exe_path.as_deref()),
                }
            }));
        }
        rows
    }
}

/// `Dec 28` in local time.
fn short_date(at: u64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(at);
    tt_win::clock::local_time(time).map_or_else(String::new, |local| {
        let month = MONTHS.get(usize::from(local.month).wrapping_sub(1));
        format!("{} {}", month.copied().unwrap_or_default(), local.day)
    })
}
