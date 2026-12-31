//! Import from Start on request: adds what the layout lacks, as one step that Undo reverts.

use tt_core::quick_access::{Item, text};

use super::Session;

impl Session {
    /// The settings page asked for an import with the popup just opened.
    pub(crate) fn import_when_loaded(&self) {
        self.import_asked.set(true);
        self.import_if_asked();
    }

    pub(super) fn import_if_asked(&self) {
        // the first import brings the same apps
        let ready = self.state.borrow().as_ref().is_some_and(|s| !s.importing);
        if ready && self.import_asked.replace(false) {
            self.import();
        }
    }

    /// Reads Start's pins on a worker; [`imported`](Self::imported) follows.
    pub(super) fn import(&self) {
        let writable = self.read_only.get().is_none();
        let idle = self.state.borrow().as_ref().is_some_and(|s| !s.importing);
        let Some(inner) = self.inner.upgrade().filter(|_| writable && idle) else {
            return;
        };
        self.say("");
        self.change(|state| state.importing = true);
        let (shell, relay, id) = (inner.desktop.shell(), inner.relay(), self.id);
        inner.desktop.spawn(Box::new(move || {
            let pins = shell.start_pins();
            relay(Box::new(move |inner| {
                if let Some(session) = inner.session_of(id) {
                    session.imported(pins.unwrap_or_default());
                }
            }));
        }));
    }

    fn imported(&self, pins: Vec<Item>) {
        let found = !pins.is_empty();
        let added = self.change(|state| {
            state.importing = false;
            state.editor.import(pins)
        });
        let Some(added) = added else {
            return;
        };
        tracing::info!(count = added, "imported from Start");
        if added > 0 {
            return self.edited(Some(text::imported(added)));
        }
        let message = if found {
            text::ALL_IMPORTED
        } else {
            text::NOTHING_TO_IMPORT
        };
        self.say(message);
        self.refocus();
    }
}
