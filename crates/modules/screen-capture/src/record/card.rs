//! The card of a saved recording: where the capture card would be, gone after 6 s unless
//! hovered or focused.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{CloseRequestResponse, ComponentHandle, PhysicalPosition, Timer, TimerMode};
use tt_core::Appearance;
use tt_core::capture::Picture;
use tt_ui::{ToolWindow, apply_theme, create_tool_window, release_modifiers};
use tt_win::focus::Target;

use super::session::Saved;
use super::text;
use crate::card::{CARD_WIDTH, Hide, Next, STAYS, corner_place, physical_size, picture_height};
use crate::shot::Place;
use crate::ui::{RecordCardWindow, Tokens};

/// A GIF has no `Trim`.
pub(crate) fn is_mp4(path: &std::path::Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mp4"))
}

/// A saved recording, ready to be shown.
#[derive(Clone)]
pub(crate) struct Clip {
    pub saved: Saved,
    pub place: Place,
    /// The area as it looked when `Record` was pressed.
    pub picture: Option<Picture>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipEvent {
    Play,
    Copy,
    Folder,
    Trim,
    Dismiss,
}

/// What the card does with the file.
pub(crate) trait Files {
    fn play(&self, path: &std::path::Path) -> bool;
    fn show_folder(&self, path: &std::path::Path) -> bool;
    /// Puts the file on the clipboard. Called off the UI thread.
    fn copy(&self) -> fn(PathBuf) -> bool;
}

pub(crate) struct LiveFiles;

impl Files for LiveFiles {
    fn play(&self, path: &std::path::Path) -> bool {
        // our own `.mp4`: Windows opens it in the player the user chose
        path.to_str()
            .is_some_and(|path| tt_win::shell::open_url(path).is_ok())
    }

    fn show_folder(&self, path: &std::path::Path) -> bool {
        tt_win::shell::reveal_in_explorer(path).is_ok()
    }

    fn copy(&self) -> fn(PathBuf) -> bool {
        |path| {
            use tt_win::clipboard::{Item, Privacy, Retention, write};
            write(
                vec![Item::Files(vec![path])],
                Retention::Normal,
                &Privacy::default(),
                None,
                Duration::from_secs(2),
            )
            .is_ok()
        }
    }
}

pub(crate) const PLAY_FAILED: &str = "Couldn\u{2019}t open the recording.";
pub(crate) const FOLDER_FAILED: &str = "Couldn\u{2019}t show the folder.";
pub(crate) const COPY_FAILED: &str = "Clipboard is busy. Try again.";

type Events = Rc<dyn Fn(ClipEvent)>;

struct Timing {
    hide: Hide,
    since: Instant,
}

pub(crate) struct ClipCard {
    window: RecordCardWindow,
    place: Place,
    timing: Rc<RefCell<Timing>>,
    timer: Rc<Timer>,
    /// Where the keyboard goes back to.
    previous: Option<Target>,
}

pub(crate) fn fill(window: &RecordCardWindow, clip: &Clip) {
    let saved = &clip.saved;
    let info = format!(
        "{} \u{b7} {}",
        text::length(saved.duration),
        text::size(saved.bytes)
    );
    window.set_info(info.into());
    window.set_path(text::short_path(&saved.path).into());
    window.set_trimmable(is_mp4(&saved.path));
    let warnings: Vec<slint::SharedString> = saved.warnings.iter().map(|w| (*w).into()).collect();
    window.set_warnings(slint::ModelRc::new(slint::VecModel::from(warnings)));
    if let Some(picture) = &clip.picture {
        window.set_thumbnail(crate::output::resample::image(
            picture.width(),
            picture.height(),
            picture.bgra(),
        ));
    }
}

impl ClipCard {
    /// Shows the card without taking the keyboard. `events` is called later, never from
    /// inside a callback of the window.
    pub(crate) fn show(
        clip: &Clip,
        appearance: &Appearance,
        events: impl Fn(ClipEvent) + 'static,
    ) -> Result<Self, slint::PlatformError> {
        let window = create_tool_window(ToolWindow::Inactive, RecordCardWindow::new)?;
        apply_theme!(&window, appearance);
        fill(&window, clip);
        let card = Self {
            window,
            place: clip.place,
            timing: Rc::new(RefCell::new(Timing {
                hide: Hide::shown(Duration::ZERO),
                since: Instant::now(),
            })),
            timer: Rc::new(Timer::default()),
            previous: Target::foreground(),
        };
        let events: Events = Rc::new(events);
        card.wire(&events);
        fit_clip(&card.window, card.place);
        place_clip(&card.window, card.place);
        card.window.show()?;
        arm(&card.timer, STAYS, &card.window, &card.timing, &events);
        let place = card.place;
        crate::native::when_made(&card.window, move |window, handle| {
            use tt_win::window_style::{
                exclude_from_capture, set_no_activate, set_tool_window, set_topmost,
            };
            let styled = set_no_activate(handle)
                .and_then(|()| set_tool_window(handle))
                .and_then(|()| set_topmost(handle, true))
                .and_then(|()| exclude_from_capture(handle));
            if let Err(error) = styled {
                tracing::debug!(%error, "the recording card keeps its defaults");
            }
            fit_clip(window, place);
            place_clip(window, place);
        });
        Ok(card)
    }

    pub(crate) fn set_theme(&self, appearance: &Appearance) {
        apply_theme!(&self.window, appearance);
    }

    pub(crate) fn set_error(&self, text: &str) {
        self.window.set_error(text.into());
        let weak = self.window.as_weak();
        let place = self.place;
        Timer::single_shot(Duration::ZERO, move || {
            if let Some(window) = weak.upgrade() {
                fit_clip(&window, place);
                place_clip(&window, place);
            }
        });
    }

    /// Back in its corner, above whatever is there now.
    fn replace(&self) {
        fit_clip(&self.window, self.place);
        place_clip(&self.window, self.place);
    }

    pub(crate) fn slint_window(&self) -> slint::Weak<RecordCardWindow> {
        self.window.as_weak()
    }

    fn wire(&self, events: &Events) {
        let window = &self.window;
        let later = |what: ClipEvent| {
            let events = Rc::clone(events);
            move || {
                let events = Rc::clone(&events);
                Timer::single_shot(Duration::ZERO, move || events(what));
            }
        };
        window.on_play(later(ClipEvent::Play));
        window.on_copy(later(ClipEvent::Copy));
        window.on_folder(later(ClipEvent::Folder));
        window.on_dismiss(later(ClipEvent::Dismiss));
        window.on_trim(later(ClipEvent::Trim));
        let close = later(ClipEvent::Dismiss);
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
        let weak = window.as_weak();
        window.on_pressed_card(move || {
            let Some(window) = weak.upgrade() else {
                return;
            };
            // not winit's `focus_window`: it injects an Alt press that can stay down
            let target = crate::native::handle(window.window()).and_then(Target::from_window);
            if target.is_some_and(|target| target.activate()) {
                window.invoke_grab_focus();
            }
        });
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
                        fit_clip(&window, place);
                        place_clip(&window, place);
                    }
                });
            }
            EventResult::Propagate
        });
    }
}

fn arm(
    timer: &Rc<Timer>,
    after: Duration,
    window: &RecordCardWindow,
    timing: &Rc<RefCell<Timing>>,
    events: &Events,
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
            let focused = crate::native::handle(window.window())
                .and_then(Target::from_window)
                .is_some_and(|target| target.is_foreground());
            let now = timing.since.elapsed();
            timing.hide.poll(focused, now)
        };
        match next {
            Next::Hide => events(ClipEvent::Dismiss),
            Next::Wait(after) => arm(&timer, after, &window, &timing, &events),
        }
    });
}

fn fit_clip(window: &RecordCardWindow, place: Place) {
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

fn place_clip(window: &RecordCardWindow, place: Place) {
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

/// Bottom right of the work area, `above` physical pixels higher, sized for `place.dpi`.
pub(crate) fn corner(window: &slint::Window, logical: (f32, f32), place: Place, above: u32) {
    if place.work.is_empty() {
        return;
    }
    let target = physical_size(logical, place.dpi);
    let actual = window.size();
    let size = (target.0.max(actual.width), target.1.max(actual.height));
    let at = corner_place(place.work, place.dpi, size, above);
    window.set_position(PhysicalPosition::new(at.x, at.y));
}

impl Drop for ClipCard {
    fn drop(&mut self) {
        let had_keyboard = crate::native::handle(self.window.window())
            .and_then(Target::from_window)
            .is_some_and(|window| window.is_foreground());
        release_modifiers(self.window.window());
        if let Err(error) = self.window.hide() {
            tracing::warn!(%error, "the recording card was not hidden");
        }
        if had_keyboard && let Some(previous) = &self.previous {
            previous.activate();
        }
    }
}

/// The card of the newest recording, if one is up.
pub(crate) struct Shelf {
    files: Rc<dyn Files>,
    shown: Rc<RefCell<Option<(ClipCard, PathBuf)>>>,
    trim: Rc<RefCell<Option<Trim>>>,
}

/// Opens the trim window for the recording of a card; `false` when it did not.
type Trim = Rc<dyn Fn(Clip) -> bool>;

/// Gives the card to the trim window: it goes when one opens, and stays when none does.
fn hand_over<C>(card: C, open: impl FnOnce() -> bool) -> Option<C> {
    (!open()).then_some(card)
}

impl Default for Shelf {
    fn default() -> Self {
        Self::new(Rc::new(LiveFiles))
    }
}

/// What a button of the card does. `false` when the card goes.
pub(crate) fn act(
    event: ClipEvent,
    files: &dyn Files,
    path: &std::path::Path,
) -> Result<bool, &'static str> {
    match event {
        ClipEvent::Play if files.play(path) => Ok(false),
        ClipEvent::Play => Err(PLAY_FAILED),
        ClipEvent::Folder if files.show_folder(path) => Ok(false),
        ClipEvent::Folder => Err(FOLDER_FAILED),
        // the file is copied off the UI thread, by the shelf
        ClipEvent::Copy => Ok(true),
        // the window is opened by the shelf's owner
        ClipEvent::Trim | ClipEvent::Dismiss => Ok(false),
    }
}

impl Shelf {
    pub(crate) fn new(files: Rc<dyn Files>) -> Self {
        Self {
            files,
            shown: Rc::default(),
            trim: Rc::default(),
        }
    }

    pub(crate) fn on_trim(&self, open: impl Fn(Clip) -> bool + 'static) {
        *self.trim.borrow_mut() = Some(Rc::new(open));
    }

    pub(crate) fn show(&self, clip: &Clip, appearance: &Appearance) {
        self.clear();
        let files = Rc::clone(&self.files);
        let shown = Rc::downgrade(&self.shown);
        let path = clip.saved.path.clone();
        let (trim, trimmed) = (Rc::downgrade(&self.trim), clip.clone());
        let card = ClipCard::show(clip, appearance, move |event| {
            let Some(shown) = shown.upgrade() else {
                return;
            };
            if event == ClipEvent::Copy {
                if let Some((card, path)) = shown.borrow().as_ref() {
                    copy(files.copy(), path.clone(), card.slint_window());
                }
                return;
            }
            let Some((card, path)) = shown.borrow_mut().take() else {
                return;
            };
            match act(event, files.as_ref(), &path) {
                Ok(false) if event == ClipEvent::Trim => {
                    let open = trim.upgrade().and_then(|open| open.borrow().clone());
                    let kept = hand_over(card, || open.is_some_and(|open| open(trimmed.clone())));
                    if let Some(card) = kept {
                        *shown.borrow_mut() = Some((card, path));
                    }
                }
                Ok(false) => {}
                Ok(true) => *shown.borrow_mut() = Some((card, path)),
                Err(text) => {
                    card.set_error(text);
                    *shown.borrow_mut() = Some((card, path));
                }
            }
        });
        match card {
            Ok(card) => *self.shown.borrow_mut() = Some((card, path)),
            Err(error) => tracing::warn!(%error, "no recording card"),
        }
    }

    pub(crate) fn set_theme(&self, appearance: &Appearance) {
        if let Some((card, _)) = self.shown.borrow().as_ref() {
            card.set_theme(appearance);
        }
    }

    pub(crate) fn replace(&self) {
        if let Some((card, _)) = self.shown.borrow().as_ref() {
            card.replace();
        }
    }

    pub(crate) fn clear(&self) {
        drop(self.shown.borrow_mut().take());
    }
}

/// The clipboard may be held by another program for a while: not on the UI thread.
fn copy(write: fn(PathBuf) -> bool, path: PathBuf, window: slint::Weak<RecordCardWindow>) {
    let spawned = std::thread::Builder::new()
        .name("tt-record-copy".into())
        .spawn(move || {
            if !write(path) {
                // Fails only once the event loop is gone.
                drop(window.upgrade_in_event_loop(|window| window.set_error(COPY_FAILED.into())));
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "no thread for the clipboard");
    }
}

#[cfg(test)]
mod hand_over_tests {
    use super::hand_over;

    #[test]
    fn the_card_stays_when_no_trim_window_opens() {
        assert_eq!(hand_over(1, || false), Some(1));
        assert_eq!(hand_over(1, || true), None);
    }
}
