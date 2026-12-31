//! The course of a capture as the panel knows it. Pure.

use tt_core::capture::scroll::{End, Event, ScrollStop};

use crate::flow::Key;
use crate::output::Finish;

/// What the panel, its keys and the capture hotkey ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Scroll,
    Stop,
    Done,
    Copy,
    Preview,
    Save,
    Escape,
    Cancel,
    Again,
    /// Answers of the discard question.
    Keep,
    Discard,
    Hotkey,
}

/// What the capture or the module has to do about a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    None,
    Scroll,
    StopScrolling,
    /// Ask the capture for its picture.
    Done,
    /// Hand the kept picture to the output.
    Output(Finish),
    Again,
    Close,
}

/// What follows the end of the capture itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ending {
    Close,
    /// `full`: say that the longest picture was reached.
    Output {
        finish: Finish,
        full: Option<u32>,
    },
    /// The part joined so far is offered.
    Offer,
    /// There is no picture.
    Fail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Running {
        auto: bool,
    },
    /// Waiting for the picture.
    Finishing(Finish),
    Stopped(End),
}

#[derive(Debug)]
pub(crate) struct State {
    pub(super) phase: Phase,
    pub(super) rows: u32,
    max_rows: u32,
    pub(super) lost: bool,
    /// Height of the region: more than this is worth a question before it is dropped.
    screen: u32,
    /// Why scrolling stopped, when not asked to.
    pub(super) note: Option<ScrollStop>,
    pub(super) elevated: bool,
    pub(super) held: bool,
    pub(super) confirm: bool,
    display_changed: bool,
}

impl State {
    pub(crate) fn new(screen: u32, elevated: bool) -> Self {
        Self {
            phase: Phase::Running { auto: false },
            rows: screen,
            max_rows: 0,
            lost: false,
            screen,
            note: None,
            elevated,
            held: false,
            confirm: false,
            display_changed: false,
        }
    }

    /// The command of a key on the panel.
    pub(crate) fn key(&self, key: Key, control: bool) -> Option<Command> {
        let stopped = matches!(self.phase, Phase::Stopped(_));
        if self.confirm {
            return match key {
                Key::Enter | Key::Escape => Some(Command::Keep),
                Key::Char('D') => Some(Command::Discard),
                _ => None,
            };
        }
        Some(match (key, control) {
            (Key::Escape, _) => Command::Escape,
            (Key::Enter, _) if stopped => Command::Copy,
            (Key::Enter, _) => Command::Done,
            (Key::Char('A'), false) => Command::Scroll,
            (Key::Char('E'), false) => Command::Preview,
            (Key::Char('S'), true) => Command::Save,
            (Key::Char('S'), false) => Command::Again,
            _ => return None,
        })
    }

    pub(crate) fn command(&mut self, command: Command) -> Effect {
        match command {
            Command::Keep => {
                self.confirm = false;
                return Effect::None;
            }
            Command::Discard => {
                return if self.confirm {
                    Effect::Close
                } else {
                    Effect::None
                };
            }
            Command::Hotkey => self.confirm = false,
            _ if self.confirm => return Effect::None,
            _ => {}
        }
        match self.phase {
            Phase::Running { auto } => self.running(command, auto),
            Phase::Finishing(_) => Effect::None,
            Phase::Stopped(_) => self.stopped(command),
        }
    }

    fn running(&mut self, command: Command, auto: bool) -> Effect {
        match command {
            Command::Scroll if !auto && !self.elevated => {
                self.phase = Phase::Running { auto: true };
                self.note = None;
                Effect::Scroll
            }
            Command::Stop if auto => Effect::StopScrolling,
            Command::Escape if auto => Effect::StopScrolling,
            Command::Escape | Command::Cancel => self.drop_picture(),
            Command::Done | Command::Hotkey | Command::Copy => self.finish(Finish::Copy),
            Command::Preview => self.finish(Finish::Preview),
            Command::Save => self.finish(Finish::Save),
            _ => Effect::None,
        }
    }

    fn stopped(&mut self, command: Command) -> Effect {
        match command {
            Command::Done | Command::Hotkey | Command::Copy => Effect::Output(Finish::Copy),
            Command::Preview => Effect::Output(Finish::Preview),
            Command::Save => Effect::Output(Finish::Save),
            Command::Again => Effect::Again,
            Command::Escape | Command::Cancel => self.drop_picture(),
            _ => Effect::None,
        }
    }

    fn finish(&mut self, finish: Finish) -> Effect {
        self.phase = Phase::Finishing(finish);
        Effect::Done
    }

    /// Asks first when more than one screen would be lost. Scrolling waits for the answer.
    fn drop_picture(&mut self) -> Effect {
        if self.rows <= self.screen {
            return Effect::Close;
        }
        self.confirm = true;
        match self.phase {
            Phase::Running { auto: true } => Effect::StopScrolling,
            _ => Effect::None,
        }
    }

    pub(crate) fn report(&mut self, event: Event) {
        match event {
            Event::Progress {
                rows,
                max_rows,
                lost,
                ..
            } => {
                // The page went on by hand: why automatic scrolling stopped is old news.
                if rows > self.rows && lost.is_none() {
                    self.note = None;
                }
                self.rows = rows;
                self.max_rows = max_rows;
                self.lost = lost.is_some();
            }
            Event::Paused(paused) => self.held = paused,
            Event::ScrollingStarted => {
                self.held = false;
                self.set_auto(true);
            }
            Event::ScrollingStopped(reason) => {
                self.set_auto(false);
                self.note = (reason != ScrollStop::Requested).then_some(reason);
                self.elevated |= reason == ScrollStop::Elevated;
            }
        }
    }

    fn set_auto(&mut self, auto: bool) {
        if matches!(self.phase, Phase::Running { .. }) {
            self.phase = Phase::Running { auto };
        }
    }

    /// The monitors changed; the capture has been told to end.
    pub(crate) fn display_changed(&mut self) {
        self.display_changed = true;
    }

    pub(crate) fn ended(&mut self, end: End, has_picture: bool) -> Ending {
        if end == End::Cancelled {
            return Ending::Close;
        }
        if !has_picture {
            return Ending::Fail;
        }
        self.confirm = false;
        let full = (end == End::Full).then_some(self.max_rows);
        let finish = match (self.phase, end) {
            (Phase::Finishing(finish), _) if !self.display_changed => finish,
            (Phase::Finishing(finish), End::Done) if finish != Finish::Copy => finish,
            (_, End::Done | End::EndReached | End::Full) if !self.display_changed => Finish::Copy,
            _ => {
                let end = if self.display_changed {
                    End::DisplayChanged
                } else {
                    end
                };
                self.phase = Phase::Stopped(end);
                return Ending::Offer;
            }
        };
        Ending::Output { finish, full }
    }
}
