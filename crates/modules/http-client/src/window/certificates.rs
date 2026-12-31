//! `Choose certificate`: the certificates of the Windows store that have a private key, and the
//! one this PC uses for a request and origin. Nothing of it goes into a file of a collection.

use super::Inner;
use super::asking::{Form, FormKind, Place};
use super::state::Dialog;
use crate::request::prepare::origin;
use crate::response::errors::date_text;
use crate::trust::text;

pub(crate) const NONE_FOUND: &str = "No certificates with a private key. To add a .pfx file, \
                                     double-click it and follow Windows.";

impl Inner {
    /// Reads the store off the UI thread, then shows the list.
    pub(crate) fn ask_certificate(&self) {
        let scope = self.scope();
        let (tab, found) = {
            let state = self.state.borrow();
            let tab = state.current();
            (tab.key, origin(&tab.draft.request, &scope))
        };
        let Some(origin) = found else {
            if let Some(tab) = self.state.borrow_mut().by_key(tab) {
                tab.say("Enter the URL first.", true);
            }
            return;
        };
        let list = self.services.desktop.certificates();
        let job = self.job(list, move |window, listed| {
            window.show_certificates(tab, origin, listed);
        });
        self.services.desktop.run(job);
    }

    fn show_certificates(
        &self,
        tab: u64,
        origin: String,
        listed: std::io::Result<Vec<tt_win::cert_store::ClientCertificate>>,
    ) {
        let found: Vec<_> = match listed {
            Ok(all) => all.into_iter().filter(|c| c.has_private_key).collect(),
            Err(error) => {
                tracing::warn!(%error, "certificate store not read");
                if let Some(tab) = self.state.borrow_mut().by_key(tab) {
                    tab.say("Couldn't read the certificates of Windows.", true);
                }
                self.sync();
                return;
            }
        };
        {
            let mut state = self.state.borrow_mut();
            let current = state.current().key == tab;
            // the user went elsewhere meanwhile
            if !current || !matches!(state.dialog, Dialog::None) {
                return;
            }
            if found.is_empty() {
                state.tab().say(NONE_FOUND, true);
            } else {
                let kind = FormKind::Certificate {
                    tab,
                    origin: origin.clone(),
                };
                let mut form = Form::new(kind, "Choose certificate", "Choose");
                form.choices = found
                    .iter()
                    .map(|certificate| {
                        let line = format!(
                            "{} · by {} · until {}",
                            text::name(&certificate.subject),
                            text::name(&certificate.issuer),
                            date_text(&certificate.not_after),
                        );
                        (line, Place::Certificate(certificate.thumbprint.clone()))
                    })
                    .collect();
                form.note = "The choice stays on this PC.".to_owned();
                for (line, place) in &form.choices {
                    if let Place::Certificate(thumbprint) = place {
                        state
                            .certificate_names
                            .insert(thumbprint.clone(), line.clone());
                    }
                }
                state.dialog = Dialog::Form(form);
            }
        }
        self.sync();
    }

    pub(crate) fn choose_certificate(&self, tab: u64, origin: &str, thumbprint: &str) {
        {
            let mut state = self.state.borrow_mut();
            let Some(tab) = state.by_key(tab) else { return };
            tab.draft
                .local
                .client_certificates
                .insert(origin.to_owned(), thumbprint.to_owned());
            tab.draft.unsaved |= tab.draft.path.is_none();
            tab.message.clear();
        }
        self.keep_tab_local();
    }

    /// What the Auth tab says about the chosen one.
    pub(crate) fn certificate_shown(&self, chosen: Option<&String>) -> String {
        let Some(thumbprint) = chosen else {
            return "None chosen.".to_owned();
        };
        let names = &self.state.borrow().certificate_names;
        names.get(thumbprint).cloned().unwrap_or_else(|| {
            let start: String = thumbprint.chars().take(16).collect();
            format!("Chosen: {start}…")
        })
    }
}
