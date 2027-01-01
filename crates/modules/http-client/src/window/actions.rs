//! Buttons and keys. Each arm changes the state; what is shown follows in `sync`.

use tt_http::curl::parse::looks_like_curl;

use slint::ComponentHandle;
use tt_core::ModuleId;

use super::Inner;
use super::asking::{Ask, Question};
use super::state::{Dialog, RES_TIMELINE, Response, View};
use crate::request::curl::SHELLS;
use crate::request::edit::{self, METHODS};
use crate::request::{Draft, MAX_TABS, TOO_MANY_TABS};
use crate::trust::text;
use crate::ui::HttpData;

pub(super) const SECTIONS: usize = 7;
pub(crate) const SETTINGS_SECTION: usize = 5;
/// Shown after Headers; numbered last so that the others keep their numbers.
pub(crate) const COOKIES_SECTION: usize = 6;

impl Inner {
    /// `false` leaves the key to whatever has the keyboard.
    pub(crate) fn act(&self, name: &str, index: i32) -> bool {
        let at = usize::try_from(index).unwrap_or(0);
        if self.act_on_settings(name, at) || self.act_on_drag(name, index) {
            self.sync();
            return true;
        }
        let handled = match name {
            "escape" => self.escape(),
            "next-area" => self.next_area(),
            "send" | "url:accept" => self.send_or_cancel(),
            "ctrl-enter" => self.send(false),
            "focus-url" => self.focus_url(),
            "new-tab" => self.new_tab(Draft::default()),
            "tab" => self.select_tab(at),
            "close-tab" => self.ask_close_tab(usize::try_from(index).ok()),
            "cycle-tab" => self.cycle_tab(index),
            "history" => {
                self.close_views();
                self.toggle_history()
            }
            "history-move" => self.history_move(index),
            "history-open" => self.history_open(at),
            "clear-history" => self.ask(Dialog::ClearHistory),
            "dialog-cancel" => self.ask(Dialog::None),
            "dialog-confirm" => self.confirm(),
            "custom-method" => self.ask(Dialog::Method(String::new())),
            "custom-method:accept" => self.accept_method(),
            "card-close" => self.ask(Dialog::None),
            "question" => self.answer(index),
            "form-choose" => self.form_choose(at),
            "form-check" => self.form_check(),
            "form-second" => self.form_second(),
            "use-value" => self.use_value(),
            "form-ok" | "form-name:accept" => self.form_submit(),
            "save" => self.save(),
            "focused" => self.focused(),
            "environments"
            | "env-choose"
            | "env-show"
            | "env-new"
            | "env-manage"
            | "env-use"
            | "comp-move"
            | "comp-pick"
            | "comp-close"
            | "env-toggle"
            | "env-remove"
            | "env-reveal"
            | "env-save"
            | "env-delete"
            | "env-duplicate"
            | "env-rename"
            | "caret"
            | "variable-card"
            | "define"
            | "card-close-variable"
            | "card-copy"
            | "card-edit" => self.act_on_variables(name, at),
            "tree-click" | "tree-double" | "tree-menu" | "tree-select-by" | "tree-expand"
            | "tree-enter" | "tree-key" | "menu-pick" | "new-collection" | "open-collection"
            | "search-clear" => self.act_on_tree(name, at),
            "method-menu" => {
                self.ui.set_method_open(true);
                true
            }
            "method" => {
                if let Some(method) = METHODS.get(at) {
                    self.change(|draft| (*method).clone_into(&mut draft.request.method));
                }
                true
            }
            "paste-curl" => self.paste_curl(),
            "copy-curl" => self.open_curl(),
            "curl-shell" => self.curl_choice(|c| c.shell = at.min(SHELLS.len() - 1)),
            "curl-secrets" => self.curl_choice(|c| c.secrets = !c.secrets),
            "copy-body" => self.copy_body(),
            "copy-headers" => self.copy_headers(),
            "save-response" => self.save_response(),
            "timing" => {
                self.state.borrow_mut().tab().res_tab = RES_TIMELINE;
                true
            }
            "chain" => self.show_chain(),
            "error-action" => self.error_action(at),
            "find" => self.open_find(),
            "import" | "ctrl-i" | "imp-kind" | "imp-into" | "imp-source" | "imp-save-in"
            | "imp-run" | "imp-cancel" | "rep-copy" | "rep-save" | "rep-open" => {
                self.act_on_import(name, at)
            }
            "exp-format" | "exp-secrets" | "exp-target" | "exp-run" | "exp-cancel" => {
                self.act_on_export(name, at)
            }
            "find-next" | "find:accept" => self.find_step(1),
            "find-previous" => self.find_step(-1),
            "res-tab" => {
                self.state.borrow_mut().tab().res_tab = at.min(RES_TIMELINE);
                true
            }
            "view-mode" => {
                self.state.borrow_mut().tab().view = match at {
                    1 => View::Raw,
                    2 => View::Preview,
                    _ => View::Pretty,
                };
                true
            }
            "narrow" => {
                let mut state = self.state.borrow_mut();
                state.narrow = index != 0;
                state.drawer_open = false;
                true
            }
            "sidebar" => self.toggle_sidebar(),
            "app-settings" => {
                self.services.context.open_settings(ModuleId::HttpClient);
                true
            }
            "pane" => {
                self.state.borrow_mut().pane = at.min(1);
                true
            }
            "split" => self.split_to(index),
            "split-by" => {
                let split = i32::from(self.stored.borrow().split);
                self.split_to(split + index);
                self.remember_split()
            }
            "split-done" => self.remember_split(),
            _ => self.act_on_request(name, at),
        };
        if handled {
            self.sync();
        }
        handled
    }

    fn escape(&self) -> bool {
        let mut state = self.state.borrow_mut();
        if state.completion.is_some() {
            state.completion = None;
        } else if state.variable.is_some() {
            state.variable = None;
        } else if state.drag.is_some() {
            state.drag = None;
        } else if state.env_open || state.settings_open {
            state.env_open = false;
            state.settings_open = false;
            // what had the keyboard is about to go, and would take every later shortcut along
            self.ui.invoke_hold_keyboard();
        } else if !state.books.query.is_empty() {
            state.books.query.clear();
        } else if state.find.open {
            state.find.open = false;
            state.find.text.clear();
            // the match stays selected, so Ctrl+U can take it
            self.ui.invoke_focus_response();
        } else if state.history.open {
            state.history.open = false;
        } else if state.drawer_open {
            state.drawer_open = false;
        } else if state.tab().running() {
            drop(state);
            return self.cancel();
        } else {
            return false;
        }
        true
    }

    /// F6: tree, URL, response.
    fn next_area(&self) -> bool {
        let (narrow, pane) = {
            let state = self.state.borrow();
            (state.narrow, state.pane)
        };
        let data = self.ui.global::<HttpData<'_>>();
        if narrow {
            self.state.borrow_mut().pane = 1 - pane;
        } else if data.get_tree_focused() {
            return self.focus_url();
        } else if self.ui.get_url_focused() {
            self.ui.invoke_focus_response();
        } else if self.stored.borrow().sidebar {
            data.set_tree_wanted(true);
        } else {
            return self.focus_url();
        }
        true
    }

    pub(crate) fn focus_url(&self) -> bool {
        let mut state = self.state.borrow_mut();
        state.url_focus += 1;
        state.history.open = false;
        true
    }

    pub(crate) fn new_tab(&self, draft: Draft) -> bool {
        {
            let mut state = self.state.borrow_mut();
            state.history.open = false;
            state.env_open = false;
            state.settings_open = false;
            state.drawer_open = false;
            if state.tabs.len() >= MAX_TABS {
                state.tab().say(TOO_MANY_TABS, true);
                return true;
            }
            let key = state.next_key();
            state
                .tabs
                .push(crate::window::state::Session::new(key, draft));
            state.active = state.tabs.len() - 1;
            state.url_focus += 1;
            state.pane = 0;
        }
        self.save_tabs();
        true
    }

    fn select_tab(&self, at: usize) -> bool {
        {
            let mut state = self.state.borrow_mut();
            if at < state.tabs.len() {
                state.active = at;
                state.history.open = false;
                state.env_open = false;
                state.settings_open = false;
                state.variable = None;
            }
        }
        self.ask_about_disk();
        true
    }

    fn cycle_tab(&self, by: i32) -> bool {
        let mut state = self.state.borrow_mut();
        let count = state.tabs.len() as i32;
        state.active = (state.active as i32 + by).rem_euclid(count.max(1)) as usize;
        state.history.open = false;
        state.env_open = false;
        state.settings_open = false;
        true
    }

    /// The close button and `Ctrl+W`: what closing would lose is asked about.
    fn ask_close_tab(&self, at: Option<usize>) -> bool {
        let asked = {
            let state = self.state.borrow();
            state.tabs.get(at.unwrap_or(state.active)).and_then(|tab| {
                let draft = &tab.draft;
                let lost = match draft.path {
                    Some(_) => draft.unsaved,
                    None => !draft.is_pristine(),
                };
                lost.then(|| (tab.key, text::name(&draft.title())))
            })
        };
        let Some((tab, title)) = asked else {
            return self.close_tab(at);
        };
        self.put_question(Question {
            title: "Save the changes before closing?".to_owned(),
            rows: vec![("Request", title)],
            text: "Closing without saving discards them.".to_owned(),
            buttons: vec![
                ("save", "Save"),
                ("discard", "Don't save"),
                ("cancel", "Cancel"),
            ],
            ask: Ask::CloseTab { tab },
        });
        true
    }

    pub(crate) fn answer_close(&self, key: u64, button: &str) {
        let at = self.state.borrow().tabs.iter().position(|t| t.key == key);
        let Some(at) = at else { return };
        match button {
            "discard" => {
                self.close_tab(Some(at));
            }
            "save" => {
                {
                    let mut state = self.state.borrow_mut();
                    state.active = at;
                    state.env_open = false;
                    state.settings_open = false;
                    state.history.open = false;
                }
                self.save();
                // not if the save only asked something or was refused at once
                if let Some(tab) = self.state.borrow_mut().by_key(key) {
                    tab.close_after_save = true;
                }
            }
            _ => {}
        }
    }

    /// Closing a tab cancels its request and frees its response.
    pub(crate) fn close_tab(&self, at: Option<usize>) -> bool {
        let closing = {
            let state = self.state.borrow();
            state
                .tabs
                .get(at.unwrap_or(state.active))
                .map(|tab| tab.key)
        };
        if let Some(key) = closing {
            self.cancel_tab(key);
        }
        {
            let mut state = self.state.borrow_mut();
            let at = at.unwrap_or(state.active);
            if at >= state.tabs.len() {
                return true;
            }
            let closed = state.tabs.remove(at);
            if let Response::Waiting(waiting) = &closed.response {
                waiting.cancel.cancel();
            }
            if state.tabs.is_empty() {
                let key = state.next_key();
                state
                    .tabs
                    .push(crate::window::state::Session::new(key, Draft::default()));
                state.url_focus += 1;
            }
            if state.active > at || state.active >= state.tabs.len() {
                state.active = state.active.saturating_sub(1);
            }
        }
        // the close button is gone with its tab
        self.ui.invoke_hold_keyboard();
        self.save_tabs();
        true
    }

    fn toggle_sidebar(&self) -> bool {
        let narrow = self.state.borrow().narrow;
        if narrow {
            let mut state = self.state.borrow_mut();
            state.drawer_open ^= true;
        } else {
            let show = !self.stored.borrow().sidebar;
            self.stored.borrow_mut().sidebar = show;
            self.services
                .context
                .edit_settings(move |s| s.http_client.sidebar = show);
        }
        true
    }

    fn split_to(&self, percent: i32) -> bool {
        self.stored.borrow_mut().split = percent.clamp(10, 90) as u8;
        true
    }

    fn remember_split(&self) -> bool {
        let split = self.stored.borrow().split;
        self.services
            .context
            .edit_settings(move |s| s.http_client.split = split);
        true
    }

    pub(crate) fn ask(&self, dialog: Dialog) -> bool {
        if matches!(dialog, Dialog::None) {
            self.close_dialog();
        } else {
            self.state.borrow_mut().dialog = dialog;
        }
        true
    }

    fn confirm(&self) -> bool {
        let dialog = std::mem::take(&mut self.state.borrow_mut().dialog);
        self.ui.invoke_hold_keyboard();
        match dialog {
            Dialog::ClearHistory => self.clear_history(),
            Dialog::Curl(curl) if !curl.text.is_empty() => {
                self.services.desktop.copy(curl.text, curl.private);
            }
            _ => {}
        }
        self.next_question();
        true
    }

    fn accept_method(&self) -> bool {
        let typed = match &self.state.borrow().dialog {
            Dialog::Method(_) => self.typed_method.borrow().clone(),
            _ => return false,
        };
        match edit::custom_method(&typed) {
            Ok(method) => {
                self.change(|d| d.request.method = method);
                self.ask(Dialog::None)
            }
            Err(reason) => self.ask(Dialog::Method(reason.to_owned())),
        }
    }

    fn paste_curl(&self) -> bool {
        self.paste_requested("paste-curl", "", 0, 0);
        true
    }

    /// Whether pasted text is taken as a command: into the URL, or with nothing focused.
    pub(crate) fn is_command(text: &str) -> bool {
        looks_like_curl(text)
    }
}
