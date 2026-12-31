//! What the window opens over itself (Copy as cURL and the redirect card) and the
//! buttons of an error.

use super::Inner;
use super::actions::SETTINGS_SECTION;
use super::state::{CurlDialog, Dialog, Response};
use crate::request::curl::SHELLS;
use crate::request::prepare::origin;
use crate::response::errors::Action;

impl Inner {
    pub(crate) fn open_curl(&self) -> bool {
        self.state.borrow_mut().dialog = Dialog::Curl(CurlDialog::default());
        self.curl_choice(|_| {})
    }

    /// Writes the command again after a choice of the dialog.
    pub(crate) fn curl_choice(&self, choose: impl FnOnce(&mut CurlDialog)) -> bool {
        let scope = self.scope();
        let draft_request = self.state.borrow().current().draft.request.clone();
        let token = self.current_token(&draft_request, &scope);
        let mut state = self.state.borrow_mut();
        let draft = state.current().draft.clone();
        let default = self.stored.borrow().follow_redirects;
        let Dialog::Curl(curl) = &mut state.dialog else {
            return false;
        };
        choose(curl);
        let follow = draft.request.settings.follow_redirects.unwrap_or(default);
        let shell = SHELLS[curl.shell].0;
        let token = token.as_deref();
        match crate::request::curl::command(&draft, &scope, shell, curl.secrets, follow, token) {
            Ok(command) => {
                // with secrets asked for, always: a literal one in a body is not detected
                curl.private = curl.secrets || command.has_secret;
                curl.text = command.text;
                curl.shown = command.shown;
                curl.warning = command.warnings;
            }
            Err(reason) => {
                curl.text.clear();
                curl.shown.clear();
                curl.warning = reason;
            }
        }
        true
    }

    pub(crate) fn show_chain(&self) -> bool {
        let lines = {
            let state = self.state.borrow();
            let Some(outcome) = state.current().outcome() else {
                return false;
            };
            outcome
                .chain
                .iter()
                .map(|hop| {
                    let dropped = if hop.secrets_dropped {
                        " · secrets dropped"
                    } else {
                        ""
                    };
                    format!("{} {} {}{dropped}", hop.status, hop.method, hop.url)
                })
                .collect()
        };
        self.ask(Dialog::Card {
            title: "Redirects".to_owned(),
            lines,
        })
    }

    pub(crate) fn error_action(&self, at: usize) -> bool {
        let (action, certificate) = {
            let state = self.state.borrow();
            let Response::Failed(error) = &state.current().response else {
                return false;
            };
            let Some(&action) = error.actions.get(at) else {
                return false;
            };
            (action, error.certificate.clone())
        };
        match action {
            Action::EditUrl => self.focus_url(),
            Action::SendAgain => self.send(false),
            Action::ChangeTimeout | Action::ChooseProxy => {
                self.act_on_request("section", SETTINGS_SECTION)
            }
            Action::ViewCertificate => self.ask(Dialog::Card {
                title: "Certificate".to_owned(),
                lines: certificate.unwrap_or_default(),
            }),
            Action::ChooseCertificate => {
                self.ask_certificate();
                true
            }
            Action::TurnOffCheck => {
                let scope = self.scope();
                let mut state = self.state.borrow_mut();
                let tab = state.tab();
                if let Some(origin) = origin(&tab.draft.request, &scope) {
                    tab.draft.local.certificate_off.insert(origin);
                    tab.draft.unsaved |= tab.draft.path.is_none();
                    tab.say(
                        "Certificate checking is off for this request. Send it again.",
                        true,
                    );
                }
                drop(state);
                self.keep_tab_local();
                true
            }
        }
    }
}
