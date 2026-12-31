//! The first read of what is kept on this PC, off the UI thread.

use tt_http::store::local::{LocalStore, Tabs};

use super::state::Session;
use super::{Inner, books};
use crate::adapters::Dpapi;
use crate::request::{Draft, restore_tabs};
use crate::response::body::clear_folder;
use crate::trust::text;

impl Inner {
    pub(super) fn load(&self) {
        let store = self.store.clone();
        let job = self.job(
            move || {
                clear_folder(&store.tmp_dir());
                let secrets = store.load_secrets();
                let state = store.load_state();
                let books = books::open_all(&state.value.open);
                let jars = store.load_cookies();
                let decoded = if jars.value.is_empty() {
                    Some(Default::default())
                } else {
                    tt_http::cookies::Jars::decode(&jars.value)
                };
                let mut tabs = store.load_tabs();
                let restored = restore_and_set_aside(&store, std::mem::take(&mut tabs.value));
                (
                    (tabs.notice, restored),
                    secrets,
                    state,
                    books,
                    (decoded, jars.notice),
                )
            },
            |window, (tabs, secrets, stored, books, (jars, jars_notice))| {
                if jars.is_none() {
                    window
                        .services
                        .context
                        .show_notice("Couldn't read your cookies. They are left as they are.");
                }
                let (tabs_notice, restored) = tabs;
                for notice in [tabs_notice, secrets.notice, stored.notice, jars_notice] {
                    window.file_notice(notice);
                }
                {
                    let mut held = window.local.lock();
                    held.secrets = secrets.value;
                    held.state = stored.value;
                    held.jars_blocked = jars.is_none();
                    held.jars = jars.unwrap_or_default();
                }
                window.loaded_tabs(restored, books);
                let later = std::mem::take(&mut window.state.borrow_mut().forget_later);
                for what in later {
                    window.forget(what);
                }
            },
        );
        self.services.desktop.disk(job);
    }

    fn loaded_tabs(&self, restored: Restored, books: crate::collections::Books) {
        let Restored {
            drafts,
            active,
            note,
            kept,
        } = restored;
        {
            let mut state = self.state.borrow_mut();
            state.loaded = true;
            // the list on disk holds the only copy of what was not restored
            state.tabs_blocked = !kept;
            state.books = books;
            if !drafts.is_empty() {
                // what was typed while the tabs were read is not lost
                let typed: Vec<Session> = state
                    .tabs
                    .drain(..)
                    .filter(|tab| !tab.draft.is_pristine())
                    .collect();
                state.tabs = drafts
                    .into_iter()
                    .map(|draft| Session::new(state.next_key(), draft))
                    .collect();
                state.active = active;
                for tab in typed {
                    if state.tabs.len() < crate::request::MAX_TABS {
                        state.tabs.push(tab);
                        state.active = state.tabs.len() - 1;
                    }
                }
            }
            state.check_tabs();
            if let Some(note) = note {
                state.tab().say(note, true);
            }
        }
        self.sync();
        self.ask_about_disk();
        self.sync();
    }
}

/// The tabs of the last run as they are taken back.
struct Restored {
    drafts: Vec<Draft>,
    active: usize,
    /// What was not restored, by name, and where it is now.
    note: Option<String>,
    /// False: the refused tabs are still only in the list, which must not be written over.
    kept: bool,
}

/// Runs on the disk thread: a tab above the limits is written beside the list before anything
/// can save the list without it.
fn restore_and_set_aside(store: &LocalStore<Dpapi>, tabs: Tabs) -> Restored {
    let (drafts, active, refused) = restore_tabs(tabs);
    let Some((_, over)) = refused.first() else {
        return Restored {
            drafts,
            active,
            note: None,
            kept: true,
        };
    };
    let over = over.to_string();
    let names: Vec<String> = refused
        .iter()
        .map(|(tab, _)| {
            let request = &tab.request;
            if request.name.is_empty() {
                text::shown(&request.url, 40)
            } else {
                text::name(&request.name)
            }
        })
        .collect();
    let mut aside = store.load_refused_tabs().value;
    aside.tabs.extend(refused.into_iter().map(|(tab, _)| tab));
    let kept = store.save_refused_tabs(&aside).is_ok();
    let place = if kept {
        format!("Kept in {}.", store.refused_tabs_path().display())
    } else {
        "They could not be set aside, so the open tabs are not saved until TinyToys \
         restarts."
            .to_owned()
    };
    Restored {
        drafts,
        active,
        note: Some(format!(
            "Not restored from last time: {}: {over}. {place}",
            names.join(", ")
        )),
        kept,
    }
}
