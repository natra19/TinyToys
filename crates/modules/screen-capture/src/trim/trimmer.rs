//! What the trim window does, without the window: the preview, the grips, and saving a copy.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Instant;

use tt_win::record::read::{Picture, ReadError, Trimmed};

use super::model::{Cut, Grab, clock, open_error, save_error};
use super::player::{Open, Player, PlayerEvent, THUMBS};
use super::saver::{Cutter, Job};

pub(crate) enum TrimMessage {
    Player(PlayerEvent),
    /// Of the save with this number.
    Progress(u64, f32),
    /// The save with this number is over.
    Saved(u64),
}

pub(crate) type Post = Arc<dyn Fn(TrimMessage) + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TrimCommand {
    PlayPause,
    MarkStart,
    MarkEnd,
    Step(i32),
    /// A press on the timeline: where, and how wide the timeline is.
    Press(f32, f32),
    Drag(f32, f32),
    Release,
    Save,
    /// Stops the save that runs.
    CancelSave,
    KeepSaving,
    StopAndClose,
    /// `Esc`: one step back.
    Escape,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Loading,
    /// The recording cannot be shown.
    Broken,
    Ready,
    Playing,
    Saving,
    /// Closing was asked for while saving.
    Asking,
}

pub(crate) enum TrimNext {
    Stay,
    Close,
    /// The copy is there: the window closes and its card shows.
    Done(Box<Trimmed>),
    /// A copy that was stopped too late is there all the same: it gets its card.
    Late(Box<Trimmed>),
}

/// What quitting found of the copies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ended {
    pub saved: bool,
    /// The one the user was waiting for is not there.
    pub lost: bool,
    /// Still running after the wait.
    pub unfinished: bool,
}

/// What the window shows besides the pictures.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TrimFace {
    pub phase: Phase,
    /// Where the start, the end and the position are, 0 to 1.
    pub start: f32,
    pub end: f32,
    pub at: f32,
    /// `0:12.4 / 0:42.0`
    pub time: String,
    /// Of the kept part.
    pub length: String,
    pub range: String,
    pub note: String,
    /// Why the last save failed, or why nothing can be shown.
    pub error: &'static str,
    pub progress: f32,
    /// Another recording was to be trimmed while this copy was being saved.
    pub reminded: bool,
}

struct Saving {
    id: u64,
    cancel: Arc<AtomicBool>,
    result: Receiver<Result<Trimmed, ReadError>>,
    progress: f32,
}

pub(crate) struct Trimmer {
    source: PathBuf,
    /// `None` once the window is gone.
    player: Option<Player>,
    cutter: Arc<dyn Cutter>,
    post: Post,
    cut: Option<Cut>,
    phase: Phase,
    held: Option<Grab>,
    /// The position follows the pictures: after a step.
    follow: bool,
    error: &'static str,
    saving: Option<Saving>,
    saves: u64,
    /// Stopped saves that have not said how they ended.
    stopped: Vec<Saving>,
    reminded: bool,
    picture: Option<Picture>,
    thumbs: Vec<Option<Picture>>,
}

impl Trimmer {
    pub(crate) fn new(source: PathBuf, open: Open, cutter: Arc<dyn Cutter>, post: Post) -> Self {
        let events = post.clone();
        let player = Player::start(
            open,
            Box::new(move |event| events(TrimMessage::Player(event))),
        );
        Self {
            source,
            player: Some(player),
            cutter,
            post,
            cut: None,
            phase: Phase::Loading,
            held: None,
            follow: false,
            error: "",
            saving: None,
            saves: 0,
            stopped: Vec::new(),
            reminded: false,
            picture: None,
            thumbs: (0..THUMBS).map(|_| None).collect(),
        }
    }

    pub(crate) fn cut(&self) -> Option<&Cut> {
        self.cut.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn phase(&self) -> Phase {
        self.phase
    }

    /// The picture that is on screen.
    pub(crate) fn picture(&self) -> Option<&Picture> {
        self.picture.as_ref()
    }

    pub(crate) fn thumb(&self, index: usize) -> Option<&Picture> {
        self.thumbs.get(index)?.as_ref()
    }

    /// A save is running: closing would stop it.
    pub(crate) fn is_saving(&self) -> bool {
        self.saving.is_some()
    }

    /// Some save, stopped or not, has still to say how it ended.
    pub(crate) fn is_pending(&self) -> bool {
        self.saving.is_some() || !self.stopped.is_empty()
    }

    /// Another recording was to be trimmed: the window says why not yet.
    pub(crate) fn remind(&mut self) {
        self.reminded = true;
    }

    /// The window is gone: the preview ends and its pictures go. The last picture stays,
    /// for the card of a copy that may still come.
    pub(crate) fn retire(&mut self) {
        self.player = None;
        self.thumbs.clear();
    }

    /// Module off and quit: stops what runs and waits for it, until `until` at the latest.
    pub(crate) fn end(&mut self, until: Instant) -> Ended {
        let mut ended = Ended::default();
        let asked = self.saving.as_ref().map(|saving| saving.id);
        self.stop_save();
        for saving in self.stopped.drain(..) {
            let left = until.saturating_duration_since(Instant::now());
            match saving.result.recv_timeout(left) {
                Ok(Ok(_)) => ended.saved = true,
                Err(mpsc::RecvTimeoutError::Timeout) => ended.unfinished = true,
                Ok(Err(_)) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    ended.lost |= asked == Some(saving.id);
                }
            }
        }
        ended
    }

    pub(crate) fn face(&self) -> TrimFace {
        let mut face = TrimFace {
            phase: self.phase,
            start: 0.0,
            end: 1.0,
            at: 0.0,
            time: String::new(),
            length: String::new(),
            range: String::new(),
            note: String::new(),
            error: self.error,
            progress: self.saving.as_ref().map_or(0.0, |s| s.progress),
            reminded: self.reminded,
        };
        if let Some(cut) = &self.cut {
            face.start = cut.fraction(cut.start);
            face.end = cut.fraction(cut.end);
            face.at = cut.fraction(cut.at);
            face.time = format!("{} / {}", clock(cut.at), clock(cut.duration));
            face.length = clock(cut.length());
            face.range = format!("Start {} \u{b7} End {}", clock(cut.start), clock(cut.end));
            face.note = cut.snap_note();
        }
        face
    }

    pub(crate) fn handle(&mut self, message: TrimMessage) -> TrimNext {
        match message {
            TrimMessage::Player(event) => self.player_event(event),
            TrimMessage::Progress(id, progress) => {
                if let Some(saving) = self.saving.as_mut().filter(|s| s.id == id) {
                    saving.progress = progress;
                }
            }
            TrimMessage::Saved(id) => return self.saved(id),
        }
        TrimNext::Stay
    }

    fn player_event(&mut self, event: PlayerEvent) {
        match event {
            PlayerEvent::Opened(info) => {
                self.cut = Some(Cut::new(&info));
                self.phase = Phase::Ready;
            }
            PlayerEvent::Picture => {
                let Some(picture) = self.player.as_ref().and_then(Player::picture) else {
                    return;
                };
                if let Some(cut) = &mut self.cut
                    && (self.phase == Phase::Playing || self.follow)
                {
                    cut.at = picture.time;
                }
                self.picture = Some(picture);
            }
            PlayerEvent::Thumb(index, picture) => {
                if let Some(slot) = self.thumbs.get_mut(index) {
                    *slot = Some(picture);
                }
            }
            PlayerEvent::Stopped => {
                if self.phase == Phase::Playing {
                    self.phase = Phase::Ready;
                    // the next `Play` then starts from the start grip
                    if let Some(cut) = &mut self.cut {
                        cut.at = cut.end;
                    }
                }
            }
            PlayerEvent::Failed(error) => {
                tracing::warn!(%error, "the preview failed");
                self.error = open_error(&error);
                if self.saving.is_none() {
                    self.phase = Phase::Broken;
                }
            }
        }
    }

    pub(crate) fn command(&mut self, command: TrimCommand) -> TrimNext {
        match (command, self.phase) {
            (TrimCommand::Close | TrimCommand::Escape, Phase::Loading | Phase::Broken) => {
                return TrimNext::Close;
            }
            (TrimCommand::Escape, Phase::Playing) => self.pause(),
            (TrimCommand::Close | TrimCommand::Escape, Phase::Ready)
            | (TrimCommand::Close, Phase::Playing) => return TrimNext::Close,
            (TrimCommand::Close, Phase::Saving) => self.phase = Phase::Asking,
            (TrimCommand::Escape | TrimCommand::CancelSave, Phase::Saving) => self.stop_save(),
            (TrimCommand::KeepSaving | TrimCommand::Escape, Phase::Asking) => {
                self.phase = Phase::Saving;
            }
            (TrimCommand::StopAndClose, Phase::Asking) => {
                self.stop_save();
                return TrimNext::Close;
            }
            (command, Phase::Ready | Phase::Playing) => self.edit(command),
            _ => {}
        }
        TrimNext::Stay
    }

    fn pause(&mut self) {
        if self.phase == Phase::Playing {
            if let Some(player) = &self.player {
                player.pause();
            }
            self.phase = Phase::Ready;
        }
    }

    /// The commands of a preview that is open and not saving.
    fn edit(&mut self, command: TrimCommand) {
        let Some(cut) = &mut self.cut else {
            return;
        };
        match command {
            TrimCommand::PlayPause => {
                if self.phase == Phase::Playing {
                    self.pause();
                } else {
                    cut.at = cut.play_from();
                    self.follow = false;
                    if let Some(player) = &self.player {
                        player.play(cut.at, cut.end);
                    }
                    self.phase = Phase::Playing;
                }
            }
            TrimCommand::MarkStart => cut.set_start(cut.at),
            TrimCommand::MarkEnd => {
                cut.set_end(cut.at + cut.frame);
                // playing stops at the end grip, which is here now
                self.pause();
            }
            TrimCommand::Step(frames) => {
                self.follow = true;
                self.phase = Phase::Ready;
                if let Some(player) = &self.player {
                    player.step(frames);
                }
            }
            TrimCommand::Press(x, width) => {
                self.held = Some(cut.grab(x, width));
                self.drag(x, width);
            }
            TrimCommand::Drag(x, width) => self.drag(x, width),
            TrimCommand::Release => self.held = None,
            TrimCommand::Save => self.save(),
            TrimCommand::CancelSave
            | TrimCommand::KeepSaving
            | TrimCommand::StopAndClose
            | TrimCommand::Escape
            | TrimCommand::Close => {}
        }
    }

    fn drag(&mut self, x: f32, width: f32) {
        let (Some(held), Some(cut)) = (self.held, &mut self.cut) else {
            return;
        };
        let time = cut.time_at(x, width);
        let before = cut.clone();
        match held {
            Grab::Start => {
                cut.set_start(time);
                cut.at = cut.start;
            }
            Grab::End => {
                cut.set_end(time);
                cut.at = cut.last();
            }
            Grab::Position => cut.at = time.min(cut.duration),
        }
        let moved = *cut != before;
        let at = cut.at;
        self.follow = false;
        self.pause();
        // nothing to decode while the grip stays on its key frame
        if moved && let Some(player) = &self.player {
            player.seek(at);
        }
    }

    fn save(&mut self) {
        self.pause();
        let Some(cut) = &self.cut else {
            return;
        };
        let job = Job {
            source: self.source.clone(),
            start: cut.start,
            end: cut.end,
        };
        self.saves += 1;
        self.error = "";
        self.reminded = false;
        let id = self.saves;
        let (send, done) = mpsc::sync_channel(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let (cutter, post, theirs) = (self.cutter.clone(), self.post.clone(), cancel.clone());
        let spawned = thread::Builder::new()
            .name("tt-trim-save".into())
            .spawn(move || {
                let mut shown = 0;
                let result = cutter.cut(&job, &theirs, &mut |progress| {
                    let percent = (progress.clamp(0.0, 1.0) * 100.0) as u32;
                    if percent != shown {
                        shown = percent;
                        post(TrimMessage::Progress(id, progress));
                    }
                });
                // nobody listens once the module is off
                if send.send(result).is_ok() {
                    post(TrimMessage::Saved(id));
                }
            });
        match spawned {
            Ok(_) => {
                self.saving = Some(Saving {
                    id,
                    cancel,
                    result: done,
                    progress: 0.0,
                });
                self.phase = Phase::Saving;
            }
            Err(error) => {
                tracing::error!(%error, "no thread to save the copy");
                self.error = save_error(&ReadError::from(error));
            }
        }
    }

    /// The thread removes what it wrote and ends by itself, unless it is past the last
    /// point where it can stop: what it says is still listened to.
    fn stop_save(&mut self) {
        if let Some(saving) = self.saving.take() {
            saving.cancel.store(true, SeqCst);
            self.stopped.push(saving);
        }
        self.reminded = false;
        self.phase = Phase::Ready;
    }

    fn saved(&mut self, id: u64) -> TrimNext {
        if let Some(at) = self.stopped.iter().position(|s| s.id == id) {
            return match self.stopped.remove(at).result.try_recv() {
                Ok(Ok(trimmed)) => TrimNext::Late(Box::new(trimmed)),
                _ => TrimNext::Stay,
            };
        }
        let Some(saving) = self.saving.take_if(|s| s.id == id) else {
            return TrimNext::Stay;
        };
        self.reminded = false;
        self.phase = Phase::Ready;
        let result = saving.result.try_recv();
        match result {
            Ok(Ok(trimmed)) => TrimNext::Done(Box::new(trimmed)),
            Ok(Err(error)) => {
                tracing::warn!(%error, "no trimmed copy");
                self.error = save_error(&error);
                TrimNext::Stay
            }
            Err(_) => TrimNext::Stay,
        }
    }
}

impl Drop for Trimmer {
    /// Asks the threads to end; only [`Trimmer::end`] waits for them.
    fn drop(&mut self) {
        self.stop_save();
    }
}
