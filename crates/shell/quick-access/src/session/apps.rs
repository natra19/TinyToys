//! All apps and Recent: the installed apps, read when a view or a search first asks, their
//! icons, the letter strip, and the history of Recent.

use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

use tt_core::quick_access::{InstalledApp, build_directory, record_launch, remove_launch, text};
use tt_win::shell_items::ShellTarget;

use super::Session;
use crate::state::{DirState, LINE, Row};
use crate::view::Scrolls;
use crate::view::{ROW_ICON, icon_px};

pub(crate) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

impl Session {
    pub(super) fn read_directory(&self) {
        let unread = self
            .state
            .borrow()
            .as_ref()
            .is_some_and(|s| matches!(s.apps, DirState::Unread));
        let Some(inner) = self.inner.upgrade().filter(|_| unread) else {
            return;
        };
        self.change(|state| state.apps = DirState::Reading);
        let (shell, relay, id) = (inner.desktop.shell(), inner.relay(), self.id);
        let stopped = self.stopped.clone();
        inner.desktop.spawn(Box::new(move || {
            let apps = shell.apps();
            if stopped.load(Ordering::Relaxed) {
                return;
            }
            relay(Box::new(move |inner| {
                if let Some(session) = inner.session_of(id) {
                    session.directory_read(apps);
                }
            }));
        }));
    }

    pub(super) fn reread_directory(&self) {
        self.change(|state| state.apps = DirState::Unread);
        self.read_directory();
    }

    fn directory_read(&self, apps: Option<Vec<tt_win::shell_items::App>>) {
        let size = icon_px(ROW_ICON, self.screen.scale);
        let mut wanted = Vec::new();
        self.change(|state| {
            state.apps = match apps {
                Some(apps) => {
                    let installed: Vec<InstalledApp> = apps
                        .into_iter()
                        .map(|app| InstalledApp {
                            name: app.name,
                            app_id: app.app_id,
                            exe_path: app.exe.map(|exe| exe.to_string_lossy().into_owned()),
                        })
                        .collect();
                    let directory = build_directory(&installed);
                    wanted = directory
                        .apps
                        .iter()
                        .map(|app| (ShellTarget::App(app.app_id.clone()), size))
                        .collect();
                    DirState::Ready(Rc::new(directory))
                }
                None => DirState::Failed,
            };
            // a selection the user moved is never taken away
            if state.selected.is_none() && state.rail.is_none() {
                state.select_first();
            }
        });
        if let Some(inner) = self.inner.upgrade() {
            let cache = inner.icons.borrow();
            wanted.retain(|key| !cache.contains_key(key));
        }
        self.load_listed(wanted);
    }

    /// The windows as they are now, the saved history and the installed apps.
    pub(super) fn read_recent(&self) {
        let on = self.state.borrow().as_ref().is_some_and(|s| s.recent_on);
        let Some(inner) = self.inner.upgrade().filter(|_| on) else {
            return;
        };
        self.read_directory();
        let (shell, relay, id) = (inner.desktop.shell(), inner.relay(), self.id);
        let history = inner.history.clone();
        let folder = inner.host.data_dir();
        let own = self.handle.get();
        inner.desktop.spawn(Box::new(move || {
            let windows = shell.windows(own);
            let launches = history.read(&folder);
            relay(Box::new(move |inner| {
                if let Some(session) = inner.session_of(id) {
                    session.change(|state| {
                        state.windows = windows;
                        state.launches = launches;
                        state.now = now_secs();
                        if state.selected.is_none() && state.rail.is_none() {
                            state.select_first();
                        }
                    });
                }
            }));
        }));
    }

    /// `Clear`, or one app's `Remove from Recent`.
    pub(super) fn forget_recent(&self, app_id: Option<&str>) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        let remaining = self.change(|state| {
            match app_id {
                Some(id) => {
                    remove_launch(&mut state.launches, id);
                }
                None => state.launches.clear(),
            }
            state.select_first();
            state.launches.clone()
        });
        let Some(remaining) = remaining else {
            return;
        };
        let history = inner.history.clone();
        let folder = inner.host.data_dir();
        let (relay, id) = (inner.relay(), self.id);
        history.forget_pending();
        inner.desktop.spawn(Box::new(move || {
            if history.replace(&folder, &remaining).is_err() {
                relay(Box::new(move |inner| {
                    if let Some(session) = inner.session_of(id) {
                        session.show_error(text::RECENT_SAVE_FAILED.to_owned());
                    }
                }));
            }
        }));
    }

    pub(super) fn turn_recent(&self, on: bool) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        inner.host.set_recent_enabled(on);
        inner.recent_on.set(on);
        self.change(|state| {
            state.recent_on = on;
            state.launches.clear();
            state.select_first();
        });
        if on {
            return self.read_recent();
        }
        let history = inner.history.clone();
        let folder = inner.host.data_dir();
        let (relay, id) = (inner.relay(), self.id);
        history.forget_pending();
        inner.desktop.spawn(Box::new(move || {
            if history.replace(&folder, &[]).is_err() {
                relay(Box::new(move |inner| {
                    if let Some(session) = inner.session_of(id) {
                        session.show_error(text::RECENT_OFF_CLEAR_FAILED.to_owned());
                    }
                }));
            }
        }));
    }

    /// Scrolls All apps to a letter and selects its first app.
    pub(super) fn jump_to(&self, letter: char) {
        let found = self.state.borrow().as_ref().and_then(|state| {
            let rows = state.rows();
            let heading = rows.iter().position(
                |row| matches!(row, Row::Heading(name, true) if name.starts_with(letter)),
            )?;
            Some((heading, rows.get(heading + 1)?.sel()?))
        });
        let Some((heading, sel)) = found else {
            return;
        };
        self.change(|state| (state.selected, state.rail) = (Some(sel), None));
        self.ui.set_list_scroll(-(heading as f32) * LINE);
        self.say(&letter.to_string());
    }

    pub(super) fn letter_clicked(&self, index: usize) {
        let letter = self.state.borrow().as_ref().and_then(|state| {
            let letters = &state.directory()?.letters;
            letters.get(index).filter(|l| l.enabled).map(|l| l.letter)
        });
        if let Some(letter) = letter {
            self.jump_to(letter);
        }
    }

    /// Adds a started app to the saved history; nothing while Recent is off.
    pub(crate) fn recorded(history: &mut Vec<tt_core::quick_access::RecentLaunch>, id: &str) {
        record_launch(history, id, now_secs());
    }
}
