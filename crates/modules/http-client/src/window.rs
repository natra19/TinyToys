//! The HTTP Client window. State is in `state`, what the user does in `actions`, `editing` and
//! `send`, what is shown is pushed by `sync` and `viewing`. Everything outside the window is
//! behind [`desktop::Desktop`]. Nothing here logs a URL, header, body or name.

mod actions;
mod answers;
pub(crate) mod asking;
mod auth_view;
mod bodies;
mod books;
mod captures;
mod cards;
mod certificates;
mod completing;
mod cookie_paste;
mod cookies_view;
mod define;
pub(crate) mod desktop;
mod dragging;
mod editing;
mod env_saving;
mod env_shared;
mod env_sync;
mod env_view;
mod environment_data;
mod exporting;
#[cfg(test)]
pub(crate) mod fake;
mod file_rows;
mod file_trust;
pub(crate) mod forget;
mod history_actions;
mod hover;
mod importing;
mod loading;
mod oauth;
mod oauth_run;
mod opening;
mod paste;
mod preview;
mod request_actions;
mod save_new;
mod saving;
mod send;
mod settings_saving;
mod settings_view;
pub(crate) mod state;
mod sync;
mod sync_collections;
mod sync_request;
mod sync_response;
mod sync_transfer;
mod timeline_view;
mod tree_actions;
mod tree_delete;
mod tree_forms;
mod trusting;
mod typing_keys;
mod use_value;
mod variables;
mod viewing;

#[cfg(test)]
mod audit_file_tests;
#[cfg(test)]
mod audit_limit_tests;
#[cfg(test)]
mod audit_tests;
#[cfg(test)]
mod auth_tests;
#[cfg(test)]
mod body_tests;
#[cfg(test)]
mod cookie_tests;
#[cfg(test)]
mod desktop_session_tests;
#[cfg(test)]
mod drag_tests;
#[cfg(test)]
mod env_tests;
#[cfg(test)]
mod export_tests;
#[cfg(test)]
mod fix_tests;
#[cfg(test)]
mod fix_view_tests;
#[cfg(test)]
mod flight_tests;
#[cfg(test)]
mod http_audit_tests;
#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod oauth_tests;
#[cfg(test)]
mod render_auth_tests;
#[cfg(test)]
mod render_body_tests;
#[cfg(test)]
mod render_collection_tests;
#[cfg(test)]
mod render_env_tests;
#[cfg(test)]
mod render_large_tests;
#[cfg(test)]
mod render_request_tests;
#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod render_transfer_tests;
#[cfg(test)]
mod render_trust_tests;
#[cfg(test)]
mod review_tests;
#[cfg(test)]
mod second_review_file_tests;
#[cfg(test)]
mod second_review_tests;
#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod tab_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tree_scale_tests;
#[cfg(test)]
mod tree_tests;
#[cfg(test)]
mod trust_redirect_tests;
#[cfg(test)]
mod trust_tests;
#[cfg(test)]
mod typing_tests;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use slint::{CloseRequestResponse, ComponentHandle};
use tt_core::settings::HttpClient as Stored;
use tt_core::{Appearance, ModuleContext};
use tt_http::store::local::{LocalStore, Notice};
use tt_ui::{apply_theme, release_modifiers};

use self::desktop::{Desktop, Reply, TimerKind};
use self::state::{Session, State};
use crate::adapters::Dpapi;
use crate::jobs::lane::Job;
use crate::request::{Draft, store_tabs};
use crate::trust::local::{self, Shared};
use crate::ui::{HttpData, HttpWindow, Tokens, ViewerEventKind};
use crate::viewer::Viewer;

pub(crate) const SAVE_FAILED: &str = "Couldn't save the file.";

/// What the module lends the window.
#[derive(Clone)]
pub(crate) struct Services {
    pub(crate) desktop: Rc<dyn Desktop>,
    pub(crate) context: ModuleContext,
    /// Asks the module to close the window; called later, never from inside a callback.
    pub(crate) close: Rc<dyn Fn()>,
}

/// The side to remember of a closing window: a size the screen forced on it does not replace
/// the one asked for.
fn kept(now: u16, placed: Option<u16>, wanted: u16) -> u16 {
    match placed {
        Some(placed) if placed < wanted && now.abs_diff(placed) <= 1 => wanted,
        _ => now,
    }
}

/// The open window. Dropping it cancels every request, stores the tabs and destroys it.
pub(crate) struct OpenWindow {
    inner: Rc<Inner>,
    /// The size asked for.
    wanted: (u16, u16),
}

pub(crate) struct Inner {
    me: std::rc::Weak<Inner>,
    pub(crate) ui: HttpWindow,
    pub(crate) services: Services,
    pub(crate) stored: RefCell<Stored>,
    pub(crate) state: RefCell<State>,
    pub(crate) store: Arc<LocalStore<Dpapi>>,
    pub(crate) viewer: Viewer,
    /// `secrets.bin` and `state.toml`, shared with the disk thread.
    pub(crate) local: Shared,
    models: sync::Models,
    /// What is in the custom method field.
    typed_method: RefCell<String>,
    closed: Cell<bool>,
    /// The open card was opened by the pointer.
    hovered: Cell<bool>,
    /// As the viewer last reported it.
    viewer_height: Cell<f32>,
    /// Numbers clipboard reads, dialogs, jobs and toasts.
    numbers: Cell<u64>,
}

impl OpenWindow {
    pub(crate) fn open(
        services: Services,
        stored: &Stored,
        appearance: &Appearance,
    ) -> Result<Self, slint::PlatformError> {
        let ui = HttpWindow::new()?;
        apply_theme!(&ui, appearance);
        let folder = services.context.paths().http_dir();
        let store = Arc::new(LocalStore::new(folder, Dpapi));
        let inner = Rc::new_cyclic(|me| Inner {
            me: me.clone(),
            models: sync::Models::new(&ui),
            typed_method: RefCell::default(),
            ui,
            services,
            stored: RefCell::new(stored.clone()),
            state: RefCell::default(),
            store,
            viewer: Viewer::new("Response"),
            local: Shared::default(),
            closed: Cell::new(false),
            hovered: Cell::new(false),
            viewer_height: Cell::new(0.0),
            numbers: Cell::new(0),
        });
        {
            let mut state = inner.state.borrow_mut();
            let key = state.next_key();
            state.tabs.push(Session::new(key, Draft::default()));
            state.url_focus = 1;
        }
        inner.wire();
        inner.sync();
        inner.ui.show()?;
        let size = (stored.window_width, stored.window_height);
        inner
            .services
            .desktop
            .present(&inner.ui, size, appearance.dark);
        inner.ui.invoke_focus_url();
        inner.load();
        Ok(Self {
            inner,
            wanted: size,
        })
    }

    pub(crate) fn bring_forward(&self) {
        let window = self.inner.ui.window();
        window.set_minimized(false);
        self.inner.services.desktop.activate(window);
    }

    pub(crate) fn set_appearance(&self, appearance: &Appearance) {
        apply_theme!(&self.inner.ui, appearance);
        self.inner
            .services
            .desktop
            .retheme(&self.inner.ui, appearance.dark);
    }

    pub(crate) fn settings_changed(&self, stored: &Stored) {
        stored.clone_into(&mut self.inner.stored.borrow_mut());
        self.inner.sync();
    }

    pub(crate) fn forget(&self, what: forget::Forget) {
        self.inner.forget(what);
    }

    pub(crate) fn reply(&self, reply: Reply) {
        self.inner.reply(reply);
    }

    /// The size to remember, in logical pixels; `None` while maximized or minimized.
    pub(crate) fn size(&self) -> Option<(u16, u16)> {
        let window = self.inner.ui.window();
        if window.is_maximized() || window.is_minimized() {
            return None;
        }
        let size = window.size().to_logical(window.scale_factor());
        let side = |value: f32, least: u16| (value.round() as u16).max(least);
        let width = side(size.width, *Stored::WINDOW_WIDTH.start());
        let height = side(size.height, *Stored::WINDOW_HEIGHT.start());
        let placed = self.inner.services.desktop.placed();
        Some((
            kept(width, placed.map(|p| p.0), self.wanted.0),
            kept(height, placed.map(|p| p.1), self.wanted.1),
        ))
    }

    #[cfg(test)]
    pub(crate) fn inner(&self) -> Rc<Inner> {
        self.inner.clone()
    }
}

impl Drop for OpenWindow {
    fn drop(&mut self) {
        let inner = &self.inner;
        inner.save_environment_on_close();
        inner.save_settings_on_close();
        inner.closed.set(true);
        // a request thread that waits for an answer is told no by the drop
        {
            let mut state = inner.state.borrow_mut();
            state.questions.clear();
            state.dialog = state::Dialog::None;
        }
        let desktop = &inner.services.desktop;
        let sending = inner
            .state
            .borrow()
            .tabs
            .iter()
            .any(|tab| matches!(tab.response, state::Response::Waiting(_)));
        for tab in &inner.state.borrow().tabs {
            if let state::Response::Waiting(waiting) = &tab.response {
                waiting.cancel.cancel();
            }
            if let Some(signing) = &tab.signing {
                signing.stop();
            }
        }
        desktop.close_dialogs();
        desktop.disarm(TimerKind::Validate);
        desktop.disarm(TimerKind::Elapsed);
        desktop.disarm(TimerKind::Card);
        desktop.disarm(TimerKind::Environment);
        inner.save_tabs();
        desktop.join_requests();
        // the replies that would have saved them are dropped with the window
        if sending {
            local::save_cookies(&inner.store, &inner.local);
        }
        let had_keyboard = desktop.has_keyboard(inner.ui.window());
        release_modifiers(inner.ui.window());
        if let Err(error) = inner.ui.hide() {
            tracing::warn!(%error, "HTTP Client not hidden");
        }
        inner.viewer.set_content(None);
        // closed by a focus change: the keyboard stays where the user put it
        if had_keyboard {
            desktop.return_focus();
        }
    }
}

impl Inner {
    pub(crate) fn number(&self) -> u64 {
        self.numbers.set(self.numbers.get() + 1);
        self.numbers.get()
    }

    /// Runs `work` on this window from a callback or timer, under the module's guard.
    fn run<T: Default>(me: &std::rc::Weak<Self>, work: impl FnOnce(&Self) -> T) -> T {
        let Some(inner) = me.upgrade() else {
            return T::default();
        };
        if inner.closed.get() {
            return T::default();
        }
        let guard = inner.services.context.clone();
        guard.guard(|| work(&inner)).unwrap_or_default()
    }

    fn wire(self: &Rc<Self>) {
        let data = self.ui.global::<HttpData<'_>>();
        let me = self.me.clone();
        data.on_act(move |name, index| Self::run(&me, |w| w.act(&name, index)));
        let me = self.me.clone();
        data.on_edited(move |field, text| Self::run(&me, |w| w.edited(&field, &text)));
        let me = self.me.clone();
        // answered at once: the editor applies it before the next key
        let weak = Rc::downgrade(self);
        data.on_typing(move |field, text, anchor, caret, name| {
            weak.upgrade().map_or_else(Default::default, |me| {
                me.typing_key(&field, &text, anchor, caret, &name)
            })
        });
        data.on_paste_requested(move |field, text, anchor, caret| {
            Self::run(&me, |w| w.paste_requested(&field, &text, anchor, caret));
        });
        let me = self.me.clone();
        data.on_complete(move |key, value, caret, typed| {
            Self::run(&me, |w| w.complete(&key, &value, caret, typed));
        });
        let me = self.me.clone();
        data.on_viewer_event(move |event| {
            Self::run(&me, |w| {
                if event.kind == ViewerEventKind::Geometry {
                    w.viewer_height.set(event.y);
                }
                w.viewer.event(event)
            })
        });
        let me = self.me.clone();
        self.ui
            .on_toast_expired(move || Self::run(&me, |w| w.ui.set_toast("".into())));
        let me = self.me.clone();
        self.ui.window().on_close_requested(move || {
            Self::run(&me, |w| w.close_requested());
            // hidden when it is dropped, while it still has the keyboard to give back
            CloseRequestResponse::KeepWindowShown
        });
        self.wire_viewer();
    }

    /// The window's close button: unsaved environment edits are asked about first.
    fn close_requested(&self) {
        if self.ask_unsaved_environment(None, asking::After::CloseWindow) {
            self.sync();
        } else {
            self.close_later();
        }
    }

    pub(crate) fn close_later(&self) {
        let close = self.services.close.clone();
        slint::Timer::single_shot(std::time::Duration::ZERO, move || close());
    }

    pub(crate) fn toast(&self, text: &str) {
        self.ui.set_toast(text.into());
        self.ui.set_toast_serial(self.number() as i32);
    }

    /// A job for one of the threads whose result comes back to this window.
    pub(crate) fn job<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&Self, T) + Send + 'static,
    ) -> Job {
        let report = self.services.desktop.reporter();
        Box::new(move || {
            let value = work();
            report(Reply::Window(Box::new(move |window| then(window, value))));
        })
    }

    pub(crate) fn file_notice(&self, notice: Option<Notice>) {
        let text = match notice {
            None => return,
            Some(Notice::MovedAside(name)) => {
                format!("Couldn't read {name}. It was renamed to {name}.bad.")
            }
            Some(Notice::SecretsUnreadable) => {
                "Couldn't read your saved secrets. They are left as they are.".to_owned()
            }
            Some(Notice::Unavailable(name)) => {
                format!("Couldn't read {name}. It is left as it is.")
            }
        };
        self.services.context.show_notice(text);
    }

    pub(crate) fn save_tabs(&self) {
        let tabs = {
            let state = self.state.borrow();
            if !state.loaded || state.tabs_blocked {
                return;
            }
            store_tabs(state.tabs.iter().map(|tab| &tab.draft), state.active)
        };
        let store = self.store.clone();
        let report = self.services.desktop.reporter();
        self.services.desktop.disk(Box::new(move || {
            if let Err(error) = store.save_tabs(&tabs) {
                tracing::warn!(%error, "the open tabs were not stored");
                report(Reply::Window(Box::new(|window| {
                    window.services.context.show_notice(SAVE_FAILED);
                })));
            }
        }));
    }

    fn reply(&self, reply: Reply) {
        match reply {
            Reply::Window(work) => work(self),
            Reply::Clipboard { token, clip } => self.pasted(token, clip),
            Reply::Copied(true) => self.toast("Copied"),
            Reply::Copied(false) => self.toast("Couldn't copy. Try again."),
            Reply::Target { token, target } => {
                self.save_to(token, target);
                self.sync();
            }
            Reply::Picked { token, path } => {
                self.picked(token, path);
                self.sync();
            }
            Reply::ForgetFailed => self.services.context.show_notice(forget::FAILED),
            Reply::DialogFailed => {
                self.state.borrow_mut().saving = None;
                self.services.context.show_notice(SAVE_FAILED);
            }
        }
    }
}
