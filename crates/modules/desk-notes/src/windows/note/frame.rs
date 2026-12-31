//! The native side of a note: where it is, its styles and who has the keyboard.

use std::time::Duration;

use slint::winit_030::winit::event::{Ime, WindowEvent};
use slint::winit_030::winit::keyboard::{KeyCode, PhysicalKey};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{ComponentHandle, PhysicalPosition, PhysicalSize, Timer, TimerMode};
use tt_core::notes::Format;
use tt_core::notes::place::{Rect, STRIP_HEIGHT, scale};
use tt_win::window_style::{Rect as ScreenRect, move_window, window_rect};

use super::Inner;
use crate::windows::ui::Tokens;
use crate::windows::{NoteEvent, native};

/// Slint applies window properties from the event loop; styles and size follow them.
const SETTLE: Duration = Duration::from_millis(40);
/// A drag reports many positions.
const MOVED_AFTER: Duration = Duration::from_millis(200);

impl Inner {
    /// The rectangle the window should have now.
    fn shown_rect(&self) -> Rect {
        let rect = self.rect.get();
        if !self.ui.get_rolled() {
            return rect;
        }
        let dpi = (self.window_scale() * 96.0).round() as u32;
        Rect {
            height: scale(STRIP_HEIGHT, dpi),
            ..rect
        }
    }

    pub(in crate::windows) fn present(&self, activate: bool) -> Result<(), slint::PlatformError> {
        let at = self.shown_rect();
        let window = self.ui.window();
        window.set_position(PhysicalPosition::new(at.x, at.y));
        window.set_size(PhysicalSize::new(
            at.width.max(0) as u32,
            at.height.max(0) as u32,
        ));
        self.watch();
        self.ui.show()?;
        if self.editing() {
            self.ui.invoke_focus_editor();
        } else {
            self.ui.invoke_focus_reading();
        }
        let this = self.this.clone();
        native::when_made(self.ui.clone_strong(), move |ui, handle| {
            native::join_surrogates(ui, handle);
            let Some(inner) = this.upgrade() else {
                return;
            };
            inner.dress();
            // the scale of the window's own monitor is known only now
            inner.apply_rect();
            // the caret can be put in sight only once the text has its size
            if inner.editing() {
                inner.show_text();
            }
            if activate {
                native::activate(ui.window());
            }
        });
        Ok(())
    }

    pub(in crate::windows) fn apply_rect(&self) {
        let at = self.shown_rect();
        self.seen.set(at);
        let Some(handle) = native::handle(self.ui.window()) else {
            return;
        };
        let target = ScreenRect {
            x: at.x,
            y: at.y,
            width: at.width,
            height: at.height,
        };
        if window_rect(handle).is_ok_and(|now| now != target)
            && let Err(error) = move_window(handle, target)
        {
            tracing::warn!(%error, "a note was not placed");
        }
    }

    fn later(&self, run: impl FnOnce(&Inner) + 'static) {
        let this = self.this.clone();
        Timer::single_shot(SETTLE, move || {
            if let Some(inner) = this.upgrade() {
                inner.outbox.run(|| run(&inner));
            }
        });
    }

    pub(in crate::windows) fn apply_rect_later(&self) {
        self.later(Inner::apply_rect);
    }

    pub(in crate::windows) fn dress_later(&self) {
        self.later(Inner::dress);
    }

    fn dress(&self) {
        let appearance = *self.appearance.borrow();
        let tokens = self.ui.global::<Tokens<'_>>();
        let strip = tokens.invoke_note(self.ui.get_note_color()).strip;
        native::dress(self.ui.window(), appearance.dark, strip);
    }

    /// Reports where the user moved or sized the note.
    fn report_rect(&self) {
        let Some(now) =
            native::handle(self.ui.window()).and_then(|handle| window_rect(handle).ok())
        else {
            return;
        };
        let now = Rect {
            x: now.x,
            y: now.y,
            width: now.width,
            height: now.height,
        };
        if now == self.seen.replace(now) || now.width <= 0 || now.height <= 0 {
            return;
        }
        let mut rect = now;
        if self.ui.get_rolled() {
            rect.height = self.rect.get().height;
        }
        if rect != self.rect.replace(rect) {
            self.outbox.send(NoteEvent::Moved(rect));
        }
    }

    fn moving(&self) {
        let this = self.this.clone();
        self.move_timer
            .start(TimerMode::SingleShot, MOVED_AFTER, move || {
                if let Some(inner) = this.upgrade() {
                    inner.outbox.run(|| inner.report_rect());
                }
            });
    }

    pub(in crate::windows) fn got_focus(&self) {
        if !self.focused.replace(true) {
            self.outbox.send(NoteEvent::Focused);
        }
    }

    pub(in crate::windows) fn lost_focus(&self) {
        if self.focused.replace(false) {
            self.stop_editing();
            self.outbox.send(NoteEvent::Blurred);
        }
    }

    fn watch(&self) {
        let this = self.this.clone();
        self.ui.window().on_winit_window_event(move |_, event| {
            let Some(inner) = this.upgrade() else {
                return EventResult::Propagate;
            };
            let mut used = false;
            inner.outbox.run(|| used = inner.list_key(event));
            if used {
                return EventResult::PreventDefault;
            }
            inner.outbox.run(|| inner.window_event(event));
            EventResult::Propagate
        });
    }

    /// Ctrl+Shift+8 and 7 by the key itself: what Slint reports is the shifted character,
    /// which differs between keyboard layouts. True when the key is used up.
    fn list_key(&self, event: &WindowEvent) -> bool {
        let WindowEvent::KeyboardInput { event, .. } = event else {
            return false;
        };
        let held = self.held.get();
        let chord = held.control_key() && held.shift_key() && !held.alt_key();
        if !chord || !event.state.is_pressed() || !self.editing() {
            return false;
        }
        let format = match event.physical_key {
            PhysicalKey::Code(KeyCode::Digit8) => Format::Bulleted,
            PhysicalKey::Code(KeyCode::Digit7) => Format::Numbered,
            _ => return false,
        };
        self.repeating.set(event.repeat);
        self.format(format);
        true
    }

    fn window_event(&self, event: &WindowEvent) {
        match event {
            WindowEvent::Ime(Ime::Preedit(composing, _)) => {
                composing.clone_into(&mut self.composing.borrow_mut());
            }
            WindowEvent::Ime(Ime::Commit(_) | Ime::Disabled) => self.composing.borrow_mut().clear(),
            WindowEvent::Focused(true) => {
                self.close_popup_later();
                self.got_focus();
            }
            // a menu of this note takes the keyboard without the note losing it
            WindowEvent::Focused(false) if self.popup.borrow().is_none() => {
                // not from inside the event: leaving the editor moves the focus
                self.later(|inner| {
                    if inner.popup.borrow().is_none() && !native::is_foreground(inner.ui.window()) {
                        inner.lost_focus();
                    }
                });
            }
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => self.moving(),
            WindowEvent::CursorEntered { .. } => self.ui.set_hovered(true),
            WindowEvent::CursorLeft { .. } => self.ui.set_hovered(false),
            WindowEvent::ModifiersChanged(modifiers) => {
                self.ui.set_ctrl(modifiers.state().control_key());
                self.held.set(modifiers.state());
            }
            _ => {}
        }
    }
}
