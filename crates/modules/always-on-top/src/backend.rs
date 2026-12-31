//! What the module needs from Windows, behind a trait so that tests use a fake.

use tt_win::pins::{BorderStyle, Candidate, Pins};

pub(crate) trait Backend: 'static {
    /// The window the hotkey would act on.
    fn candidate(&self) -> Option<Candidate>;
    fn pin(&self, window: isize);
    fn unpin(&self, window: isize);
    fn set_style(&self, style: BorderStyle);
    fn sound(&self);
    /// Unpins everything and removes borders and hooks.
    fn stop(self);
}

impl Backend for Pins {
    fn candidate(&self) -> Option<Candidate> {
        tt_win::pins::candidate()
    }

    fn pin(&self, window: isize) {
        Pins::pin(self, window);
    }

    fn unpin(&self, window: isize) {
        Pins::unpin(self, window);
    }

    fn set_style(&self, style: BorderStyle) {
        Pins::set_style(self, style);
    }

    fn sound(&self) {
        tt_win::sound::notify();
    }

    fn stop(self) {
        Pins::stop(self);
    }
}
