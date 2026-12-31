//! What the settings page withdraws: stored secrets, allowed hosts and files, certificate
//! exceptions.

use tt_http::store::local::LocalStore;

use super::Inner;
use crate::adapters::Dpapi;

/// Said also with no window open: what was to be withdrawn is still there.
pub(crate) const FAILED: &str = "Couldn't forget it. The stored data is as it was.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Forget {
    Secrets,
    Allowed,
    CertificateExceptions,
}

/// With no window open: straight in the files. `false` if something could not be written.
pub(crate) fn forget_stored(store: &LocalStore<Dpapi>, what: Forget) -> bool {
    match what {
        Forget::Secrets | Forget::Allowed => {
            let mut secrets = store.load_secrets().value;
            if what == Forget::Secrets {
                secrets.forget_secrets();
            } else {
                secrets.forget_trust();
            }
            store.save_secrets(&secrets).is_ok()
        }
        Forget::CertificateExceptions => {
            let mut state = store.load_state().value;
            state.forget_certificate_exceptions();
            let saved = store.save_state(&state).is_ok();
            // unsaved requests keep theirs in the tabs
            let mut tabs = store.load_tabs().value;
            for tab in &mut tabs.tabs {
                tab.local.certificate_off.clear();
            }
            store.save_tabs(&tabs).is_ok() && saved
        }
    }
}

impl Inner {
    pub(crate) fn forget(&self, what: Forget) {
        if !self.state.borrow().loaded {
            self.state.borrow_mut().forget_later.push(what);
            return;
        }
        {
            let mut held = self.local.lock();
            match what {
                // what is kept until closing is forgotten like what is stored
                Forget::Secrets => {
                    held.secrets.forget_secrets();
                    held.session.forget_secrets();
                }
                Forget::Allowed => {
                    held.secrets.forget_trust();
                    held.session.forget_trust();
                }
                Forget::CertificateExceptions => held.state.forget_certificate_exceptions(),
            }
        }
        if what == Forget::Allowed {
            self.state.borrow_mut().chosen_files.clear();
        }
        if what == Forget::CertificateExceptions {
            for tab in &mut self.state.borrow_mut().tabs {
                tab.draft.local.certificate_off.clear();
            }
            self.save_tabs();
        }
        self.save_local();
        self.sync();
    }
}
