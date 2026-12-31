//! The thumbnail card after a capture: bottom right of the capturing monitor, without taking the
//! focus, gone after 6 s unless hovered or focused.

mod state;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::platform::windows::WindowExtWindows;
use slint::winit_030::winit::window::Theme as TitleTheme;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{CloseRequestResponse, ComponentHandle, PhysicalPosition, Timer, TimerMode};
use tt_core::Appearance;
use tt_ui::{ToolWindow, apply_theme, create_tool_window, release_modifiers};
use tt_win::focus::Target;
use tt_win::window_style::{exclude_from_capture, set_no_activate, set_tool_window, set_topmost};

#[cfg(test)]
pub(crate) use state::PICTURE_HEIGHT;
pub(crate) use state::{
    CARD_WIDTH, Content, Hide, Next, Outcome, STAYS, content, copy_message, corner_place,
    physical_size, picture_height, save_message,
};

use crate::shot::Place;
use crate::ui::{CardWindow, Tokens};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CardEvent {
    Copy,
    Save,
    ChooseFolder,
    Preview,
    Pin,
    Dismiss,
    /// The 6 s are over.
    Expired,
}

/// Everything the card shows.
pub(crate) struct Face {
    pub content: Content,
    pub size: String,
    pub warnings: Vec<&'static str>,
    pub check: String,
    pub thumbnail: slint::Image,
    /// A scrolling capture: it opens in `Preview` rather than `Edit`.
    pub long: bool,
}

struct Timing {
    hide: Hide,
    since: Instant,
    /// A dialog of the card is up.
    held: bool,
}

pub(crate) struct Card {
    window: CardWindow,
    place: Place,
    timing: Rc<RefCell<Timing>>,
    timer: Rc<Timer>,
    events: Rc<dyn Fn(CardEvent)>,
    /// Where the keyboard goes back to.
    previous: Option<Target>,
}

impl Card {
    /// A card that is not shown yet. `events` is called later, never from inside a callback of
    /// the window.
    pub(crate) fn new(
        place: Place,
        appearance: &Appearance,
        events: impl Fn(CardEvent) + 'static,
    ) -> Result<Self, slint::PlatformError> {
        let window = create_tool_window(ToolWindow::Inactive, CardWindow::new)?;
        apply_theme!(&window, appearance);
        let since = Instant::now();
        let card = Self {
            window,
            place,
            timing: Rc::new(RefCell::new(Timing {
                hide: Hide::shown(Duration::ZERO),
                since,
                held: false,
            })),
            timer: Rc::new(Timer::default()),
            events: Rc::new(events),
            previous: None,
        };
        card.wire();
        Ok(card)
    }

    #[cfg(test)]
    pub(crate) fn window(&self) -> &CardWindow {
        &self.window
    }

    pub(crate) fn set_theme(&self, appearance: &Appearance) {
        apply_theme!(&self.window, appearance);
        let title = if appearance.dark {
            TitleTheme::Dark
        } else {
            TitleTheme::Light
        };
        self.window
            .window()
            .with_winit_window(|native| native.set_theme(Some(title)));
    }

    pub(crate) fn update(&self, face: Face) {
        let window = &self.window;
        window.set_headline(face.content.headline.into());
        window.set_ok(face.content.ok);
        window.set_error(face.content.error.into());
        window.set_note(face.content.note.into());
        window.set_show_copy(face.content.show_copy);
        window.set_save_failed(face.content.save_failed);
        window.set_size_text(face.size.into());
        let warnings: Vec<slint::SharedString> =
            face.warnings.into_iter().map(Into::into).collect();
        window.set_warnings(slint::ModelRc::new(slint::VecModel::from(warnings)));
        window.set_check_text(face.check.into());
        window.set_thumbnail(face.thumbnail);
        window.set_long(face.long);
        fit_card(window, self.place);
    }

    /// Shows the card without taking the keyboard.
    pub(crate) fn show(&self) -> Result<(), slint::PlatformError> {
        fit_card(&self.window, self.place);
        place_card(&self.window, self.place);
        self.window.show()?;
        self.restart();
        let place = self.place;
        crate::native::when_made(&self.window, move |window, handle| {
            for result in [
                set_no_activate(handle),
                set_tool_window(handle),
                set_topmost(handle, true),
            ] {
                if let Err(error) = result {
                    tracing::warn!(%error, "the capture card was not styled");
                }
            }
            if let Err(error) = exclude_from_capture(handle) {
                tracing::debug!(%error, "the capture card shows in captures");
            }
            window
                .window()
                .with_winit_window(|native| native.set_skip_taskbar(true));
            fit_card(window, place);
            place_card(window, place);
        });
        Ok(())
    }

    /// Puts it back in its corner: its height follows what it shows.
    pub(crate) fn replace(&self) {
        let weak = self.window.as_weak();
        let place = self.place;
        Timer::single_shot(Duration::ZERO, move || {
            if let Some(window) = weak.upgrade() {
                fit_card(&window, place);
                place_card(&window, place);
            }
        });
    }

    /// "Open the last capture card": the keyboard goes to the card.
    pub(crate) fn focus(&mut self) {
        if self.previous.is_none() {
            self.previous = Target::foreground();
        }
        let Some(handle) = crate::native::handle(self.window.window()) else {
            // just made: once the native window is there
            crate::native::when_made(&self.window, |window, handle| {
                activate(handle);
                window.invoke_grab_focus();
            });
            return;
        };
        activate(handle);
        self.window.invoke_grab_focus();
        self.restart();
    }

    pub(crate) fn handle(&self) -> Option<isize> {
        crate::native::handle(self.window.window())
    }

    /// Keeps the card while a dialog it opened is up.
    pub(crate) fn hold(&self, held: bool) {
        self.timing.borrow_mut().held = held;
        if !held {
            self.restart();
        }
    }

    /// Starts the 6 s over.
    pub(crate) fn restart(&self) {
        {
            let mut timing = self.timing.borrow_mut();
            let now = timing.since.elapsed();
            timing.hide = Hide::shown(now);
        }
        arm(&self.timer, STAYS, &self.window, &self.timing, &self.events);
    }

    fn wire(&self) {
        let window = &self.window;
        let later = |what: CardEvent| {
            let events = Rc::clone(&self.events);
            move || {
                let events = Rc::clone(&events);
                Timer::single_shot(Duration::ZERO, move || events(what));
            }
        };
        window.on_copy(later(CardEvent::Copy));
        window.on_save(later(CardEvent::Save));
        window.on_choose_folder(later(CardEvent::ChooseFolder));
        window.on_preview(later(CardEvent::Preview));
        window.on_pin(later(CardEvent::Pin));
        window.on_dismiss(later(CardEvent::Dismiss));
        let close = later(CardEvent::Dismiss);
        window.window().on_close_requested(move || {
            close();
            CloseRequestResponse::KeepWindowShown
        });
        let weak = window.as_weak();
        let timing = Rc::clone(&self.timing);
        window.on_hover_changed(move || {
            if let Some(window) = weak.upgrade() {
                let mut timing = timing.borrow_mut();
                let now = timing.since.elapsed();
                timing.hide.hover(window.get_hovered(), now);
            }
        });
        // A click gives the card the keyboard: the style that stops showing it from doing so
        // stops the click as well.
        let weak = window.as_weak();
        window.on_pressed_card(move || {
            if let Some(handle) = weak
                .upgrade()
                .and_then(|window| crate::native::handle(window.window()))
            {
                activate(handle);
            }
        });
        // Re-place when Windows changes the monitor's DPI or the layout resizes the window.
        let weak = window.as_weak();
        let place = self.place;
        window.window().on_winit_window_event(move |_, event| {
            if matches!(
                event,
                WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Resized(_)
            ) {
                let weak = weak.clone();
                Timer::single_shot(Duration::ZERO, move || {
                    if let Some(window) = weak.upgrade() {
                        fit_card(&window, place);
                        place_card(&window, place);
                    }
                });
            }
            EventResult::Propagate
        });
    }
}

fn activate(handle: isize) {
    // not winit's `focus_window`: it injects an Alt press that can stay down
    if !Target::from_window(handle).is_some_and(|target| target.activate()) {
        tracing::debug!("the capture card did not get the keyboard");
    }
}

fn arm(
    timer: &Rc<Timer>,
    after: Duration,
    window: &CardWindow,
    timing: &Rc<RefCell<Timing>>,
    events: &Rc<dyn Fn(CardEvent)>,
) {
    let weak = window.as_weak();
    let timing = Rc::clone(timing);
    let events = Rc::clone(events);
    let again = Rc::downgrade(timer);
    timer.start(TimerMode::SingleShot, after, move || {
        let (Some(window), Some(timer)) = (weak.upgrade(), again.upgrade()) else {
            return;
        };
        let next = {
            let mut timing = timing.borrow_mut();
            let focused = timing.held
                || crate::native::handle(window.window())
                    .and_then(Target::from_window)
                    .is_some_and(|target| target.is_foreground());
            let now = timing.since.elapsed();
            timing.hide.poll(focused, now)
        };
        match next {
            Next::Hide => events(CardEvent::Expired),
            Next::Wait(after) => arm(&timer, after, &window, &timing, &events),
        }
    });
}

/// Shrinks the picture first when the work area is too short for the whole card.
fn fit_card(window: &CardWindow, place: Place) {
    let wanted = window.get_wanted_height();
    let current = window.get_picture_height();
    let fitted = picture_height(
        place.work,
        place.dpi,
        wanted,
        current,
        crate::stack::taken(),
    );
    if (fitted - current).abs() >= 1.0 {
        window.set_picture_height(fitted);
    }
}

/// Bottom right of the work area, using the target monitor's scale so it never runs off
/// when moved onto a scaled monitor.
fn place_card(window: &CardWindow, place: Place) {
    if place.work.is_empty() {
        return;
    }
    let wanted_h = window.get_wanted_height().max(1.0);
    let target = physical_size((CARD_WIDTH, wanted_h), place.dpi);
    let actual = window.window().size();
    let size = (target.0.max(actual.width), target.1.max(actual.height));
    let at = corner_place(place.work, place.dpi, size, crate::stack::taken());
    window
        .window()
        .set_position(PhysicalPosition::new(at.x, at.y));
}

/// Gives the keyboard back when this window still has it.
impl Drop for Card {
    fn drop(&mut self) {
        let had_keyboard = self
            .handle()
            .and_then(Target::from_window)
            .is_some_and(|window| window.is_foreground());
        release_modifiers(self.window.window());
        if let Err(error) = self.window.hide() {
            tracing::warn!(%error, "the capture card was not hidden");
        }
        if had_keyboard && let Some(previous) = &self.previous {
            previous.activate();
        }
    }
}
