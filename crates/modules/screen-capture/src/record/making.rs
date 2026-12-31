//! Making the GIF of a finished recording: on a thread of its own, with its progress, a way
//! out, and another try when the file cannot be written. The pictures are only given up when
//! the user says so or the app goes, and then it is said.

#[cfg(test)]
pub(crate) mod tests;
pub(crate) mod window;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use tt_win::record::gif::GifError;

use super::gif::{Failed, Gif, Pictures};
use super::ledger::Ledger;
use super::session::{Message, Post, Saved};
use super::text;
use crate::shot::Place;

/// How long quitting waits for a GIF. Thirty seconds of pictures take about two.
const QUIT_WAIT: Duration = Duration::from_secs(15);
/// How long it waits after it asked the encoder to stop.
const CANCEL_WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MakingState {
    Making,
    /// Whether to give the recording up; the encoding goes on meanwhile.
    Asking,
    Failed,
    /// The same question after a failure.
    AskingFailed,
}

/// What the window shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MakingFace {
    pub state: MakingState,
    /// 0 to 1.
    pub progress: f32,
    /// Why it failed.
    pub reason: &'static str,
}

/// The window. Dropping it removes it.
pub(crate) trait MakingView {
    fn show(&mut self, face: &MakingFace, place: Place);
    /// The folder dialog; its answer comes as [`MakingMessage::Folder`].
    fn choose_folder(&mut self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MakingCommand {
    Cancel,
    Keep,
    Discard,
    Retry,
    ChooseFolder,
}

pub(crate) enum MakingMessage {
    Progress(f32),
    /// The thread is done.
    Done,
    Command(MakingCommand),
    Folder(Option<PathBuf>),
}

pub(crate) enum MakingNext {
    Stay,
    Made(Box<Saved>),
    /// Given up, with what is left to say.
    Gone(Option<&'static str>),
}

/// The file and its size.
type Encoded = Result<(PathBuf, u64), Failed>;

enum Stage {
    Encoding(Receiver<Encoded>),
    /// The pictures wait for another try.
    Failed(Box<dyn Pictures>),
    Over,
}

pub(crate) struct Making {
    stage: Stage,
    face: MakingFace,
    /// Set when the recording is given up: a file that is finished all the same is then
    /// told by [`Message::LateGif`].
    given_up: Arc<Mutex<bool>>,
    cancel: Arc<AtomicBool>,
    folder: PathBuf,
    name: String,
    duration: Duration,
    warnings: Vec<&'static str>,
    place: Place,
    scraps: Ledger,
    post: Post,
    view: Box<dyn MakingView>,
}

/// The thread's work: the folder, the part file and the pictures into it. The file and its
/// size.
fn write(
    pictures: Box<dyn Pictures>,
    folder: &Path,
    name: &str,
    scraps: &Ledger,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<(PathBuf, u64), Failed> {
    // the folder may have gone since the recording started; on a drive that sleeps or a
    // share this takes a while, which is why it is not done on the UI thread
    let part =
        std::fs::create_dir_all(folder).and_then(|()| tt_win::record::gif::part_path(folder, name));
    let part = match part {
        Ok(part) => part,
        Err(error) => {
            return Err(Failed {
                error: error.into(),
                pictures: Some(pictures),
            });
        }
    };
    // noted, so that a crash leaves no half file unknown
    scraps.add(&part);
    let result = pictures.encode(&part, name, cancel, progress);
    // the part file is renamed or removed by now
    scraps.forget_scrap(&part);
    let path = result?;
    let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
    Ok((path, bytes))
}

/// What the recording knows about the file to be made.
pub(crate) struct Target {
    pub folder: PathBuf,
    pub name: String,
    pub place: Place,
}

impl Making {
    /// Starts encoding; `None` when there is no picture. Nothing is shown until
    /// [`Self::present`].
    pub(crate) fn start(
        gif: Gif,
        target: Target,
        scraps: Ledger,
        post: Post,
        view: Box<dyn MakingView>,
    ) -> Option<Self> {
        let pictures = gif.pictures.take()?;
        let mut making = Self {
            stage: Stage::Over,
            given_up: Arc::default(),
            face: MakingFace {
                state: MakingState::Making,
                progress: 0.0,
                reason: "",
            },
            cancel: Arc::default(),
            folder: target.folder,
            name: target.name,
            duration: gif.duration,
            warnings: gif.warnings,
            place: target.place,
            scraps,
            post,
            view,
        };
        making.encode(pictures);
        Some(making)
    }

    pub(crate) fn present(&mut self) {
        self.view.show(&self.face, self.place);
    }

    pub(crate) fn place(&self) -> Place {
        self.place
    }

    fn fail(&mut self, pictures: Box<dyn Pictures>, error: &GifError) {
        tracing::warn!(%error, "no GIF");
        self.face.state = MakingState::Failed;
        self.face.reason = match error {
            GifError::DiskFull => text::GIF_DISK_FULL,
            _ => text::GIF_NOT_WRITTEN,
        };
        self.stage = Stage::Failed(pictures);
    }

    fn encode(&mut self, pictures: Box<dyn Pictures>) {
        self.face = MakingFace {
            state: MakingState::Making,
            progress: 0.0,
            reason: "",
        };
        self.cancel = Arc::default();
        let (cancel, scraps, post) = (self.cancel.clone(), self.scraps.clone(), self.post.clone());
        let (folder, name) = (self.folder.clone(), self.name.clone());
        let (given_up, place) = (self.given_up.clone(), self.place);
        let (duration, warnings) = (self.duration, self.warnings.clone());
        let (send, done) = mpsc::sync_channel(1);
        let spawned = thread::Builder::new()
            .name("tt-gif-encode".into())
            .spawn(move || {
                let mut shown = 0;
                let result = write(
                    pictures,
                    &folder,
                    &name,
                    &scraps,
                    &cancel,
                    &mut |progress| {
                        let percent = (progress.clamp(0.0, 1.0) * 100.0) as u32;
                        if percent != shown {
                            shown = percent;
                            post(Message::Making(MakingMessage::Progress(progress)));
                        }
                    },
                );
                // held while sending, so that giving up cannot slip in between
                let given_up = given_up.lock().unwrap_or_else(PoisonError::into_inner);
                if *given_up {
                    if let Ok((path, bytes)) = result {
                        let saved = Saved {
                            path,
                            bytes,
                            duration,
                            warnings,
                        };
                        post(Message::LateGif(Box::new(saved), place));
                    }
                } else if send.send(result).is_ok() {
                    post(Message::Making(MakingMessage::Done));
                }
            });
        if let Err(error) = spawned {
            // The pictures went with the thread: `Done` finds that out.
            tracing::error!(%error, "no thread to make the GIF");
            (self.post)(Message::Making(MakingMessage::Done));
        }
        self.stage = Stage::Encoding(done);
    }

    fn saved(&self, (path, bytes): (PathBuf, u64)) -> Saved {
        Saved {
            path,
            bytes,
            duration: self.duration,
            warnings: self.warnings.clone(),
        }
    }

    fn done(&mut self) -> MakingNext {
        let Stage::Encoding(done) = &self.stage else {
            return MakingNext::Stay;
        };
        match done.try_recv() {
            Ok(Ok(file)) => MakingNext::Made(Box::new(self.saved(file))),
            Ok(Err(failed)) => match failed.pictures {
                Some(pictures) => {
                    self.fail(pictures, &failed.error);
                    self.present();
                    MakingNext::Stay
                }
                None => MakingNext::Gone(match failed.error {
                    GifError::Cancelled => None,
                    GifError::Empty => Some(text::GIF_EMPTY),
                    GifError::DiskFull | GifError::Io(_) => Some(text::GIF_NOT_SAVED),
                }),
            },
            // the thread ended without an answer
            Err(mpsc::TryRecvError::Disconnected) => MakingNext::Gone(Some(text::GIF_NOT_SAVED)),
            Err(mpsc::TryRecvError::Empty) => MakingNext::Stay,
        }
    }

    pub(crate) fn handle(&mut self, message: MakingMessage) -> MakingNext {
        match message {
            MakingMessage::Progress(progress) => {
                if matches!(self.stage, Stage::Encoding(_)) {
                    self.face.progress = progress;
                    self.present();
                }
                MakingNext::Stay
            }
            MakingMessage::Done => self.done(),
            MakingMessage::Command(command) => self.command(command),
            MakingMessage::Folder(folder) => {
                if let Some(folder) = folder {
                    self.retry_in(folder);
                }
                MakingNext::Stay
            }
        }
    }

    fn retry_in(&mut self, folder: PathBuf) {
        match std::mem::replace(&mut self.stage, Stage::Over) {
            Stage::Failed(pictures) => {
                self.folder = folder;
                self.encode(pictures);
                self.present();
            }
            stage => self.stage = stage,
        }
    }

    fn command(&mut self, command: MakingCommand) -> MakingNext {
        use MakingState::{Asking, AskingFailed, Failed as Broken, Making as Running};
        self.face.state = match (command, self.face.state) {
            (MakingCommand::Cancel, Running | Asking) => Asking,
            (MakingCommand::Cancel, Broken | AskingFailed) => AskingFailed,
            (MakingCommand::Keep, Asking) => Running,
            (MakingCommand::Keep, AskingFailed) => Broken,
            (MakingCommand::Discard, Asking | AskingFailed) => {
                self.cancel.store(true, SeqCst);
                // a GIF that was finished meanwhile is kept: it is already on the disk
                let mut given_up = self.given_up.lock().unwrap_or_else(PoisonError::into_inner);
                if let Stage::Encoding(done) = &self.stage
                    && let Ok(Ok(file)) = done.try_recv()
                {
                    drop(given_up);
                    return MakingNext::Made(Box::new(self.saved(file)));
                }
                *given_up = true;
                drop(given_up);
                self.stage = Stage::Over;
                return MakingNext::Gone(None);
            }
            (MakingCommand::Retry, Broken) => {
                self.retry_in(self.folder.clone());
                return MakingNext::Stay;
            }
            (MakingCommand::ChooseFolder, Broken) => {
                self.view.choose_folder();
                return MakingNext::Stay;
            }
            (_, state) => state,
        };
        self.present();
        MakingNext::Stay
    }

    /// Module off and quit: waits for the file, a bounded time. What to say.
    pub(crate) fn quit(&mut self) -> &'static str {
        let Stage::Encoding(done) = std::mem::replace(&mut self.stage, Stage::Over) else {
            return text::GIF_NOT_SAVED;
        };
        let result = done.recv_timeout(QUIT_WAIT).or_else(|_| {
            self.cancel.store(true, SeqCst);
            done.recv_timeout(CANCEL_WAIT)
        });
        match result {
            Ok(Ok(_)) => text::STOPPED_AND_SAVED,
            Err(mpsc::RecvTimeoutError::Timeout) => text::GIF_UNFINISHED,
            Ok(Err(_)) | Err(mpsc::RecvTimeoutError::Disconnected) => text::GIF_NOT_SAVED,
        }
    }

    #[cfg(test)]
    pub(crate) fn face(&self) -> &MakingFace {
        &self.face
    }

    #[cfg(test)]
    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }
}

impl Drop for Making {
    fn drop(&mut self) {
        // the thread then stops at its next picture, and removes what it wrote
        self.cancel.store(true, SeqCst);
    }
}
