//! One scrolling capture: the running capture, what the user asked and what the windows show.
//! Dropping it cancels the capture and takes the windows away.

use tt_core::capture::names::Stamp;
use tt_core::capture::{Picture, Rect};
use tt_win::scroll::Report;

use super::face::{Face, full_message};
use super::place;
use super::state::{Command, Effect, Ending, Phase, State};
use crate::flow::{Failure, Key, Monitor};
use crate::output::Finish;
use crate::shot::{Place, Shot};

/// A running capture. Dropping it cancels it and waits for its threads.
pub(crate) trait Capture {
    fn done(&self);
    fn scroll(&self);
    fn stop_scrolling(&self);
    /// The picture has this many rows now: bring the small picture up to date.
    fn preview(&self, rows: u32);
}

/// A capture that has started.
pub(crate) struct Started {
    pub capture: Box<dyn Capture>,
    /// The target runs as administrator: it cannot be scrolled for the user.
    pub elevated: bool,
}

/// The panel and the frame. Dropping it takes them away.
pub(crate) trait ScrollView {
    fn show(&mut self, face: &Face, region: Rect, monitors: &[Monitor]);
    fn thumbnail(&mut self, picture: &Picture);
    fn hide(&mut self);
}

/// What reaches a scrolling capture from its threads and its panel.
pub(crate) enum Message {
    /// The overlay is off the screen: start.
    Start,
    Report(Box<Report>),
    Command(Command),
    Key {
        key: Key,
        control: bool,
    },
    Thumbnail(Picture),
}

/// What the module does after a message.
pub(crate) enum Next {
    Stay,
    /// The capture ends without a picture.
    Close,
    Output {
        shot: Box<Shot>,
        finish: Finish,
        notice: Option<String>,
    },
    /// Open the frozen screen again, ready to pick what scrolls.
    Again,
    Fail(Failure),
}

pub(crate) struct Session {
    /// `None` once it has ended.
    capture: Option<Box<dyn Capture>>,
    view: Box<dyn ScrollView>,
    state: State,
    region: Rect,
    monitors: Vec<Monitor>,
    /// The part joined before the capture stopped.
    kept: Option<Shot>,
}

impl Session {
    pub(crate) fn new(
        started: Started,
        view: Box<dyn ScrollView>,
        region: Rect,
        monitors: Vec<Monitor>,
    ) -> Self {
        let mut session = Self {
            capture: Some(started.capture),
            view,
            state: State::new(region.height, started.elevated),
            region,
            monitors,
            kept: None,
        };
        session.present();
        session
    }

    fn present(&mut self) {
        self.view
            .show(&self.state.face(), self.region, &self.monitors);
    }

    pub(crate) fn handle(&mut self, message: Message, now: Stamp) -> Next {
        let next = match message {
            Message::Start => Next::Stay,
            Message::Thumbnail(picture) => {
                self.view.thumbnail(&picture);
                return Next::Stay;
            }
            Message::Report(report) => self.report(*report, now),
            Message::Command(command) => self.command(command),
            Message::Key { key, control } => match self.state.key(key, control) {
                Some(command) => self.command(command),
                None => return Next::Stay,
            },
        };
        if matches!(next, Next::Stay) {
            self.present();
        }
        next
    }

    fn report(&mut self, report: Report, now: Stamp) -> Next {
        match report {
            Report::Event(event) => {
                let before = self.state.rows;
                self.state.report(event);
                if self.state.rows != before
                    && let Some(capture) = &self.capture
                {
                    capture.preview(self.state.rows);
                }
                Next::Stay
            }
            Report::Ended(outcome) => {
                let stitched = match outcome.stitched.transpose() {
                    Ok(stitched) => stitched,
                    Err(_) => return Next::Fail(Failure::Memory),
                };
                let shot = stitched.and_then(|stitched| {
                    let monitor = place::home(self.region, &self.monitors)?;
                    let place = Place {
                        work: monitor.work,
                        dpi: monitor.dpi,
                    };
                    Shot::stitched(stitched, now, place)
                });
                if let Some(shot) = &shot {
                    self.state.rows = shot.base.height();
                }
                self.capture = None;
                match (self.state.ended(outcome.end, shot.is_some()), shot) {
                    (Ending::Output { finish, full }, Some(shot)) => Next::Output {
                        shot: Box::new(shot),
                        finish,
                        notice: full.map(full_message),
                    },
                    (Ending::Offer, shot) => {
                        self.kept = shot;
                        Next::Stay
                    }
                    (Ending::Close, _) => Next::Close,
                    (Ending::Fail | Ending::Output { .. }, _) => Next::Fail(Failure::Screen),
                }
            }
        }
    }

    fn command(&mut self, command: Command) -> Next {
        let effect = self.state.command(command);
        match (effect, &self.capture) {
            (Effect::None, _) => {}
            (Effect::Scroll, Some(capture)) => capture.scroll(),
            (Effect::StopScrolling, Some(capture)) => capture.stop_scrolling(),
            (Effect::Done, Some(capture)) => capture.done(),
            (Effect::Output(finish), _) => {
                return match self.kept.take() {
                    Some(shot) => Next::Output {
                        shot: Box::new(shot),
                        finish,
                        notice: None,
                    },
                    None => Next::Close,
                };
            }
            (Effect::Again, _) => return Next::Again,
            (Effect::Close, _) => return Next::Close,
            (Effect::Scroll | Effect::StopScrolling | Effect::Done, None) => {}
        }
        Next::Stay
    }

    /// The monitors changed: the capture ends and what it has is offered on the new ones.
    pub(crate) fn display_changed(&mut self, monitors: Vec<Monitor>) {
        self.view.hide();
        self.monitors = monitors;
        self.state.display_changed();
        match &self.capture {
            Some(capture) => capture.done(),
            None => {
                if matches!(self.state.phase, Phase::Stopped(_)) {
                    self.present();
                }
            }
        }
    }
}
