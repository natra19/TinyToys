//! The window, its state and the way events leave the popup.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::{Rc, Weak};
use std::time::Duration;

use slint::platform::Key as SlintKey;
use slint::{CloseRequestResponse, ComponentHandle, SharedString, Timer};
use tt_core::Appearance;
use tt_ui::{ToolWindow, apply_theme, create_tool_window, release_modifiers};

use super::state::{History, Key, State, View};
use super::ui::{PasteWindow, PopupView, Tokens};
use super::view::Models;
use super::{CloseReason, Current, PopupError, PopupEvent};

/// History that is read faster than this shows no "reading" message.
const SLOW_AFTER: Duration = Duration::from_millis(150);

type Handler = Box<dyn Fn(PopupEvent)>;

pub(super) struct Shared {
    window: PasteWindow,
    models: Models,
    state: RefCell<State>,
    handler: Handler,
    /// Events waiting for the event loop to deliver them.
    queue: RefCell<VecDeque<PopupEvent>>,
    closed: Cell<bool>,
    destroyed: Cell<bool>,
    /// A paste was asked for; a second one must not follow.
    pasted: Cell<bool>,
    slow_timer: Timer,
    this: Weak<Shared>,
}

impl Shared {
    pub(super) fn new(
        current: Current,
        appearance: &Appearance,
        handler: Handler,
    ) -> Result<Rc<Self>, PopupError> {
        // no taskbar button from the first frame
        let window = create_tool_window(ToolWindow::Active, PasteWindow::new)?;
        // before the first frame, so that it is never drawn in the wrong theme
        apply_theme!(&window, appearance);
        super::fonts::add_han_fallbacks();
        let models = Models::new(&window);
        let shared = Rc::new_cyclic(|this| Shared {
            window,
            models,
            state: RefCell::new(State::new(current)),
            handler,
            queue: RefCell::default(),
            closed: Cell::new(false),
            destroyed: Cell::new(false),
            pasted: Cell::new(false),
            slow_timer: Timer::default(),
            this: this.clone(),
        });
        shared.wire();
        shared.change(|_| {});
        Ok(shared)
    }

    pub(super) fn component(&self) -> &PasteWindow {
        &self.window
    }

    /// The window has the keyboard.
    pub(super) fn focused(&self) {
        self.act(State::focused);
    }

    /// The user did something: the popup no longer changes its view by itself.
    pub(super) fn touched(&self) {
        // never taken while Slint calls back; skipping is better than a panic in a window event
        if let Ok(mut state) = self.state.try_borrow_mut() {
            state.touch();
        }
    }

    /// The chosen item is gone and the popup stays: another choice may follow.
    pub(super) fn allow_another_paste(&self) {
        self.pasted.set(false);
    }

    /// Runs one of the popup's own callbacks; a panic closes the popup instead of the app.
    fn contained(&self, run: impl FnOnce()) {
        if catch_unwind(AssertUnwindSafe(run)).is_err() {
            tracing::error!("the paste popup failed");
            self.close(CloseReason::NoFocus);
        }
    }

    /// Gives the keys to the field or list of the view. Needs a shown window.
    pub(super) fn grab_focus(&self) {
        self.window.invoke_grab_focus();
    }

    pub(super) fn window(&self) -> &slint::Window {
        self.window.window()
    }

    /// Changes the state, redraws and asks for the preview if the selection moved.
    pub(super) fn change(&self, run: impl FnOnce(&mut State)) {
        self.act(|state| {
            run(state);
            Vec::new()
        });
    }

    fn act(&self, run: impl FnOnce(&mut State) -> Vec<PopupEvent>) {
        if self.closed.get() {
            return;
        }
        let (events, view_changed) = {
            let mut state = self.state.borrow_mut();
            let before = (state.view, state.has_filter());
            let mut events = run(&mut state);
            events.extend(state.sync_preview());
            (events, before != (state.view, state.has_filter()))
        };
        // no borrow is held while Slint reacts: it may call straight back
        self.models.render(&self.window, &self.state.borrow());
        if view_changed {
            self.window.invoke_grab_focus();
        }
        self.watch_loading();
        for event in events {
            match event {
                PopupEvent::Closed(reason) => self.close(reason),
                PopupEvent::Paste(_) if self.pasted.replace(true) => {}
                event => self.send(event),
            }
        }
    }

    fn watch_loading(&self) {
        let waiting = {
            let state = self.state.borrow();
            state.view == View::History && matches!(state.history, History::Loading) && !state.slow
        };
        if !waiting {
            self.slow_timer.stop();
        } else if !self.slow_timer.running() {
            let this = self.this.clone();
            self.slow_timer
                .start(slint::TimerMode::SingleShot, SLOW_AFTER, move || {
                    if let Some(shared) = this.upgrade() {
                        shared.contained(|| shared.change(|state| state.slow = true));
                    }
                });
        }
    }

    /// Delivered from the event loop, so that the engine can call back and drop the popup.
    fn send(&self, event: PopupEvent) {
        let first = self.queue.borrow().is_empty();
        self.queue.borrow_mut().push_back(event);
        if !first {
            return;
        }
        let this = self.this.clone();
        Timer::single_shot(Duration::ZERO, move || {
            // the strong reference keeps the queue alive while the engine drops the popup
            let Some(shared) = this.upgrade() else {
                return;
            };
            loop {
                let next = shared.queue.borrow_mut().pop_front();
                match next {
                    Some(event) if !shared.destroyed.get() => {
                        shared.contained(|| (shared.handler)(event));
                    }
                    _ => break,
                }
            }
        });
    }

    /// Hides the window and reports it, once.
    pub(super) fn close(&self, reason: CloseReason) {
        self.close_with(PopupEvent::Closed(reason));
    }

    /// Hides the window and sends `event` once, preventing any later paste or close.
    fn close_with(&self, event: PopupEvent) {
        if self.closed.replace(true) {
            return;
        }
        self.slow_timer.stop();
        release_modifiers(self.window.window());
        if let Err(error) = self.window.hide() {
            tracing::warn!(%error, "popup not hidden");
        }
        self.send(event);
    }

    pub(super) fn is_closed(&self) -> bool {
        self.closed.get()
    }

    /// The owner dropped the popup: nothing is reported any more.
    pub(super) fn destroy(&self) {
        self.destroyed.set(true);
        if !self.closed.replace(true) {
            release_modifiers(self.window.window());
            if let Err(error) = self.window.hide() {
                tracing::warn!(%error, "popup not hidden");
            }
        }
    }

    fn wire(&self) {
        let window = &self.window;
        let this = self.this.clone();
        let with = move |run: &dyn Fn(&Shared)| {
            if let Some(shared) = this.upgrade() {
                shared.contained(|| run(&shared));
            }
        };
        let w = with.clone();
        window.on_filter_edited(move |text| {
            w(&|s| {
                s.touched();
                s.change(|state| state.filter_changed(&text));
            });
        });
        let w = with.clone();
        window.on_row_clicked(move |at| {
            w(&|s| {
                s.touched();
                s.act(|state| state.paste(at.try_into().unwrap_or(usize::MAX)));
            });
        });
        let w = with.clone();
        window.on_chevron_clicked(move |at| {
            w(&|s| {
                s.touched();
                s.act(|state| state.toggle(at.try_into().unwrap_or(usize::MAX)));
            });
        });
        let w = with.clone();
        window.on_tab_clicked(move |tab| {
            let view = if tab == PopupView::History {
                View::History
            } else {
                View::Current
            };
            w(&|s| {
                s.touched();
                s.act(|state| state.show_view(view));
            });
        });
        let w = with.clone();
        window.on_clear_clicked(move || {
            w(&|s| {
                s.touched();
                s.act(State::clear_collection);
            });
        });
        let w = with.clone();
        window.on_settings_clicked(move || {
            w(&|s| {
                s.touched();
                s.send(PopupEvent::OpenClipboardSettings);
            });
        });
        let w = with.clone();
        window.on_app_settings_clicked(move || {
            w(&|s| {
                s.touched();
                s.close_with(PopupEvent::OpenAppSettings);
            });
        });
        let this = self.this.clone();
        window.on_key(move |text, ctrl, other, cursor, anchor| {
            let mut used = false;
            if let Some(s) = this.upgrade() {
                s.contained(|| used = s.on_key(&text, ctrl, other, (cursor, anchor)));
            }
            used
        });
        let this = self.this.clone();
        window.window().on_close_requested(move || {
            if let Some(shared) = this.upgrade() {
                shared.close(CloseReason::Escape);
            }
            CloseRequestResponse::HideWindow
        });
    }

    /// True when the key is used up.
    fn on_key(&self, text: &SharedString, ctrl: bool, other: bool, caret: (i32, i32)) -> bool {
        // a modifier alone is not yet doing something: the hotkey's keys may still be down
        if !is_modifier(text) {
            self.touched();
        }
        let length = self.state.borrow().filter.len();
        let at_end = usize::try_from(caret.0).is_ok_and(|at| at >= length) && caret.0 == caret.1;
        let Some(key) = key_of(text, ctrl, other, at_end) else {
            return false;
        };
        let mut used = false;
        self.act(|state| {
            let events = state.key(key);
            used = events.is_some();
            events.unwrap_or_default()
        });
        used
    }
}

fn is_modifier(text: &str) -> bool {
    [
        SlintKey::Shift,
        SlintKey::ShiftR,
        SlintKey::Control,
        SlintKey::ControlR,
        SlintKey::Alt,
        SlintKey::AltGr,
        SlintKey::Meta,
        SlintKey::MetaR,
    ]
    .into_iter()
    .any(|key| text == SharedString::from(key).as_str())
}

fn key_of(text: &str, ctrl: bool, other: bool, caret_at_end: bool) -> Option<Key> {
    let is = |key: SlintKey| text == SharedString::from(key).as_str();
    if is(SlintKey::Tab) || is(SlintKey::Backtab) {
        return Some(Key::Tab);
    }
    if is(SlintKey::Escape) {
        return Some(Key::Escape);
    }
    if ctrl && !other && is(SlintKey::Backspace) {
        return Some(Key::ClearShortcut);
    }
    if ctrl || other {
        return None;
    }
    if is(SlintKey::UpArrow) {
        Some(Key::Up)
    } else if is(SlintKey::DownArrow) {
        Some(Key::Down)
    } else if is(SlintKey::LeftArrow) {
        Some(Key::Left)
    } else if is(SlintKey::RightArrow) {
        Some(Key::Right { caret_at_end })
    } else if is(SlintKey::Return) {
        Some(Key::Enter)
    } else {
        let mut chars = text.chars();
        match (chars.next()?.to_digit(10), chars.next()) {
            (Some(digit @ 1..=9), None) => Some(Key::Digit(digit as usize)),
            _ => None,
        }
    }
}
