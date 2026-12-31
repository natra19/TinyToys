//! The buttons of a question and of a form.

use super::Inner;
use super::asking::{Ask, FormKind, Pick};
use super::saving::Write;
use super::state::Dialog;

impl Inner {
    /// `index` into the question's buttons; negative for `Esc`.
    pub(crate) fn answer(&self, index: i32) -> bool {
        let question = match std::mem::take(&mut self.state.borrow_mut().dialog) {
            Dialog::Question(question) => question,
            other => {
                self.state.borrow_mut().dialog = other;
                return false;
            }
        };
        self.ui.invoke_hold_keyboard();
        // `Esc` is the safe button, or nothing where every button does something
        let safe = match question.ask {
            Ask::Conflict { .. } | Ask::Removed { .. } => "",
            _ => question.buttons.last().map_or("", |button| button.0),
        };
        let button = usize::try_from(index)
            .ok()
            .and_then(|at| question.buttons.get(at))
            .map_or(safe, |button| button.0);
        match question.ask {
            ask @ Ask::Token { .. } => self.answer_token(ask, button),
            ask @ (Ask::Host { .. } | Ask::Redirect { .. }) => {
                // no button is no answer
                self.answer_host(ask, if button.is_empty() { "no" } else { button });
            }
            Ask::File {
                outgoing,
                index,
                unasked,
            } => self.answer_file(outgoing, index, unasked, button),
            Ask::Conflict { tab } => self.answer_conflict(tab, button),
            Ask::Removed { tab } => match button {
                "again" => self.write_tab(tab, Write::Again),
                "close" => {
                    let at = self.state.borrow().tabs.iter().position(|t| t.key == tab);
                    if let Some(at) = at {
                        self.close_tab(Some(at));
                    }
                }
                _ => {}
            },
            Ask::Delete {
                target,
                permanently,
            } => {
                if button == "delete" {
                    self.delete(target, permanently);
                }
            }
            Ask::Adopt { root, old } => {
                if button == "yes" {
                    self.adopt(&root, &old);
                }
            }
            Ask::EnvironmentConflict(written) => {
                self.answer_environment_conflict(*written, button);
            }
            Ask::DeleteShared(id) => {
                if button == "delete" {
                    self.delete_shared(&id);
                }
            }
            Ask::Unsaved(then) => self.answer_unsaved(then, button),
            Ask::UnsavedSettings(then) => self.answer_unsaved_settings(then, button),
            Ask::SettingsConflict => self.answer_settings_conflict(button),
            Ask::CloseTab { tab } => self.answer_close(tab, button),
            Ask::Missing { name } => match button {
                "send" => {
                    self.send(true);
                }
                "define" => {
                    self.open_define(Some(name));
                }
                _ => {}
            },
        }
        self.next_question();
        true
    }

    pub(crate) fn form_choose(&self, at: usize) -> bool {
        if let Dialog::Form(form) = &mut self.state.borrow_mut().dialog
            && at < form.choices.len()
        {
            form.chosen = at;
        }
        true
    }

    pub(crate) fn form_check(&self) -> bool {
        if let Dialog::Form(form) = &mut self.state.borrow_mut().dialog
            && let Some((_, checked)) = &mut form.check
        {
            *checked = !*checked;
        }
        true
    }

    pub(crate) fn form_second(&self) -> bool {
        if let Dialog::Form(form) = &mut self.state.borrow_mut().dialog
            && let Some((_, checked)) = &mut form.second
        {
            *checked = !*checked;
        }
        true
    }

    pub(crate) fn form_submit(&self) -> bool {
        let form = match std::mem::take(&mut self.state.borrow_mut().dialog) {
            Dialog::Form(form) => form,
            other => {
                self.state.borrow_mut().dialog = other;
                return false;
            }
        };
        let mut failed = None;
        let done = match &form.kind {
            FormKind::UseValue { tab, path } => {
                let on = |check: Option<(&str, bool)>| check.is_some_and(|c| c.1);
                match self.save_value(
                    *tab,
                    path,
                    form.value.trim(),
                    on(form.check),
                    on(form.second),
                ) {
                    Ok(()) => true,
                    Err(error) => {
                        failed = Some(error);
                        false
                    }
                }
            }
            FormKind::Certificate { tab, origin } => {
                if let Some((_, super::asking::Place::Certificate(thumbprint))) =
                    form.choices.get(form.chosen)
                {
                    self.choose_certificate(*tab, origin, thumbprint);
                }
                true
            }
            FormKind::Save { tab } => {
                let place = form
                    .choices
                    .get(form.chosen)
                    .map(|(_, place)| place.clone());
                match place {
                    Some(super::asking::Place::Folder(root, folder)) => {
                        let name = form.value.trim().to_owned();
                        if name.is_empty() {
                            false
                        } else {
                            self.save_new(*tab, root, folder, name);
                            true
                        }
                    }
                    // no collection yet: make one
                    _ => {
                        self.act_on_tree("new-collection", 0);
                        return true;
                    }
                }
            }
            FormKind::NewEnvironment { root, first } => {
                match self.create_environment(root.as_deref(), &form, first.clone()) {
                    Ok(()) => true,
                    Err(error) => {
                        failed = Some(error.to_owned());
                        false
                    }
                }
            }
            FormKind::RenameShared(id) => match self.rename_shared(id, &form.value) {
                Ok(()) => true,
                Err(error) => {
                    failed = Some(error.to_owned());
                    false
                }
            },
            FormKind::Define { name } => {
                self.submit_define(name, &form);
                true
            }
            FormKind::Move(_) if form.choices.is_empty() => true,
            _ => self.submit_tree_form(&form),
        };
        if done {
            // one form may lead to the next, which then has the keyboard
            if matches!(self.state.borrow().dialog, Dialog::Form(_)) {
                self.next_form();
            } else {
                self.ui.invoke_hold_keyboard();
                self.next_question();
            }
        } else {
            let mut form = form;
            form.error = "Enter a name.".to_owned();
            if let Some(error) = failed {
                form.error = error;
            }
            self.state.borrow_mut().dialog = Dialog::Form(form);
        }
        true
    }

    /// A Windows file or folder dialog closed.
    pub(crate) fn picked(&self, token: u64, path: Option<std::path::PathBuf>) {
        let picking = {
            let mut state = self.state.borrow_mut();
            state.picking.take_if(|(wanted, _)| *wanted == token)
        };
        let (Some((_, pick)), Some(path)) = (picking, path) else {
            return;
        };
        match pick {
            Pick::Collection => self.open_collection(path),
            Pick::Source => self.source_chosen(path),
            Pick::SaveIn => self.save_in_chosen(path),
            Pick::Locate(old) => {
                self.state.borrow_mut().books.missing.retain(|m| *m != old);
                self.open_collection(path);
            }
            Pick::File { tab, index } => {
                if let Some(row) = self.file_row(tab, index) {
                    self.file_chosen(tab, row, path, true);
                }
            }
            Pick::Row { tab, row } => self.file_chosen(tab, row, path, false),
        }
    }

    /// The window has the keyboard again: files may have changed meanwhile.
    pub(crate) fn focused(&self) -> bool {
        if self.state.borrow().books.list.is_empty() {
            return true;
        }
        self.reload();
        // after the reload, which the disk thread does first
        let job = self.job(
            || (),
            |window, ()| {
                window.ask_about_disk();
                window.sync();
            },
        );
        self.services.desktop.disk(job);
        true
    }
}
