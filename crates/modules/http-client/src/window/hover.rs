//! The variable card that opens when the pointer rests on a variable.

use std::time::Duration;

use super::Inner;
use super::desktop::TimerKind;

const AFTER: Duration = Duration::from_millis(500);

impl Inner {
    /// `hover-var` with the `{{name}}` under the pointer, `hover-end`, and `card-hover`.
    pub(super) fn hover_variable(&self, field: &str, text: &str) -> bool {
        match field {
            "hover-var" => {
                let name = text.trim_start_matches("{{").trim_end_matches("}}").trim();
                let name = name.to_owned();
                self.later(move |window| {
                    window.open_card(Some(name));
                    window.hovered.set(true);
                });
            }
            // a card the pointer opened goes when it leaves, unless it went onto the card
            "hover-end" => self.later(|window| {
                if window.hovered.replace(false) {
                    window.state.borrow_mut().variable = None;
                }
            }),
            "card-hover" => self.services.desktop.disarm(TimerKind::Card),
            _ => return false,
        }
        true
    }

    fn later(&self, work: impl FnOnce(&Inner) + 'static) {
        let me = self.me.clone();
        self.services.desktop.arm(
            TimerKind::Card,
            AFTER,
            Box::new(move || {
                Self::run(&me, move |window| {
                    work(window);
                    window.sync();
                });
            }),
        );
    }
}
