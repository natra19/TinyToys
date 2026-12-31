//! One recording from its countdown to its file. Over [`Studio`], [`Take`] and [`RecordView`],
//! so that it runs without a screen. Dropping it finishes what it has, never discards it.

mod ending;
mod face;
#[cfg(test)]
pub(crate) mod tests;
mod types;

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread;

use tt_core::capture::record::stop::StopReason;
use tt_win::record::video::Outcome;
use tt_win::session_watch::SessionEvent;

pub(crate) use face::{Face, Phase};
use types::over;
pub(crate) use types::{Command, Ending, Message, Next, Quit, RecordView, Saved, Taken};

use super::gif::{Gif, Slot};
use super::tape::{Finished, Format, Order, Report, StartError, Status, Studio, Take};
use super::text;
use crate::flow::Monitor;

type Coming = Receiver<Result<Box<dyn Take>, StartError>>;

enum Stage {
    Counting(u32),
    /// `stop`: asked for before the recording was there.
    Starting {
        coming: Coming,
        stop: Option<StopReason>,
    },
    Recording(Box<dyn Take>),
    /// The file is being finished.
    Ending {
        done: Receiver<Finished>,
        reason: StopReason,
        gif: Option<Slot>,
    },
    Over,
}

pub(crate) type Post = Arc<dyn Fn(Message) + Send + Sync>;

enum Early {
    Video(Outcome),
    Gif(Gif),
}

pub(crate) struct Run {
    order: Order,
    monitors: Vec<Monitor>,
    studio: Arc<dyn Studio>,
    view: Box<dyn RecordView>,
    post: Post,
    stage: Stage,
    bar: face::Bar,
    /// The recording bar could not be made: end the recording with a message.
    bar_failed: bool,
    /// The recording ended before its handle arrived.
    early: Option<Early>,
}

impl Run {
    pub(crate) fn new(
        order: Order,
        monitors: Vec<Monitor>,
        countdown: u32,
        stop_key: String,
        studio: Arc<dyn Studio>,
        view: Box<dyn RecordView>,
        post: Post,
    ) -> Self {
        let mut bar = face::Bar::new(order.system, order.microphone, stop_key);
        if matches!(order.format, Format::Gif { .. }) {
            bar.limit = Some(tt_core::capture::gif::MAX_LENGTH);
        }
        let mut run = Self {
            order,
            monitors,
            studio,
            view,
            post,
            stage: Stage::Counting(countdown),
            bar,
            bar_failed: false,
            early: None,
        };
        if countdown == 0 {
            run.start();
        } else {
            run.count(countdown);
        }
        run
    }

    pub(crate) fn phase(&self) -> Phase {
        match self.stage {
            Stage::Counting(_) => Phase::Counting,
            Stage::Starting { .. } => Phase::Starting,
            Stage::Recording(_) if self.bar.paused => Phase::Paused,
            Stage::Recording(_) => Phase::Recording,
            Stage::Ending { .. } | Stage::Over => Phase::Saving,
        }
    }

    fn count(&mut self, left: u32) {
        if !self.view.countdown(Some(left), &self.order, &self.monitors) {
            // queued: the engine is not yet holding this run
            (self.post)(Message::NoCountdown);
        }
    }

    /// A capture on screen has `Esc` for itself.
    pub(crate) fn escape_free(&mut self, free: bool) {
        if matches!(self.stage, Stage::Counting(_)) {
            self.view.escape(!free);
        }
    }

    /// Opens the devices and the recorder on a thread of their own.
    fn start(&mut self) {
        let (send, coming) = mpsc::sync_channel(1);
        let (studio, order, post) = (self.studio.clone(), self.order.clone(), self.post.clone());
        let reports = self.post.clone();
        let spawned = thread::Builder::new()
            .name("tt-record-start".into())
            .spawn(move || {
                let started = studio.start(
                    &order,
                    Arc::new(move |report| reports(Message::Report(report))),
                );
                // Nobody listens when the recording was given up: the take is dropped here,
                // which finishes it.
                if send.send(started).is_ok() {
                    post(Message::Started);
                }
            });
        if let Err(error) = spawned {
            // The sender is gone with the thread: `Started` finds that out.
            tracing::warn!(%error, "no thread to start the recording");
            (self.post)(Message::Started);
        }
        self.stage = Stage::Starting { coming, stop: None };
        self.present();
    }

    fn present(&mut self) {
        let phase = self.phase();
        if phase == Phase::Counting {
            return;
        }
        let status = match &self.stage {
            Stage::Recording(take) => take.status(),
            _ => Status::default(),
        };
        let face = self.bar.face(phase, status);
        if !self.view.show(&face, &self.order, &self.monitors) && !self.bar_failed {
            self.bar_failed = true;
            (self.post)(Message::NoBar);
        }
    }

    pub(crate) fn handle(&mut self, message: Message) -> Next {
        let next = match message {
            Message::Tick => self.tick(),
            // the engine's, not the recording's
            Message::Poll | Message::Making(_) | Message::LateGif(..) => Next::Stay,
            Message::NoCountdown => self.no_countdown(),
            Message::NoBar => self.no_bar(),
            Message::Started => self.started(),
            Message::Report(report) => self.report(report),
            Message::Command(command) => self.command(command),
            Message::Session(event) => self.stop(match event {
                SessionEvent::Locked => StopReason::Locked,
                SessionEvent::Suspending => StopReason::Slept,
            }),
        };
        if matches!(next, Next::Stay) {
            self.present();
        }
        next
    }

    fn no_countdown(&mut self) -> Next {
        if !matches!(self.stage, Stage::Counting(_)) {
            return Next::Stay;
        }
        self.view.countdown(None, &self.order, &self.monitors);
        self.stage = Stage::Over;
        over(Ending::notice(text::NOT_STARTED))
    }

    fn no_bar(&mut self) -> Next {
        self.bar_failed = true;
        match self.stage {
            Stage::Starting { .. } => self.stop(StopReason::Discard),
            Stage::Recording(_) => self.stop(StopReason::User),
            Stage::Counting(_) | Stage::Ending { .. } | Stage::Over => Next::Stay,
        }
    }

    fn tick(&mut self) -> Next {
        let Stage::Counting(left) = &mut self.stage else {
            return Next::Stay;
        };
        *left = left.saturating_sub(1);
        let left = *left;
        if left > 0 {
            self.count(left);
        } else {
            self.view.countdown(None, &self.order, &self.monitors);
            self.start();
        }
        Next::Stay
    }

    fn started(&mut self) -> Next {
        let Stage::Starting { coming, stop } = &self.stage else {
            return Next::Stay;
        };
        // Sent before the message that brought us here.
        let (started, stop) = (coming.try_recv(), *stop);
        match started {
            Ok(Ok(take)) => {
                if take.washed_out() {
                    self.bar.washed_out = true;
                }
                if let Some(early) = self.early.take() {
                    let reason = match &early {
                        Early::Video(outcome) => outcome.reason,
                        Early::Gif(gif) => gif.reason,
                    };
                    finish_later(take, reason);
                    self.stage = Stage::Over;
                    return over(match early {
                        Early::Video(outcome) => self.concluded(outcome),
                        Early::Gif(gif) => self.concluded_gif(gif),
                    });
                }
                self.stage = Stage::Recording(take);
                self.bar.taken = self.view.running(true);
                match stop {
                    Some(reason) => self.stop(reason),
                    None => Next::Stay,
                }
            }
            // A recording that was already stopped or discarded ends without a word, unless
            // it stopped because the bar could not be shown.
            Ok(Err(error)) => {
                self.stage = Stage::Over;
                over(if self.bar_failed {
                    Ending::notice(text::NO_BAR)
                } else {
                    stop.map_or_else(|| failed(error), |_| Ending::default())
                })
            }
            Err(_) => {
                self.stage = Stage::Over;
                over(if self.bar_failed {
                    Ending::notice(text::NO_BAR)
                } else {
                    stop.map_or_else(|| Ending::notice(text::NOT_STARTED), |_| Ending::default())
                })
            }
        }
    }

    fn report(&mut self, report: Report) -> Next {
        match report {
            Report::Sound(status) => {
                self.bar.sound(status);
                Next::Stay
            }
            Report::SoundFailed => self.stop(StopReason::Failed),
            Report::Ended(outcome) => self.ended(Early::Video(outcome)),
            Report::GifEnded(gif) => self.ended(Early::Gif(gif)),
        }
    }

    fn ended(&mut self, ended: Early) -> Next {
        let reason = match &ended {
            Early::Video(outcome) => outcome.reason,
            Early::Gif(gif) => gif.reason,
        };
        match std::mem::replace(&mut self.stage, Stage::Over) {
            Stage::Recording(take) => {
                finish_later(take, reason);
            }
            Stage::Ending { .. } => {}
            stage => {
                // Before `Started`: the handle is still on its way.
                self.stage = stage;
                self.early = Some(ended);
                return Next::Stay;
            }
        }
        over(match ended {
            Early::Video(outcome) => self.concluded(outcome),
            Early::Gif(gif) => self.concluded_gif(gif),
        })
    }

    fn command(&mut self, command: Command) -> Next {
        match command {
            Command::Stop => return self.stop(StopReason::User),
            Command::Pause => {
                if let Stage::Recording(take) = &self.stage
                    && !self.bar.asking
                {
                    self.bar.paused = !self.bar.paused;
                    if self.bar.paused {
                        take.pause();
                    } else {
                        take.resume();
                    }
                }
            }
            Command::Discard => match self.stage {
                Stage::Recording(_) => self.bar.asking = true,
                Stage::Counting(_) | Stage::Starting { .. } => {
                    return self.stop(StopReason::Discard);
                }
                Stage::Ending { .. } | Stage::Over => {}
            },
            Command::Keep => self.bar.asking = false,
            Command::ConfirmDiscard => {
                if self.bar.asking {
                    return self.stop(StopReason::Discard);
                }
            }
        }
        Next::Stay
    }

    /// Ends the recording for `reason`; during the countdown nothing was recorded yet.
    pub(crate) fn stop(&mut self, reason: StopReason) -> Next {
        match std::mem::replace(&mut self.stage, Stage::Over) {
            Stage::Counting(_) => {
                self.view.countdown(None, &self.order, &self.monitors);
                over(match reason {
                    StopReason::DisplayChanged => Ending::notice(text::DISPLAY_CHANGED),
                    _ => Ending::default(),
                })
            }
            Stage::Starting { coming, stop } => {
                self.stage = Stage::Starting {
                    coming,
                    stop: stop.or(Some(reason)),
                };
                Next::Stay
            }
            Stage::Recording(take) => {
                self.bar.asking = false;
                self.view.running(false);
                let gif = take.gif();
                self.stage = Stage::Ending {
                    done: finish_later(take, reason),
                    reason,
                    gif,
                };
                Next::Stay
            }
            stage @ (Stage::Ending { .. } | Stage::Over) => {
                self.stage = stage;
                Next::Stay
            }
        }
    }

    /// The monitors changed. The recorder ends by itself when its monitor did.
    pub(crate) fn display_changed(&mut self, monitors: Vec<Monitor>) -> Next {
        self.monitors = monitors;
        if matches!(self.stage, Stage::Counting(_)) {
            return self.stop(StopReason::DisplayChanged);
        }
        self.present();
        Next::Stay
    }

    pub(crate) fn order(&self) -> &Order {
        &self.order
    }

    pub(crate) fn monitors(&self) -> &[Monitor] {
        &self.monitors
    }
}

/// Finishes on a thread of its own; the receiver hears when the devices are closed and the
/// file was waited for.
fn finish_later(take: Box<dyn Take>, reason: StopReason) -> Receiver<Finished> {
    let (done, wait) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name("tt-record-finish".into())
        .spawn(move || {
            // Nobody listens unless the app is going.
            let _ = done.send(take.finish(reason));
        });
    if let Err(error) = spawned {
        // The take was dropped with the closure, which finishes it.
        tracing::warn!(%error, "no thread to finish the recording");
    }
    wait
}

fn failed(error: StartError) -> Ending {
    let text = match error {
        StartError::NoMediaFoundation => text::NEEDS_MEDIA_PACK,
        StartError::TooSmall => text::TOO_SMALL,
        StartError::OneScreen => text::ONE_SCREEN,
        StartError::NoSpace => text::NO_SPACE,
        StartError::Folder => text::BAD_FOLDER,
        StartError::OldWindows => text::NEEDS_NEWER_WINDOWS,
        StartError::Failed => text::NOT_STARTED,
        StartError::Microphone => {
            return Ending {
                notice: Some(tt_win::record::audio::MICROPHONE_UNAVAILABLE.to_owned()),
                saved: None,
                microphone: true,
                gif: None,
            };
        }
    };
    Ending::notice(text)
}

impl Drop for Run {
    fn drop(&mut self) {
        self.quit();
    }
}
