//! The Slint windows of the chrome: made when the flow asks for them, placed in physical
//! pixels, kept out of captures, and gone when dropped.

mod bind;
pub(super) mod pickers;
mod shown;
#[cfg(test)]
pub(crate) mod tests;
mod tips;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Timer, TimerMode};
use tt_core::Appearance;
use tt_ui::{ToolWindow, apply_theme, create_tool_window};

use self::bind::{act, keys};
pub(super) use self::bind::{
    set_annotate, set_popup, set_selection, set_setup, set_strip, set_text_box,
};
use self::pickers::{ScreenPickerState, WindowPickerState};
use self::shown::{Home, Shown, keep_in_work_live, move_to, reveal};
use super::engine::Windows;
use tt_core::capture::Rect;

use crate::annotate::{Controls, Panel as Chooser, TextBox};
use crate::flow::{Input, Monitor};
use crate::native::OnScreen;
use crate::overlay::Event;
use crate::record::Choices;
use crate::toolbar::{Anchor, Bar, Chrome, Panel, Strip, beside, over, place_strip};
use crate::ui::{
    AnnotatePopupWindow, AnnotateWindow, CountdownWindow, DelayWindow, DiscardWindow, PanelWindow,
    RecordSetupWindow, ScreenPickerWindow, SelectionWindow, StripWindow, TextWindow, TipWindow,
    Tokens, WindowPickerWindow,
};

pub(super) type Send = Rc<dyn Fn(Event)>;

/// Physical pixels of a logical size on a monitor.
fn physical(width: f32, height: f32, monitor: Monitor) -> (u32, u32) {
    let scale = monitor.dpi as f32 / 96.0;
    (
        (width * scale).round() as u32,
        (height * scale).round() as u32,
    )
}

macro_rules! natural {
    ($window:expr, $monitor:expr) => {
        physical(
            $window.get_natural_width(),
            $window.get_natural_height(),
            $monitor,
        )
    };
}

/// Makes a window of the chrome: a tool window, themed, with tooltips.
macro_rules! window {
    ($self:ident, $type:ty, $kind:expr) => {
        match create_tool_window($kind, <$type>::new) {
            Ok(window) => {
                apply_theme!(&window, &$self.theme);
                $self.tips(&window);
                Some(window)
            }
            Err(error) => {
                tracing::warn!(%error, "a capture window was not made");
                None
            }
        }
    };
}

/// Logical pixels between the drawing bar and its popup.
const POPUP_GAP: f32 = 6.0;

/// Above the bar at the trigger (`trigger.0` from the bar's left, `trigger.1` the gap), below it
/// where there is no room, and on the work area.
fn popup_at(bar: Rect, trigger: (u32, u32), size: (u32, u32), work: Rect) -> Rect {
    let gap = i64::from(trigger.1);
    let above = bar.top() - gap - i64::from(size.1);
    let top = if above >= work.top() {
        above
    } else {
        bar.bottom() + gap
    };
    let left = bar.left() + i64::from(trigger.0);
    Rect::from_edges(left, top, left + i64::from(size.0), top + i64::from(size.1))
        .clamped_into(work)
}

type Slot<T, M> = Option<Shown<T, M>>;

enum BarWindow {
    Selected(Shown<SelectionWindow, (Anchor, bool)>),
    Record(Shown<RecordSetupWindow, (Anchor, Choices, bool)>),
    Annotate(Shown<AnnotateWindow, (Anchor, Controls)>),
}

pub(super) struct Chromes {
    pub(super) theme: Appearance,
    pub(super) send: Send,
    strip: Slot<StripWindow, (Strip, Rc<std::cell::Cell<Rect>>)>,
    delay: Slot<DelayWindow, Monitor>,
    bar: Option<BarWindow>,
    /// The work area the bar and its popup stay in: that of the selection's current monitor.
    bar_work: Rc<std::cell::Cell<Rect>>,
    /// The styles or the colour mixer, above the drawing bar.
    popup: Slot<AnnotatePopupWindow, (Anchor, Controls)>,
    panel: Slot<PanelWindow, Panel>,
    text: Slot<TextWindow, TextBox>,
    dialog: Slot<DiscardWindow, Anchor>,
    screen_picker: Slot<ScreenPickerWindow, ScreenPickerState>,
    window_picker: Slot<WindowPickerWindow, Rc<RefCell<WindowPickerState>>>,
    countdown: Slot<CountdownWindow, ()>,
    countdown_escape: Option<crate::countdown::EscapeKey>,
    tick: Timer,
    home: Home,
    pub(super) tip: Rc<std::cell::RefCell<Option<OnScreen<TipWindow>>>>,
}

impl Drop for Chromes {
    fn drop(&mut self) {
        self.hide_tip();
    }
}

impl Chromes {
    pub(super) fn new(theme: Appearance, send: Send) -> Self {
        Self {
            theme,
            send,
            strip: None,
            delay: None,
            bar: None,
            bar_work: Rc::default(),
            popup: None,
            panel: None,
            text: None,
            dialog: None,
            screen_picker: None,
            window_picker: None,
            countdown: None,
            countdown_escape: None,
            tick: Timer::default(),
            home: Home::default(),
            tip: Rc::default(),
        }
    }

    fn show_strip(&mut self, strip: Option<Strip>) {
        let Some(strip) = strip else {
            self.strip = None;
            return;
        };
        if self.strip.is_none() {
            let work = Rc::new(std::cell::Cell::new(strip.monitor.work));
            self.strip = window!(self, StripWindow, ToolWindow::Inactive).map(|window| {
                window.on_act(act(&self.send));
                window.on_key(keys(&self.send));
                Shown {
                    window,
                    model: (strip, Rc::clone(&work)),
                    home: self.home.clone(),
                }
            });
            if let Some(shown) = &self.strip {
                set_strip(&shown.window, &strip);
                let at = place_strip(&strip, natural!(shown.window, strip.monitor));
                keep_in_work_live(&shown.window, work);
                reveal(&shown.window, at, &self.send);
            }
        } else if let Some(shown) = &mut self.strip {
            shown.model.1.set(strip.monitor.work);
            set_strip(&shown.window, &strip);
            let at = place_strip(&strip, natural!(shown.window, strip.monitor));
            move_to(shown.window.window(), at);
            shown.model.0 = strip;
        }
    }

    fn show_delay(&mut self, monitor: Option<Monitor>) {
        match monitor {
            None => self.delay = None,
            Some(monitor) if self.delay.as_ref().is_none_or(|d| d.model != monitor) => {
                self.delay = window!(self, DelayWindow, ToolWindow::Inactive).map(|window| {
                    window.on_act(act(&self.send));
                    window.on_key(keys(&self.send));
                    let size = natural!(window, monitor);
                    let strip = self.strip.as_ref().map(|s| {
                        let window = s.window.window();
                        (window.position(), window.size())
                    });
                    let anchor = Anchor {
                        rect: monitor.bounds,
                        monitor,
                    };
                    let mut at = over(&anchor, size);
                    if let Some((position, strip)) = strip {
                        at.origin.y = position.y.saturating_add(strip.height as i32);
                    }
                    reveal(&window, at, &self.send);
                    Shown {
                        window,
                        model: monitor,
                        home: self.home.clone(),
                    }
                });
            }
            Some(_) => {}
        }
    }

    fn show_bar(&mut self, bar: Option<Bar>) {
        if !matches!(bar, Some(Bar::Annotate(..))) {
            self.popup = None;
        }
        if let Some(Bar::Selected(anchor, _) | Bar::Record(anchor, ..) | Bar::Annotate(anchor, _)) =
            &bar
        {
            self.bar_work.set(anchor.monitor.work);
        }
        match bar {
            None => {
                self.bar = None;
                self.hide_tip();
            }
            Some(Bar::Selected(anchor, record_allowed)) => {
                self.show_selection(anchor, record_allowed)
            }
            Some(Bar::Record(anchor, choices, video)) => self.show_setup(anchor, choices, video),
            Some(Bar::Annotate(anchor, controls)) => self.show_annotate(anchor, controls),
        }
    }

    fn show_selection(&mut self, anchor: Anchor, record_allowed: bool) {
        if let Some(BarWindow::Selected(shown)) = &mut self.bar {
            if shown.model != (anchor, record_allowed) {
                set_selection(&shown.window, record_allowed);
                let at = beside(&anchor, natural!(shown.window, anchor.monitor));
                move_to(shown.window.window(), at);
                shown.model = (anchor, record_allowed);
            }
            return;
        }
        self.hide_tip();
        self.bar = window!(self, SelectionWindow, ToolWindow::Inactive).map(|window| {
            window.on_act(act(&self.send));
            window.on_key(keys(&self.send));
            set_selection(&window, record_allowed);
            let at = beside(&anchor, natural!(window, anchor.monitor));
            keep_in_work_live(&window, Rc::clone(&self.bar_work));
            reveal(&window, at, &self.send);
            BarWindow::Selected(Shown {
                window,
                model: (anchor, record_allowed),
                home: self.home.clone(),
            })
        });
    }

    fn show_setup(&mut self, anchor: Anchor, choices: Choices, video: bool) {
        if let Some(BarWindow::Record(shown)) = &mut self.bar {
            if shown.model != (anchor, choices, video) {
                set_setup(&shown.window, choices, video);
                let at = beside(&anchor, natural!(shown.window, anchor.monitor));
                move_to(shown.window.window(), at);
                shown.model = (anchor, choices, video);
            }
            return;
        }
        self.hide_tip();
        self.bar = window!(self, RecordSetupWindow, ToolWindow::Inactive).map(|window| {
            window.on_act(act(&self.send));
            window.on_key(keys(&self.send));
            set_setup(&window, choices, video);
            let at = beside(&anchor, natural!(window, anchor.monitor));
            keep_in_work_live(&window, Rc::clone(&self.bar_work));
            reveal(&window, at, &self.send);
            BarWindow::Record(Shown {
                window,
                model: (anchor, choices, video),
                home: self.home.clone(),
            })
        });
    }

    fn show_annotate(&mut self, anchor: Anchor, controls: Controls) {
        if let Some(BarWindow::Annotate(shown)) = &mut self.bar {
            if shown.model != (anchor, controls) {
                set_annotate(&shown.window, &controls);
                let at = beside(&anchor, natural!(shown.window, anchor.monitor));
                move_to(shown.window.window(), at);
                shown.model = (anchor, controls);
            }
        } else {
            self.hide_tip();
            self.bar = window!(self, AnnotateWindow, ToolWindow::Inactive).map(|window| {
                window.on_act(act(&self.send));
                window.on_key(keys(&self.send));
                set_annotate(&window, &controls);
                let at = beside(&anchor, natural!(window, anchor.monitor));
                keep_in_work_live(&window, Rc::clone(&self.bar_work));
                reveal(&window, at, &self.send);
                BarWindow::Annotate(Shown {
                    window,
                    model: (anchor, controls),
                    home: self.home.clone(),
                })
            });
        }
        self.show_popup(anchor, controls);
    }

    /// A window of its own size, so that the picture beside it keeps the pointer.
    fn show_popup(&mut self, anchor: Anchor, controls: Controls) {
        let Some(BarWindow::Annotate(bar)) = &self.bar else {
            return;
        };
        if controls.panel == Chooser::Closed {
            self.popup = None;
            return;
        }
        let monitor = anchor.monitor;
        let trigger = physical(bar.window.get_trigger_x(), POPUP_GAP, monitor);
        let under = beside(&anchor, natural!(bar.window, monitor));
        let place = |size| popup_at(under, trigger, size, monitor.work);
        if let Some(shown) = &mut self.popup {
            if shown.model != (anchor, controls) {
                set_popup(&shown.window, &controls);
                let at = place(natural!(shown.window, monitor));
                shown
                    .window
                    .window()
                    .set_size(slint::PhysicalSize::new(at.width, at.height));
                move_to(shown.window.window(), at);
                shown.model = (anchor, controls);
            }
            return;
        }
        self.popup = window!(self, AnnotatePopupWindow, ToolWindow::Inactive).map(|window| {
            window.on_act(act(&self.send));
            window.on_key(keys(&self.send));
            set_popup(&window, &controls);
            let at = place(natural!(window, monitor));
            keep_in_work_live(&window, Rc::clone(&self.bar_work));
            reveal(&window, at, &self.send);
            crate::native::when_made(&window, |_, handle| {
                if let Err(error) = tt_win::thumbnail::round_corners(handle) {
                    tracing::debug!(%error, "a capture popup keeps square corners");
                }
            });
            Shown {
                window,
                model: (anchor, controls),
                home: self.home.clone(),
            }
        });
    }

    fn show_panel(&mut self, panel: Option<Panel>) {
        match panel {
            None => self.panel = None,
            Some(panel) if self.panel.as_ref().is_none_or(|p| p.model != panel) => {
                self.panel = window!(self, PanelWindow, ToolWindow::Inactive).map(|window| {
                    window.set_heading(panel.title.into());
                    window.set_body(panel.body.into());
                    let at = over(&panel.over, natural!(window, panel.over.monitor));
                    reveal(&window, at, &self.send);
                    Shown {
                        window,
                        model: panel,
                        home: self.home.clone(),
                    }
                });
            }
            Some(_) => {}
        }
    }

    fn show_text(&mut self, text: Option<&TextBox>) {
        let Some(text) = text else {
            if let Some(shown) = self.text.take() {
                tt_ui::release_modifiers(shown.window.window());
            }
            return;
        };
        // The window keeps what is typed: only a new box is set up.
        if self
            .text
            .as_ref()
            .is_some_and(|t| t.model.serial == text.serial)
        {
            return;
        }
        self.text = window!(self, TextWindow, ToolWindow::Active).map(|window| {
            set_text_box(&window, text);
            let send = self.send.clone();
            window.on_typed(move |typed| {
                send(Event::Input(Input::Text(typed.into())));
            });
            window.on_act(act(&self.send));
            let outside = act(&self.send);
            window.on_outside(move || outside("text-done".into()));
            window
                .window()
                .set_size(slint::PhysicalSize::new(text.rect.width, text.rect.height));
            reveal(&window, text.rect, &self.send);
            focus_text(&window);
            Shown {
                window,
                model: text.clone(),
                home: self.home.clone(),
            }
        });
    }

    fn show_dialog(&mut self, anchor: Option<Anchor>) {
        match anchor {
            None => self.dialog = None,
            Some(anchor) if self.dialog.is_none() => {
                self.dialog = window!(self, DiscardWindow, ToolWindow::Inactive).map(|window| {
                    window.on_act(act(&self.send));
                    window.on_key(keys(&self.send));
                    let at = over(&anchor, natural!(window, anchor.monitor));
                    reveal(&window, at, &self.send);
                    Shown {
                        window,
                        model: anchor,
                        home: self.home.clone(),
                    }
                });
            }
            Some(_) => {}
        }
    }
}

/// Activates the box and puts the caret into it, once the native window exists.
fn focus_text(window: &TextWindow) {
    crate::native::when_made(window, |window, handle| {
        if let Some(target) = tt_win::focus::Target::from_window(handle) {
            target.activate();
        }
        window.invoke_focus_text();
    });
}

impl Windows for Chromes {
    fn show(&mut self, chrome: &Chrome) {
        self.show_strip(chrome.strip);
        self.show_delay(chrome.delay_menu);
        self.show_bar(chrome.bar);
        self.show_panel(chrome.panel);
        self.show_text(chrome.text.as_ref());
        self.show_dialog(chrome.dialog);
        self.show_screen_picker(chrome.screen_picker.clone());
        self.show_window_picker(chrome.window_picker.clone());
    }

    fn handles(&self) -> Vec<isize> {
        use crate::native::handle;
        let bar = self.bar.as_ref().map(|bar| match bar {
            BarWindow::Selected(s) => s.window.window(),
            BarWindow::Record(s) => s.window.window(),
            BarWindow::Annotate(s) => s.window.window(),
        });
        let tip = self.tip.borrow();
        [
            self.strip.as_ref().map(|s| s.window.window()),
            self.delay.as_ref().map(|s| s.window.window()),
            bar,
            self.popup.as_ref().map(|s| s.window.window()),
            self.panel.as_ref().map(|s| s.window.window()),
            self.text.as_ref().map(|s| s.window.window()),
            self.dialog.as_ref().map(|s| s.window.window()),
            self.screen_picker.as_ref().map(|s| s.window.window()),
            self.window_picker.as_ref().map(|s| s.window.window()),
            tip.as_ref().map(|t| t.window()),
        ]
        .into_iter()
        .flatten()
        .filter_map(handle)
        .collect()
    }

    fn set_home(&mut self, overlay: isize) {
        self.home.set(overlay);
    }

    fn countdown(&mut self, left: Option<(u32, Monitor)>) {
        let Some((seconds, monitor)) = left else {
            self.tick.stop();
            self.countdown_escape = None;
            self.countdown = None;
            return;
        };
        if self.countdown.is_none() {
            let cancel_click = act(&self.send);
            self.countdown = window!(self, CountdownWindow, ToolWindow::Inactive).map(|window| {
                window.on_cancelled(move || cancel_click("close".into()));
                crate::countdown::paint(
                    &window,
                    seconds,
                    "Click to cancel",
                    monitor.dpi,
                    &self.theme,
                );
                let anchor = Anchor {
                    rect: monitor.work,
                    monitor,
                };
                let at = over(&anchor, natural!(window, monitor));
                reveal(&window, at, &self.send);
                Shown {
                    window,
                    model: (),
                    home: self.home.clone(),
                }
            });
            if let Some(shown) = &self.countdown {
                let weak = shown.window.as_weak();
                self.countdown_escape = crate::countdown::EscapeKey::hold(move || {
                    let _ = weak.upgrade_in_event_loop(|window| window.invoke_cancelled());
                });
            }
            let send = self.send.clone();
            self.tick
                .start(TimerMode::Repeated, Duration::from_secs(1), move || {
                    send(Event::Tick);
                });
            return;
        }
        if let Some(shown) = &self.countdown {
            crate::countdown::paint(
                &shown.window,
                seconds,
                "Click to cancel",
                monitor.dpi,
                &self.theme,
            );
        }
    }

    fn focus(&mut self) {
        use crate::native::handle;
        let window = match (&self.dialog, &self.bar) {
            (Some(dialog), _) => {
                dialog.window.invoke_focus_keep();
                Some(dialog.window.window())
            }
            (None, Some(BarWindow::Selected(s))) => {
                s.window.invoke_focus_bar();
                Some(s.window.window())
            }
            (None, Some(BarWindow::Record(s))) => {
                s.window.invoke_focus_bar();
                Some(s.window.window())
            }
            (None, Some(BarWindow::Annotate(s))) => {
                s.window.invoke_focus_bar();
                Some(s.window.window())
            }
            (None, None) => {
                if let Some(picker) = &self.window_picker {
                    picker.window.invoke_focus_filter();
                    Some(picker.window.window())
                } else if let Some(picker) = &self.screen_picker {
                    picker.window.invoke_focus_panel();
                    Some(picker.window.window())
                } else {
                    self.strip.as_ref().map(|s| s.window.window())
                }
            }
        };
        if let Some(target) = window
            .and_then(handle)
            .and_then(tt_win::focus::Target::from_window)
        {
            target.activate();
        }
    }

    fn finish_composition(&mut self) -> bool {
        let Some(shown) = &self.text else {
            return false;
        };
        if !shown.window.get_composing() {
            return false;
        }
        if let Some(handle) = crate::native::handle(shown.window.window()) {
            tt_win::text_input::complete_composition(handle);
        }
        true
    }
}

#[cfg(test)]
mod popup_tests {
    use super::*;

    #[test]
    fn the_popup_is_above_the_bar_and_flips_at_the_top() {
        let work = Rect::from_edges(0, 0, 1000, 800);
        let bar = Rect::from_edges(100, 600, 700, 690);
        let at = popup_at(bar, (5, 6), (356, 200), work);
        assert_eq!(at, Rect::from_edges(105, 394, 461, 594));
        let high = Rect::from_edges(800, 10, 1000, 100);
        let at = popup_at(high, (5, 6), (356, 200), work);
        assert_eq!(at, Rect::from_edges(644, 106, 1000, 306));
    }
}
