//! Carrying out what the session asks for.

mod previews;

use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Timer, TimerMode};
use tt_core::settings::SwitcherLayout;
use tt_core::switcher::{Effect, Event, MOTION_FRAME_MS, SwitchFailure, text};
use tt_ui::release_modifiers;
use tt_win::windows_list::WindowState;

use super::opening::deliver;
use super::{Inner, Opening};
use crate::preview::ColumnWish;
use crate::ui::SwitcherData;
use crate::view::RenderWishes;

/// The closing fade: 80 ms in steps of one frame.
const FADE_STEPS: u8 = 5;
const FADE_STEP: Duration = Duration::from_millis(16);
/// Hover dwell before a slim column opens wide in the `Columns` layout.
const COLUMN_HOVER_OPEN: Duration = Duration::from_millis(80);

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
            Effect::Switch(window) => self.switch(opening, window, None),
            Effect::SwitchTab { window, tab } => self.switch(opening, window, Some(tab)),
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
        let from_hover = opening.from_hover.replace(false);
        // Until a key is used, a late icon or tab list must not undo what the pointer opened.
        let pointer = opening.pointer_pos.get().is_some();
        opening.view.borrow_mut().set_pointer_driven(pointer);
        let mode = opening.view.borrow().layout_mode();
        let is_columns = mode == SwitcherLayout::Columns;
        let is_folded = matches!(mode, SwitcherLayout::List | SwitcherLayout::Compact);

        if is_columns {
            let selected_app = {
                let session = opening.session.borrow();
                let shown = session.view();
                session
                    .selected()
                    .and_then(|id| shown.position(id))
                    .and_then(|(c, _)| shown.columns.get(c))
                    .map(|c| c.app)
            };
            if from_hover {
                let current_open = opening.view.borrow().open_app();
                if selected_app == current_open {
                    opening.column_open_timer.stop();
                } else if let Some(target_app) = selected_app {
                    let open_now = self.later(opening, move |inner, opening| {
                        opening.view.borrow_mut().set_open_app(Some(target_app));
                        opening.from_hover.set(false);
                        inner.render(opening);
                    });
                    opening.column_open_timer.start(
                        TimerMode::SingleShot,
                        COLUMN_HOVER_OPEN,
                        open_now,
                    );
                }
            } else if !pointer {
                opening.column_open_timer.stop();
                opening.view.borrow_mut().set_open_app(selected_app);
            }
        } else if is_folded {
            let (shown, selected_app, multi_window, on_app_line, searching) = {
                let session = opening.session.borrow();
                let shown = session.view();
                let col = session
                    .selected()
                    .and_then(|id| shown.position(id))
                    .map(|(c, _)| c);
                let app = col.and_then(|c| shown.columns.get(c)).map(|c| c.app);
                let multi = col
                    .and_then(|c| shown.columns.get(c))
                    .is_some_and(|c| c.windows.len() >= 2);
                (
                    shown,
                    app,
                    multi,
                    session.on_app_line(),
                    !session.query().is_empty(),
                )
            };
            if searching {
                opening.column_open_timer.stop();
                opening.view.borrow_mut().set_only_unfolded(None);
            } else if from_hover {
                if let Some(target_app) = selected_app {
                    if !multi_window || opening.view.borrow().is_app_unfolded(target_app) {
                        opening.column_open_timer.stop();
                        opening
                            .view
                            .borrow_mut()
                            .hover_keep_above(target_app, &shown);
                    } else {
                        let unfold_now = self.later(opening, move |inner, opening| {
                            let shown = opening.session.borrow().view();
                            opening
                                .view
                                .borrow_mut()
                                .hover_unfold_app(target_app, &shown);
                            opening.from_hover.set(false);
                            inner.render(opening);
                        });
                        opening.column_open_timer.start(
                            TimerMode::SingleShot,
                            COLUMN_HOVER_OPEN,
                            unfold_now,
                        );
                    }
                }
            } else if !pointer {
                opening.column_open_timer.stop();
                let target = (!on_app_line && multi_window)
                    .then_some(selected_app)
                    .flatten();
                opening.view.borrow_mut().set_only_unfolded(target);
            }
        }

        let now = self.system.now();
        let wishes = opening
            .view
            .borrow_mut()
            .render(&opening.ui, &opening.session.borrow(), now);
        if is_columns {
            let (first_row, (first_col, top_count, bottom_count)) = {
                let view = opening.view.borrow();
                (view.wide_first_row(), view.column_bands())
            };
            let mut session = opening.session.borrow_mut();
            session.set_column_first_row(first_row);
            session.set_column_bands(first_col, top_count, bottom_count);
        }

        match wishes {
            RenderWishes::Columns(col_wishes) => {
                let settled = self.later(opening, |inner, opening| {
                    inner.on_columns_preview_ready(opening);
                });
                let ready = opening.preview.borrow_mut().prepare_columns(
                    opening.revealed.get(),
                    opening.motion,
                    settled,
                );
                let crossfading = if ready {
                    self.sync_columns_thumbnails(opening, &col_wishes, now)
                } else {
                    self.mark_preview(opening);
                    false
                };
                self.update_columns_motion_timer(opening, now, crossfading);
            }
            RenderWishes::SingleOrGrid(wishes) => {
                opening.motion_timer.stop();
                // nothing is registered for a window that is not painted
                let wishes = if opening.revealed.get() {
                    wishes
                } else {
                    Vec::new()
                };
                let settled = self.later(opening, |inner, opening| inner.show_preview(opening));
                let sync_now = opening.preview.borrow_mut().update(
                    wishes,
                    opening.motion,
                    from_hover,
                    settled,
                );
                if sync_now {
                    self.show_preview(opening);
                }
                self.mark_preview(opening);
            }
        }

        if opening.view.borrow().has_unentered_tabs() {
            let reveal_tabs = self.later(opening, |_inner, opening| {
                opening.view.borrow_mut().reveal_pending_tabs();
            });
            opening.tab_reveal_timer.start(
                TimerMode::SingleShot,
                Duration::from_millis(1),
                reveal_tabs,
            );
        }

        // Schedule background tab reads after resting on a supported window (never at
        // opening, never while searching, never in Thumbnails, never when show_tabs is off).
        self.sync_tab_reads(opening);
    }

    /// Flushes any tabs deferred to protect a resting pointer; returns `true` when anything
    /// was applied to the session.
    pub(super) fn flush_deferred_tabs(&self, opening: &Rc<Opening>) -> bool {
        let deferred = opening.tabs.borrow_mut().take_deferred();
        if deferred.is_empty() {
            return false;
        }
        let mut changed = false;
        for (window, read_tabs) in deferred {
            let core_tabs = read_tabs.to_core();
            opening.tabs.borrow_mut().store_raw(window, read_tabs);
            if opening
                .session
                .borrow_mut()
                .set_window_tabs(window, core_tabs)
            {
                changed = true;
            }
        }
        changed
    }

    pub(super) fn start_next_tab_read(self: &Rc<Self>, opening: &Rc<Opening>) {
        let on_retry = self.later(opening, |inner, opening| {
            inner.start_next_tab_read(opening);
        });
        opening
            .tabs
            .borrow_mut()
            .start_next(&*self.system, || deliver(opening), on_retry);
    }

    fn sync_tab_reads(self: &Rc<Self>, opening: &Rc<Opening>) {
        let mode = opening.view.borrow().layout_mode();
        let (searching, selected_win, active_app, app_windows) = {
            let session = opening.session.borrow();
            let searching = !session.query().is_empty();
            let shown = session.view();
            let selected = session.selected();
            let sel_col = selected.and_then(|id| shown.position(id)).map(|(c, _)| c);
            let target_app = match mode {
                SwitcherLayout::Columns => opening.view.borrow().open_app(),
                SwitcherLayout::List | SwitcherLayout::Compact => {
                    if session.on_app_line() {
                        None
                    } else {
                        sel_col.and_then(|c| shown.columns.get(c)).map(|c| c.app)
                    }
                }
                SwitcherLayout::Thumbnails => None,
            };
            let windows = target_app
                .and_then(|app| shown.columns.iter().find(|c| c.app == app))
                .map(|c| c.windows.clone())
                .unwrap_or_default();
            (searching, selected, target_app, windows)
        };
        let on_dwell = self.later(opening, |inner, opening| {
            inner.start_next_tab_read(opening);
        });
        opening.tabs.borrow_mut().sync_target(
            opening.revealed.get(),
            searching,
            selected_win,
            active_app,
            &app_windows,
            on_dwell,
        );
    }

    /// Activates the target while our window is still up. When `tab` is `Some`, triggers
    /// background tab activation after the window is in front without waiting for it.
    fn switch(self: &Rc<Self>, opening: &Rc<Opening>, window: isize, tab: Option<usize>) {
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
        let tab_token = if failure.is_none() {
            tab.and_then(|tab_index| opening.tabs.borrow().token_for(window, tab_index))
        } else {
            None
        };
        if let Some(token) = tab_token {
            // Cancel any in-flight tab read on this process before firing select_tab so the
            // read yields its slot promptly for the waiting switch.
            opening.tabs.borrow_mut().cancel_reads();
            self.system.select_tab(window, token);
        }
        tracing::debug!(
            ?failure,
            painted = opening.revealed.get(),
            has_tab = tab.is_some(),
            "switch"
        );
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
        opening.column_open_timer.stop();
        opening.tab_reveal_timer.stop();
        opening.motion_timer.stop();
        opening.tabs.borrow_mut().cancel_all();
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
