//! One capture at a time: freezing, the overlay, the chrome, the countdown and the way out.
//!
//! Everything a capture holds lives in one [`Session`]. It is dropped on every way out, and
//! while an event is handled it is on the stack, so that a panic drops it as well.

use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;

use tt_core::capture::names::Stamp;
use tt_core::capture::{Point, Rect};
use tt_win::capture_overlay::CloseReason;

use super::recording::Recording;
use super::scrolling::Area;
use crate::annotate::Prefs;
use crate::flow::{
    Action, Desk, Failure, Flow, Input, LastRegion, Mode, Monitor, Step, WindowInfo,
};
use crate::output::{Finish, Options};
use crate::overlay::{Event, Overlay};
use crate::record::card::Clip;
use crate::record::ledger::Ledger;
use crate::record::making::{Making, MakingView};
use crate::record::session::{self, RecordView};
use crate::record::tape::Studio;
use crate::record::{self, Choices};
use crate::scroll::{self, Command, Message};
use crate::shot::{Place, Shot};
use crate::toolbar::Chrome;

mod front_window;

/// What comes after a capture.
pub(crate) trait Output {
    fn finish(&mut self, shot: Shot, finish: Finish);
    fn open_card(&mut self);
    fn set_options(&mut self, options: Options);
    fn set_appearance(&mut self, appearance: tt_core::Appearance);
    /// A recording was saved: its card.
    fn recorded(&mut self, clip: Clip);
    /// Closes the trim window. What to say about a copy that was being saved.
    fn close_trim(&mut self) -> Option<&'static str>;
    fn download_text_engine(&mut self);
    /// The error is for the user.
    fn remove_text_engine(&mut self) -> Result<(), &'static str>;
    fn show_text_licences(&mut self);
    /// The captures window.
    fn open_library(&mut self);
}

/// The windows of the chrome.
pub(crate) trait Windows {
    fn show(&mut self, chrome: &Chrome);
    fn handles(&self) -> Vec<isize>;
    /// The overlay's window, which gets the keyboard back when a focused window goes.
    fn set_home(&mut self, overlay: isize);
    /// The countdown window and its one-second timer; `None` removes both.
    fn countdown(&mut self, left: Option<(u32, Monitor)>);
    /// Gives the keyboard to the toolbar.
    fn focus(&mut self);
    /// Ends an input method's composition in the text box. `true` when there was one, whose
    /// text is yet to arrive.
    fn finish_composition(&mut self) -> bool;
}

/// What the engine needs from the machine.
pub(crate) trait Env {
    fn freeze(&mut self) -> Result<Box<dyn Desk>, Failure>;
    fn pointer(&self) -> Point;
    /// The window `Capture active window` means; `menu` when it was asked for from the tray or
    /// Quick Access, which are in front then. `None` for the desktop or the taskbar.
    fn front_window(&mut self, menu: bool) -> Option<WindowInfo>;
    /// The frozen screen of `desk`, up and reporting events of this `capture`.
    fn overlay(&mut self, desk: &dyn Desk, capture: u64) -> Result<Box<dyn Overlay>, Failure>;
    fn windows(&mut self, capture: u64) -> Box<dyn Windows>;
    /// Queues an event of this `capture` again.
    fn later(&mut self, capture: u64, event: Event);
    /// Sends `Message::Start` once the windows just closed have left the screen.
    fn start_later(&mut self, capture: u64);
    /// Starts the scrolling capture of `region`, or says why not.
    fn scroll(&mut self, capture: u64, region: Rect) -> Result<scroll::Started, &'static str>;
    fn scroll_view(&mut self, capture: u64) -> Box<dyn scroll::ScrollView>;
    /// The monitors as they are now.
    fn monitors(&mut self) -> Vec<Monitor>;
    fn now(&self) -> Stamp;
    fn notice(&mut self, text: &str);
    /// Ends the capture of this number when the session locks or the PC goes to sleep, for
    /// as long as the guard lives.
    fn watch_delay(&mut self, capture: u64) -> Box<dyn Any>;
    fn studio(&mut self) -> Arc<dyn Studio>;
    /// Where the messages of the recording of this number go.
    fn record_post(&mut self, id: u64) -> session::Post;
    fn record_view(&mut self, id: u64) -> Box<dyn RecordView>;
    fn making_view(&mut self, id: u64) -> Box<dyn MakingView>;
    /// Where the pictures of a GIF wait.
    fn capture_temp(&self) -> PathBuf;
    /// The list of half made files that a crash leaves behind, to be thrown away.
    fn scraps(&self) -> Ledger;
    fn recordings_folder(&self, setting: &str) -> Option<PathBuf>;
    /// Keeps the setup bar's choices in the settings.
    fn remember(&mut self, choices: Choices);
    /// Opens the Screen Capture settings page after the overlay has left the screen.
    fn open_settings(&mut self);
    /// Opens the captures window after the overlay has left the screen.
    fn open_library(&mut self);
}

/// A capture with its frozen screen. Fields drop in order: the overlay goes first, so that the
/// focus can go back.
struct Session {
    overlay: Box<dyn Overlay>,
    windows: Box<dyn Windows>,
    flow: Flow,
}

struct Countdown {
    windows: Box<dyn Windows>,
    left: u32,
    monitor: Monitor,
    /// The setup of a recording comes back after it.
    record: bool,
    _watch: Box<dyn Any>,
}

pub(crate) struct Engine<E: Env> {
    pub(crate) env: E,
    output: Box<dyn Output>,
    /// Tells the events of one capture from those of the one before.
    pub(super) capture: u64,
    session: Option<Session>,
    /// A scrolling capture waiting for the overlay to leave the screen, then running.
    pub(super) pending: Option<Area>,
    pub(super) scrolling: Option<scroll::Session>,
    countdown: Option<Countdown>,
    prefs: Prefs,
    last_region: Option<LastRegion>,
    pub(super) record_settings: record::Settings,
    pub(super) recording: Option<Recording>,
    /// The GIF of the last recording, while it is made or waits for another try.
    pub(super) making: Option<Making>,
    /// The look of its area, for its card.
    pub(super) made_picture: Option<tt_core::capture::Picture>,
    /// Tells the messages of one recording from those of the one before.
    pub(super) record_id: u64,
}

pub(super) fn notice_of(failure: Failure) -> &'static str {
    match failure {
        Failure::Screen => {
            "Couldn\u{2019}t capture the screen. The screen is locked or a system prompt is \
             open. Try again after it closes."
        }
        Failure::Overlay => "Couldn\u{2019}t start screen capture.",
        Failure::Display => "Display changed. Capture again.",
        Failure::Memory => "Not enough memory for this picture.",
    }
}

impl<E: Env> Engine<E> {
    pub(crate) fn new(env: E, output: Box<dyn Output>) -> Self {
        Self {
            env,
            output,
            capture: 0,
            session: None,
            pending: None,
            scrolling: None,
            countdown: None,
            prefs: Prefs::default(),
            last_region: None,
            record_settings: record::Settings::default(),
            recording: None,
            making: None,
            made_picture: None,
            record_id: 0,
        }
    }

    /// A capture is on screen or counting down.
    pub(crate) fn busy(&self) -> bool {
        self.session.is_some() || self.countdown.is_some() || self.in_scrolling()
    }

    /// The capture shortcut, the tray entry and the page's button. While a capture is up they
    /// cancel it.
    pub(crate) fn capture(&mut self) {
        if self.scrolling.is_some() {
            // it means Done
            self.scroll_message(self.capture, Message::Command(Command::Hotkey));
        } else if self.busy() {
            self.end();
        } else {
            self.start();
        }
    }

    /// Takes the last region again without the overlay; the overlay when there is none.
    pub(crate) fn capture_last_region(&mut self) {
        if self.scrolling.is_some() {
            self.capture();
            return;
        }
        if self.busy() {
            self.end();
            return;
        }
        let Some(region) = self.last_region.clone() else {
            self.start();
            return;
        };
        match self.shot_of(&region) {
            Ok(Some(shot)) => self.output.finish(shot, Finish::Copy),
            Ok(None) => self.start(),
            Err(failure) => self.env.notice(notice_of(failure)),
        }
    }

    /// `None` when the region is on no monitor any more.
    fn shot_of(&mut self, last: &LastRegion) -> Result<Option<Shot>, Failure> {
        let desk = self.env.freeze()?;
        if let Some(allowed) = &last.screens {
            let present: Vec<Monitor> = desk
                .monitors()
                .iter()
                .copied()
                .filter(|m| allowed.contains(&m.bounds))
                .collect();
            let Some(&monitor) = present.first() else {
                return Ok(None);
            };
            let joined = present
                .iter()
                .fold(Rect::default(), |all, m| all.union(m.bounds));
            let Some(region) = last.rect.intersect(joined) else {
                return Ok(None);
            };
            let allowed_present: Vec<Rect> = present.iter().map(|m| m.bounds).collect();
            let place = Place {
                work: monitor.work,
                dpi: monitor.dpi,
            };
            let shot = Shot::new(
                desk.picture_from(region, &allowed_present)?,
                self.env.now(),
                place,
            );
            return shot.map(Some).ok_or(Failure::Memory);
        }
        let region = last.rect;
        let found = desk
            .monitors()
            .iter()
            .find_map(|m| Some((*m, region.intersect(m.bounds)?)));
        let Some((monitor, _)) = found else {
            return Ok(None);
        };
        let all = desk
            .monitors()
            .iter()
            .fold(Rect::default(), |all, m| all.union(m.bounds));
        let Some(region) = region.intersect(all) else {
            return Ok(None);
        };
        let place = Place {
            work: monitor.work,
            dpi: monitor.dpi,
        };
        let shot = Shot::new(desk.picture(region)?, self.env.now(), place);
        shot.map(Some).ok_or(Failure::Memory)
    }

    pub(crate) fn open_card(&mut self) {
        if !self.busy() {
            self.output.open_card();
        }
    }

    /// The module action: a capture that is up ends first.
    pub(crate) fn library(&mut self) {
        if self.busy() {
            self.end();
            self.env.open_library();
        } else {
            self.output.open_library();
        }
    }

    pub(crate) fn output(&mut self) -> &mut dyn Output {
        self.output.as_mut()
    }

    pub(crate) fn set_record_settings(&mut self, settings: record::Settings) {
        self.record_settings = settings;
    }

    /// The mode of the capture on screen.
    pub(super) fn session_mode(&self) -> Option<Mode> {
        self.session.as_ref().map(|s| s.flow.mode())
    }

    pub(super) fn flow(&self) -> Option<&Flow> {
        self.session.as_ref().map(|s| &s.flow)
    }

    pub(super) fn restore_setup(&mut self, region: Rect, message: &'static str) {
        if let Some(session) = &mut self.session {
            session.flow.show_setup_again(region, message);
            self.present();
        }
    }

    pub(super) fn start(&mut self) {
        self.capture += 1;
        match self.open() {
            Ok(session) => {
                self.session = Some(session);
                self.present();
            }
            Err(failure) => self.env.notice(notice_of(failure)),
        }
        self.share_escape();
    }

    fn open(&mut self) -> Result<Session, Failure> {
        let desk = self.env.freeze()?;
        let overlay = self.env.overlay(desk.as_ref(), self.capture)?;
        let pointer = self.env.pointer();
        let mut flow = Flow::new(desk, pointer, self.prefs, self.last_region.clone())
            .ok_or(Failure::Screen)?;
        flow.set_choices(self.record_settings.choices);
        flow.set_video(self.env.studio().available());
        Ok(Session {
            overlay,
            windows: self.env.windows(self.capture),
            flow,
        })
    }

    /// Sends the flow's state to the overlay and the chrome.
    pub(super) fn present(&mut self) {
        let show_settings = self.recording.is_none();
        if let Some(session) = &mut self.session {
            for (at, picture) in session.flow.take_patches() {
                session.overlay.patch(at, picture);
            }
            session.overlay.set_view(session.flow.view());
            let mut chrome = session.flow.chrome();
            if let Some(strip) = &mut chrome.strip {
                strip.show_settings = show_settings;
            }
            session.windows.show(&chrome);
            session.overlay.set_companions(session.windows.handles());
        }
    }

    /// Takes every window of the capture away. The frozen screen goes first.
    pub(crate) fn end(&mut self) {
        self.capture += 1;
        self.pending = None;
        // cancels the capture thread and removes the panel and the frame
        self.scrolling = None;
        if let Some(session) = self.session.take() {
            self.prefs = session.flow.prefs();
            drop(session);
        }
        if let Some(mut countdown) = self.countdown.take() {
            countdown.windows.countdown(None);
        }
        self.share_escape();
    }

    /// The monitors changed: a frozen picture of them is no longer true.
    pub(crate) fn display_changed(&mut self) {
        self.record_display_changed();
        if self.scrolling.is_some() {
            let monitors = self.env.monitors();
            if let Some(scrolling) = &mut self.scrolling {
                scrolling.display_changed(monitors);
            }
        } else if self.busy() {
            // a `Delay` that leads back to the setup is about a recording
            let record = self.countdown.as_ref().is_some_and(|c| c.record);
            self.end();
            self.env.notice(if record {
                crate::record::text::DISPLAY_CHANGED
            } else {
                notice_of(Failure::Display)
            });
        }
    }

    pub(crate) fn event(&mut self, capture: u64, event: Event) {
        if capture != self.capture {
            return;
        }
        match event {
            Event::Tick => self.tick(),
            Event::Gone(reason) => self.gone(reason),
            Event::Answer => self.present(),
            Event::Ready(window) => {
                if let Some(session) = &mut self.session {
                    session.windows.set_home(window);
                    session.overlay.set_companions(session.windows.handles());
                }
            }
            Event::Companions => {
                if let Some(session) = &self.session {
                    session.overlay.set_companions(session.windows.handles());
                }
            }
            Event::Input(input) => self.input(input),
        }
    }

    pub(super) fn input(&mut self, input: Input) {
        // On the stack while it runs: a panic drops it, and with it the frozen screen.
        let Some(mut session) = self.session.take() else {
            // The countdown is cancelled by a click on it.
            if matches!(input, Input::Do(crate::flow::Action::Close)) {
                self.end();
            }
            return;
        };
        let ends_text = matches!(input, Input::Pressed { .. } | Input::Do(_));
        if ends_text && session.flow.typing() && session.windows.finish_composition() {
            self.session = Some(session);
            self.env.later(self.capture, Event::Input(input));
            return;
        }
        let before = session.flow.mode();
        let step = session.flow.handle(input);
        let setup = before != Mode::Record && session.flow.mode() == Mode::Record;
        self.session = Some(session);
        match step {
            Step::Stay => self.present(),
            Step::FocusChrome => {
                self.present();
                if let Some(session) = &mut self.session {
                    session.windows.focus();
                }
            }
            Step::Close => self.end(),
            Step::OpenSettings => {
                if self.recording.is_none() {
                    self.end();
                    self.env.open_settings();
                }
            }
            Step::OpenLibrary => {
                if self.recording.is_none() {
                    self.end();
                    self.env.open_library();
                }
            }
            Step::Finish(finish) => self.finish(finish),
            Step::Delay(seconds) => self.delay(seconds),
            Step::Scroll(region) => self.leave_for_scrolling(region),
            Step::Record(region, choices) => self.begin_recording(region, choices),
            Step::Remember(choices) => {
                self.record_settings.choices = choices;
                self.env.remember(choices);
                self.present();
            }
            Step::Fail(failure) => {
                self.end();
                self.env.notice(notice_of(failure));
            }
        }
        if setup {
            self.refuse_setup();
        }
    }

    fn finish(&mut self, finish: Finish) {
        let Some(session) = &mut self.session else {
            return;
        };
        let region = session.flow.region();
        let shot = session.flow.shot(self.env.now());
        // Gone before the output shows anything.
        self.end();
        match shot {
            Ok(shot) => {
                self.last_region = region;
                self.output.finish(shot, finish);
            }
            Err(failure) => self.env.notice(notice_of(failure)),
        }
    }

    /// The overlay goes before anything is captured.
    fn leave_for_scrolling(&mut self, region: Rect) {
        if !crate::SCROLLING_CAPTURE {
            return;
        }
        let Some(session) = &self.session else {
            return;
        };
        let monitors = session.flow.monitors();
        self.end();
        self.pending = Some(Area { region, monitors });
        self.env.start_later(self.capture);
        self.share_escape();
    }

    /// The frozen screen in scrolling mode.
    pub(super) fn start_scrolling_mode(&mut self) {
        if !crate::SCROLLING_CAPTURE {
            return;
        }
        self.start();
        self.input(Input::Do(Action::Scrolling));
    }

    fn delay(&mut self, seconds: u32) {
        let monitor = self.session.as_ref().and_then(|s| {
            let chrome = s.flow.chrome();
            chrome
                .delay_menu
                .or(chrome.strip.map(|strip| strip.monitor))
        });
        let Some(monitor) = monitor else {
            return;
        };
        let record = self.session_mode() == Some(Mode::Record);
        self.end();
        let mut windows = self.env.windows(self.capture);
        windows.countdown(Some((seconds, monitor)));
        self.countdown = Some(Countdown {
            windows,
            left: seconds,
            monitor,
            record,
            _watch: self.env.watch_delay(self.capture),
        });
        self.share_escape();
    }

    fn tick(&mut self) {
        let Some(countdown) = &mut self.countdown else {
            return;
        };
        countdown.left = countdown.left.saturating_sub(1);
        if countdown.left > 0 {
            let left = (countdown.left, countdown.monitor);
            countdown.windows.countdown(Some(left));
        } else {
            let record = countdown.record;
            self.end();
            if record {
                self.open_record();
            } else {
                self.start();
            }
        }
    }

    fn gone(&mut self, reason: CloseReason) {
        self.end();
        match reason {
            CloseReason::Blocked => self
                .env
                .notice("Close the menu or switch to another window, then capture again."),
            CloseReason::Failed => self.env.notice(notice_of(Failure::Overlay)),
            CloseReason::DisplayChanged => self.env.notice(notice_of(Failure::Display)),
            CloseReason::Asked
            | CloseReason::Escape
            | CloseReason::FocusLost
            | CloseReason::Locked => {}
        }
    }
}
