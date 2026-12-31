//! What the window is asked to do with variables and environments.

use tt_http::store::local::is_shared;
use tt_http::vars::Origin;

use super::Inner;
use super::state::VarCard;
use crate::collections::stem;
use crate::cookies::{self, Jar};
use crate::environments::editor::{Editor, Which};
use crate::environments::scope;
use crate::request::prepare::Scope;
use tt_http::store::RelPath;

impl Inner {
    /// What the active tab can see.
    pub(crate) fn scope(&self) -> Scope {
        let state = self.state.borrow();
        let draft = &state.current().draft;
        let book = draft
            .collection
            .as_ref()
            .and_then(|root| state.books.get(root));
        let mut scope = scope::scope(book, draft.path.as_ref(), &self.local.lock());
        let jar = cookies::key_of(&scope);
        scope.jar = Some(Jar::new(self.local.clone(), jar));
        scope
    }

    pub(crate) fn act_on_variables(&self, name: &str, at: usize) -> bool {
        match name {
            "environments" => return self.toggle_environments(),
            "env-manage" => self.open_environments(None, None),
            "env-choose" => self.choose_environment(at),
            "env-use" => self.use_shown_environment(),
            // the list: the collection's environments, the shared ones, then `Globals`
            "env-show" => self.show_listed(at),
            "env-new" => return self.open_new_environment(None),
            "env-toggle" => {
                self.with_editor(|e| e.toggle_secret(at));
                self.save_environment(None);
            }
            "env-remove" => {
                self.with_editor(|e| e.remove(at));
                self.save_environment(None);
            }
            "env-reveal" => self.with_editor(|e| {
                if let Some(row) = e.rows.get_mut(at) {
                    row.revealed = !row.revealed;
                }
            }),
            "env-save" => self.save_environment(None),
            "env-delete" | "env-duplicate" | "env-rename" => self.environment_command(name),
            "comp-move" | "comp-pick" | "comp-close" => {
                return self.act_on_completion(name, i32::try_from(at).unwrap_or(-1));
            }
            "caret" => {
                self.state.borrow_mut().caret = at;
                self.card_later();
                return false;
            }
            "variable-card" => return self.open_card(None),
            "define" => return self.open_define(None),
            "card-close-variable" => {
                self.state.borrow_mut().variable = None;
                self.ui.invoke_hold_keyboard();
            }
            "card-copy" => {
                let held = self.state.borrow_mut().variable.take();
                if let Some(VarCard {
                    value: Some(value),
                    secret,
                    ..
                }) = held
                {
                    self.services.desktop.copy(value, secret);
                }
            }
            "card-edit" => {
                let held = self.state.borrow_mut().variable.take();
                if let Some(card) = held {
                    self.edit_at(card.editable);
                }
            }
            _ => return false,
        }
        true
    }

    /// The environment at `at` of the view's list.
    fn show_listed(&self, at: usize) {
        self.flush_environment();
        let root = self.environment_root();
        let file = {
            let state = self.state.borrow();
            let book = root.as_deref().and_then(|root| state.books.get(root));
            let files = book.map_or(&[][..], |book| &book.tree.environments[..]);
            match files.get(at) {
                Some(node) => {
                    if let Err(error) = &node.file {
                        let message = crate::collections::cannot_read(node.path.name(), error);
                        self.services.context.show_notice(message);
                    }
                    Ok(Which::File(node.path.clone()))
                }
                None => Err(at - files.len()),
            }
        };
        let which = file.unwrap_or_else(|shared| {
            let held = self.local.lock();
            let found = held.secrets.shared_environments().get(shared);
            found.map_or(Which::Globals, |e| Which::Shared(e.id.clone()))
        });
        self.show_environment(&which, root);
    }

    /// `Edit` of the card: the place that sets the variable.
    fn edit_at(&self, place: Option<Origin>) {
        let root = self.state.borrow().current().draft.collection.clone();
        match (place, root) {
            (Some(Origin::Folder(folder)), Some(root)) => {
                if let Some(folder) = RelPath::parse(&folder) {
                    self.open_settings(&root, folder);
                }
            }
            (Some(Origin::Collection(_)), Some(root)) => self.open_settings(&root, RelPath::root()),
            (Some(Origin::Globals), _) => self.open_environments(Some(Which::Globals), None),
            (Some(Origin::Environment(id)), root) if is_shared(&id) => {
                self.open_environments(Some(Which::Shared(id)), root);
            }
            (Some(Origin::Environment(id)), Some(root)) => {
                let path = self.state.borrow().books.get(&root).and_then(|book| {
                    let files = book.tree.environments.iter();
                    files
                        .map(|e| e.path.clone())
                        .find(|path| stem(path.name()) == id)
                });
                self.open_environments(path.map(Which::File), Some(root));
            }
            _ => self.open_environments(None, None),
        }
    }

    pub(super) fn with_editor(&self, work: impl FnOnce(&mut Editor)) {
        if let Some(editor) = &mut self.state.borrow_mut().env {
            work(editor);
        }
    }
}
