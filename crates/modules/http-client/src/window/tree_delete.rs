//! Deleting from the tree.

use super::Inner;
use super::asking::{Ask, Question};
use super::state::Session;
use crate::collections::Target;
use crate::environments::editor::Which;
use crate::request::Draft;
use crate::trust::local::{environment_of, own_key};
use crate::trust::text;
use std::path::Path;
use tt_http::store::{Deleted, RelPath};

impl Inner {
    pub(crate) fn ask_delete(&self, target: &Target, permanently: bool) {
        let Some(root) = target.root() else { return };
        let rel = target.rel();
        let collection = self
            .state
            .borrow()
            .books
            .get(root)
            .map_or_else(String::new, |book| text::name(book.name()));
        let title = if permanently {
            "This drive has no Recycle Bin. Delete permanently?".to_owned()
        } else {
            format!("Delete “{}”?", text::name(&self.name_of(target)))
        };
        let folder = matches!(target, Target::Folder(..));
        let body = match (permanently, folder) {
            (true, _) => "It can't be brought back.",
            (false, true) => "The folder and everything in it move to the Recycle Bin.",
            (false, false) => "The file moves to the Recycle Bin.",
        };
        self.put_question(Question {
            title,
            rows: vec![
                ("Collection", collection),
                (
                    if folder { "Folder" } else { "File" },
                    text::path(&rel.to_string()),
                ),
            ],
            text: body.to_owned(),
            buttons: vec![
                (
                    "delete",
                    if permanently {
                        "Delete permanently"
                    } else {
                        "Delete"
                    },
                ),
                ("cancel", "Cancel"),
            ],
            ask: Ask::Delete {
                target: target.clone(),
                permanently,
            },
        });
    }

    pub(crate) fn delete(&self, target: Target, permanently: bool) {
        let Some(root) = target.root().map(Path::to_owned) else {
            return;
        };
        let rel = target.rel();
        let Some(dir) = self
            .state
            .borrow()
            .books
            .get(&root)
            .map(|book| book.dir.clone())
        else {
            return;
        };
        let bin = self.services.desktop.bin();
        let job = self.job(
            move || {
                let done = if permanently {
                    dir.delete_permanently(&rel)
                } else {
                    dir.delete(&rel, &*bin)
                };
                (done, std::sync::Arc::new(dir.load()), dir)
            },
            move |window, (done, tree, dir)| {
                match done {
                    Ok(Deleted::Done { .. }) => {
                        let gone = target.rel();
                        let goes = |tab: &Session| {
                            !tab.draft.unsaved
                                && tab.draft.collection.as_deref() == target.root()
                                && tab
                                    .draft
                                    .path
                                    .as_ref()
                                    .is_some_and(|p| p.starts_with(&gone))
                        };
                        window.cancel_tabs(goes);
                        window.forget_environment(dir.root(), &gone);
                        window.forget_request_files(dir.root(), &gone);
                        let mut state = window.state.borrow_mut();
                        state.tabs.retain(|tab| !goes(tab));
                        if state.tabs.is_empty() {
                            let key = state.next_key();
                            state.tabs.push(Session::new(key, Draft::default()));
                        }
                        state.active = state.active.min(state.tabs.len() - 1);
                        state.books.selected = None;
                        if state
                            .settings
                            .as_ref()
                            .is_some_and(|s| s.folder.starts_with(&gone) && !s.folder.is_root())
                        {
                            state.settings = None;
                            state.settings_open = false;
                        }
                        // the shown environment may be the deleted file
                        if state.env.as_ref().is_some_and(
                            |editor| matches!(&editor.which, Which::File(shown) if *shown == gone),
                        ) {
                            state.env = None;
                            state.env_open = false;
                            state.settings_open = false;
                        }
                    }
                    Ok(Deleted::NoRecycleBin) => window.ask_delete(&target, true),
                    Err(error) => {
                        let message = super::books::failure(&error);
                        window.state.borrow_mut().tab().say(message, true);
                    }
                }
                window.loaded(vec![(tree, dir)]);
                window.save_tabs();
            },
        );
        self.services.desktop.disk(job);
    }

    /// The captured values and cookies of a deleted environment go; its other values stay
    /// for a restore from the Recycle Bin.
    fn forget_environment(&self, root: &Path, rel: &RelPath) {
        let Some(environment) = environment_of(rel) else {
            return;
        };
        let Some(own) = own_key(self.key_of(root), root) else {
            return;
        };
        self.local.lock().environment_gone(&own, environment);
        for tab in &mut self.state.borrow_mut().tabs {
            if tab
                .holder
                .as_ref()
                .is_some_and(|(key, of)| *key == own && of == environment)
            {
                tab.holder = None;
            }
        }
        self.save_local();
        self.save_cookies();
    }
}
