//! Carrying out what the session asks for.

use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Timer, TimerMode};
use tt_core::switcher::{Effect, Event, SwitchFailure, text};
use tt_ui::release_modifiers;
use tt_win::windows_list::WindowState;

use super::{Inner, Opening};
use crate::ui::SwitcherData;

/// The closing fade: 80 ms in steps of one frame.
const FADE_STEPS: u8 = 5;
const FADE_STEP: Duration = Duration::from_millis(16);

impl Inner {
    pub(super) fn run(self: &Rc<Self>, opening: &Rc<Opening>, effect: Effect) {
        match effect {
            Effect::TakeFocus => self.take_focus(opening),
            Effect::RetryFocus(after) => {
                let retry = self.later(opening, |inner, opening| inner.take_focus(opening));
                opening
                    .retry_timer
                    .start(TimerMode::SingleShot, after, retry);
            }
            Effect::StartPaintTimer(after) => {
                let paint = self.later(opening, |inner, opening| {
                    inner.feed(opening, Event::PaintDelayElapsed);
                });
                opening
                    .paint_timer
                    .start(TimerMode::SingleShot, after, paint);
            }
            Effect::Paint => self.reveal(opening),
            Effect::FocusSearch => opening.ui.invoke_focus_search(),
            Effect::Refresh => self.render(opening),
            Effect::Switch(window) => self.switch(opening, window),
            Effect::RestoreOriginal => {
                if opening.original != 0 && !self.system.activate(opening.original) {
                    tracing::debug!("the original window did not come back");
                }
            }
            Effect::Close => self.close(opening),
            Effect::CouldNotOpen => self.host.notice(text::COULD_NOT_OPEN),
        }
    }

    /// A callback for a timer or the window that does nothing once the opening is gone.
    pub(super) fn later(
        self: &Rc<Self>,
        opening: &Rc<Opening>,
        run: impl Fn(&Rc<Self>, &Rc<Opening>) + 'static,
    ) -> impl Fn() + 'static {
        let inner = Rc::downgrade(self);
        let opening = Rc::downgrade(opening);
        move || {
            if let (Some(inner), Some(opening)) = (inner.upgrade(), opening.upgrade()) {
                inner.guard(|inner| run(inner, &opening));
            }
        }
    }

    fn take_focus(self: &Rc<Self>, opening: &Rc<Opening>) {
        // without a native window yet `ready` comes and does it
        let Some(handle) = opening.handle.get() else {
            return;
        };
        let now = self.system.now();
        let event = if self.system.activate(handle) {
            Event::FocusGained {
                held: self.system.held(),
                now,
            }
        } else {
            tracing::debug!("the switcher did not get the focus");
            Event::FocusMissing { now }
        };
        self.feed(opening, event);
    }

    pub(super) fn reveal(self: &Rc<Self>, opening: &Rc<Opening>) {
        let Some(handle) = opening.handle.get() else {
            return;
        };
        if !opening.session.borrow().painted() || opening.revealed.replace(true) {
            return;
        }
        opening.ui.global::<SwitcherData<'_>>().set_entered(true);
        self.system.reveal(handle, opening.at);
        self.render(opening);
    }

    pub(super) fn render(self: &Rc<Self>, opening: &Rc<Opening>) {
        let wish = opening
            .view
            .borrow_mut()
            .render(&opening.ui, &opening.session.borrow());
        // nothing is registered for a window that is not painted
        let wish = wish.filter(|_| opening.revealed.get());
        let settled = self.later(opening, |inner, opening| inner.show_preview(opening));
        let now = opening
            .preview
            .borrow_mut()
            .update(wish, opening.motion, settled);
        if now {
            self.show_preview(opening);
        }
        self.mark_preview(opening);
    }

    pub(super) fn show_preview(self: &Rc<Self>, opening: &Rc<Opening>) {
        let wish = opening.preview.borrow().wish();
        let (Some(wish), Some(handle)) = (wish, opening.handle.get()) else {
            return;
        };
        opening.preview.borrow_mut().clear();
        let scale = opening.ui.window().scale_factor();
        let made = self.system.preview(handle, wish.window, wish.area, scale);
        opening.preview.borrow_mut().show(made);
        self.mark_preview(opening);
    }

    fn mark_preview(&self, opening: &Opening) {
        let live = opening.preview.borrow().is_live();
        opening
            .ui
            .global::<SwitcherData<'_>>()
            .set_preview_live(live);
    }

    /// Activates the target while our window is still up.
    fn switch(self: &Rc<Self>, opening: &Rc<Opening>, window: isize) {
        let found = opening
            .session
            .borrow()
            .list()
            .window(window)
            .map(|(_, w)| (w.pid, w.elevated));
        let (state, elevated) = match found {
            Some((pid, elevated)) => (self.system.state(window, pid), elevated),
            None => (WindowState::Gone, false),
        };
        let failure = match state {
            WindowState::Gone => Some(SwitchFailure::Closed),
            WindowState::Hung => Some(SwitchFailure::NotResponding),
            WindowState::Ready if self.system.activate(window) => None,
            // the slow reading may not have told yet
            WindowState::Ready if elevated || self.system.is_elevated(window) => {
                Some(SwitchFailure::Elevated)
            }
            WindowState::Ready => Some(SwitchFailure::Other),
        };
        tracing::debug!(?failure, painted = opening.revealed.get(), "switch");
        let event = failure.map_or(Event::Switched, Event::SwitchFailed);
        self.feed(opening, event);
    }

    pub(super) fn close(self: &Rc<Self>, opening: &Rc<Opening>) {
        let ours = |current: &Option<Rc<Opening>>| {
            current.as_ref().is_some_and(|c| Rc::ptr_eq(c, opening))
        };
        if !ours(&self.current.borrow()) {
            return;
        }
        self.current.borrow_mut().take();
        opening.paint_timer.stop();
        opening.retry_timer.stop();
        // the thumbnail goes at once
        opening.preview.borrow_mut().release();
        self.mark_preview(opening);
        match opening.handle.get() {
            Some(handle) if opening.revealed.get() && opening.motion => {
                self.fade(opening.clone(), handle, 1);
            }
            _ => self.dispose_later(opening.clone()),
        }
    }

    fn fade(self: &Rc<Self>, opening: Rc<Opening>, handle: isize, step: u8) {
        if step >= FADE_STEPS {
            self.dispose_later(opening);
            return;
        }
        let left = u16::from(FADE_STEPS - step) * 255 / u16::from(FADE_STEPS);
        self.system
            .set_alpha(handle, u8::try_from(left).unwrap_or(u8::MAX));
        let inner = self.clone();
        Timer::single_shot(FADE_STEP, move || inner.fade(opening, handle, step + 1));
    }

    /// Hides and drops the window; never from inside one of its own callbacks.
    pub(super) fn dispose_later(&self, opening: Rc<Opening>) {
        Timer::single_shot(Duration::ZERO, move || {
            release_modifiers(opening.ui.window());
            if let Err(error) = opening.ui.hide() {
                tracing::warn!(%error, "switcher not hidden");
            }
            drop(opening);
        });
    }
}
