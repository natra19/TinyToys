//! [`ZonesHost`] as the window implements it.

use std::rc::Weak;
use std::time::Duration;

use jiff::Timestamp;
use slint::ComponentHandle;
use slint::Timer;
use tt_core::settings;

use super::zones::ZonesHost;
use super::{Inner, Run};

/// What the Time zones tab reaches the window through.
pub(super) struct Host(pub(super) Weak<Inner>);

impl ZonesHost for Host {
    fn run(&self, work: &mut dyn FnMut()) {
        if let Some(inner) = self.0.upgrade() {
            inner.services.context.guard(work);
        }
    }

    fn now(&self) -> Timestamp {
        self.0
            .upgrade()
            .map_or(Timestamp::UNIX_EPOCH, |w| w.services.desktop.now())
    }

    fn local_zone(&self) -> jiff::tz::TimeZone {
        self.0
            .upgrade()
            .map_or(jiff::tz::TimeZone::UTC, |w| w.services.desktop.local_zone())
    }

    fn has_keyboard(&self) -> bool {
        self.0
            .upgrade()
            .is_some_and(|w| w.services.desktop.has_keyboard(w.ui.window()))
    }

    fn copy(&self, text: String) {
        if let Some(inner) = self.0.upgrade() {
            inner.copy(text);
        }
    }

    fn toast(&self, text: &str, action: &str) {
        if let Some(inner) = self.0.upgrade() {
            inner.toast(text, action);
        }
    }

    fn change(&self, edit: Box<dyn FnOnce(&mut settings::Converter)>) {
        if let Some(inner) = self.0.upgrade() {
            inner
                .services
                .context
                .edit_settings(move |settings| edit(&mut settings.converter));
        }
    }

    fn retime(&self) {
        // later: the panel is borrowed while it asks
        let run = Run(self.0.clone());
        Timer::single_shot(Duration::ZERO, move || run.run(|w| w.retime()));
    }
}
