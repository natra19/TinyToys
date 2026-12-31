//! Saving a tab that has no file yet.

use super::Inner;
use super::asking::{Form, FormKind, Place};
use super::books::failure;
use super::saving::kept_secrets;
use super::state::{Dialog, DiskNote};
use crate::collections::save::Move;
use crate::request::Draft;
use crate::trust::text;
use tt_http::store::local::LocalData;
use tt_http::store::trust::CollectionKey;
use tt_http::store::{RelPath, names};

impl Inner {
    pub(super) fn open_save_form(&self, tab: u64) {
        let choices = self.save_places();
        let mut form = Form::new(FormKind::Save { tab }, "Save request", "Save");
        form.field = Some("Name");
        {
            let mut state = self.state.borrow_mut();
            let selected = state.books.selected.clone();
            let Some(tab) = state.by_key(tab) else { return };
            form.value = if tab.draft.request.name.is_empty() {
                tab.draft.title()
            } else {
                tab.draft.request.name.clone()
            };
            // where the tree's selection is
            form.chosen = selected
                .and_then(|target| {
                    let root = target.root()?.to_owned();
                    let folder = match &target {
                        crate::collections::Target::Request(_, path) => path.parent(),
                        other => other.rel(),
                    };
                    choices.iter().position(|(_, place)| {
                        *place == Place::Folder(root.clone(), folder.clone())
                    })
                })
                .unwrap_or(0);
        }
        if choices.is_empty() {
            form.field = None;
            form.note = "There is no collection to save into. Create one first.".to_owned();
            form.primary = "New collection";
        } else {
            form.note =
                "Secret values you typed are saved as secrets, not into the file.".to_owned();
        }
        form.choices = choices;
        self.ask(Dialog::Form(form));
    }

    /// `File` preview of the save form.
    pub(crate) fn file_preview(form: &Form) -> String {
        let (FormKind::Save { .. }, Some((_, Place::Folder(_, folder)))) =
            (&form.kind, form.choices.get(form.chosen))
        else {
            return String::new();
        };
        let name = names::slug(form.value.trim(), "request");
        let prefix = if folder.is_root() {
            String::new()
        } else {
            format!("{folder}/")
        };
        text::path(&format!("{prefix}{name}.toml"))
    }

    pub(crate) fn save_new(
        &self,
        key: u64,
        root: std::path::PathBuf,
        folder: RelPath,
        name: String,
    ) {
        let Some((mut draft, before)) = self
            .state
            .borrow_mut()
            .by_key(key)
            .map(|tab| (tab.draft.clone(), tab.base.clone()))
        else {
            return;
        };
        let Some(dir) = self
            .state
            .borrow()
            .books
            .get(&root)
            .map(|book| book.dir.clone())
        else {
            return;
        };
        let from: Option<CollectionKey> = draft.collection.as_ref().and_then(|r| self.key_of(r));
        let to = self.key_of(&root);
        let sent = draft.request.clone();
        // a request saved for the first time takes its shared environment along
        let keeps = draft
            .collection
            .is_none()
            .then(|| self.active_id(None))
            .flatten();
        draft.request.name = name;
        let store = self.store.clone();
        let shared = self.local.clone();
        let job = self.job(
            move || {
                let mut request = draft.request.clone();
                let at = Move {
                    from: from.as_ref(),
                    to: to.as_ref(),
                    typed: draft.typed_secret,
                };
                let made = kept_secrets(&mut request, before.as_ref(), &shared, &store, &at)
                    .and_then(|()| {
                        let mut held = shared.lock();
                        let held = &mut *held;
                        let mut data = LocalData {
                            store: &store,
                            key: to.as_ref(),
                            secrets: &mut held.secrets,
                            state: &mut held.state,
                        };
                        let made = dir
                            .create_request(&folder, &request, &mut data)
                            .map_err(|e| failure(&e))?;
                        keep_local(&store, held, to.as_ref(), &made.path, &draft);
                        Ok(made)
                    })
                    .map(|made| (made, request));
                (made, std::sync::Arc::new(dir.load()), dir)
            },
            move |window, (made, tree, dir)| {
                {
                    let mut state = window.state.borrow_mut();
                    if let Some(book) = state.books.get_mut(dir.root()) {
                        book.tree = tree;
                        book.expanded.insert(RelPath::root().to_string());
                        book.expanded.insert(
                            made.as_ref()
                                .map_or_else(|_| String::new(), |m| m.0.path.parent().to_string()),
                        );
                    }
                    let Some(tab) = state.by_key(key) else { return };
                    match made {
                        Ok((made, request)) => {
                            let untouched = tab.draft.request == sent;
                            tab.draft.collection = Some(dir.root().to_owned());
                            tab.draft.path = Some(made.path.clone());
                            tab.draft.stamp = Some(made.stamp);
                            tab.draft.preview = false;
                            tab.base = Some(request.clone());
                            tab.disk = DiskNote::Same;
                            tab.newer = None;
                            if untouched {
                                tab.draft.request = request;
                                tab.draft.unsaved = false;
                                tab.draft.typed_secret = false;
                            } else {
                                tab.draft.request.name = request.name;
                                tab.draft.unsaved = true;
                            }
                            tab.message.clear();
                            if let Some(book) = state.books.get_mut(dir.root())
                                && keeps.is_some()
                            {
                                book.environment.clone_from(&keeps);
                            }
                            state.books.selected = Some(crate::collections::Target::Request(
                                dir.root().to_owned(),
                                made.path,
                            ));
                        }
                        Err(reason) => tab.say(reason, true),
                    }
                    state.check_tabs();
                }
                window.after_save(key);
                window.save_open();
                window.save_tabs();
                window.sync();
            },
        );
        self.services.desktop.disk(job);
    }

    /// Certificate and proxy settings of a saved request stay on this PC, with its path.
    pub(crate) fn keep_tab_local(&self) {
        let (root, path, local) = {
            let state = self.state.borrow();
            let tab = state.current();
            (
                tab.draft.collection.clone(),
                tab.draft.path.clone(),
                tab.draft.local.clone(),
            )
        };
        let (Some(root), Some(path)) = (root, path) else {
            return;
        };
        let Some(key) = self.key_of(&root) else {
            return;
        };
        let changed = {
            let mut held = self.local.lock();
            let before = held.state.request_local(&key, &path).cloned();
            // a proxy address still being typed is not stored
            held.state
                .set_request_local(&key, &path, local.clone())
                .is_ok()
                && before.unwrap_or_default() != local
        };
        if changed {
            self.save_local();
        }
    }
}

fn keep_local(
    store: &tt_http::store::local::LocalStore<crate::adapters::Dpapi>,
    held: &mut crate::trust::local::Kept,
    key: Option<&CollectionKey>,
    path: &RelPath,
    draft: &Draft,
) {
    let Some(key) = key else { return };
    if held
        .state
        .set_request_local(key, path, draft.local.clone())
        .is_ok()
        && let Err(error) = store.save_state(&held.state)
    {
        tracing::warn!(%error, "local settings not stored");
    }
}
