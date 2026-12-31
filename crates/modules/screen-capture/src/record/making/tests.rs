use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tt_core::capture::Rect;
use tt_core::capture::record::stop::StopReason;
use tt_win::record::gif::GifError;

use super::*;
use crate::record::gif::Slot;
use crate::record::session::tests::fake::{inbox, next};

/// How the fake encoder behaves, one entry for each try.
#[derive(Clone, Copy)]
pub(crate) enum Try {
    Works,
    DiskFull,
    /// Waits until it is cancelled or released.
    Held,
    /// Waits until it is released, past the point where cancelling works.
    Late,
}

#[derive(Clone, Default)]
pub(crate) struct Encoder {
    pub tries: Arc<Mutex<VecDeque<Try>>>,
    pub release: Arc<AtomicBool>,
    pub cancelled: Arc<AtomicBool>,
    /// The pictures were dropped.
    pub deleted: Arc<AtomicBool>,
}

pub(crate) struct FakePictures(pub(crate) Encoder);

impl Drop for FakePictures {
    fn drop(&mut self) {
        self.0.deleted.store(true, SeqCst);
    }
}

impl Pictures for FakePictures {
    fn encode(
        self: Box<Self>,
        part: &Path,
        name: &str,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(f32),
    ) -> Result<PathBuf, Failed> {
        let next = self
            .0
            .tries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
            .unwrap_or(Try::Works);
        progress(0.5);
        match next {
            Try::Late => {
                let until = Instant::now() + Duration::from_secs(10);
                while !self.0.release.load(SeqCst) {
                    assert!(Instant::now() < until, "never released");
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            Try::DiskFull => {
                return Err(Failed {
                    error: GifError::DiskFull,
                    pictures: Some(self),
                });
            }
            Try::Held => {
                let until = Instant::now() + Duration::from_secs(10);
                while !self.0.release.load(SeqCst) {
                    assert!(Instant::now() < until, "never released");
                    if cancel.load(SeqCst) {
                        self.0.cancelled.store(true, SeqCst);
                        return Err(Failed {
                            error: GifError::Cancelled,
                            pictures: None,
                        });
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            Try::Works => {}
        }
        let target = part.with_file_name(name);
        std::fs::write(&target, b"GIF89a").map_err(|error| Failed {
            error: GifError::from(error),
            pictures: None,
        })?;
        Ok(target)
    }
}

#[derive(Default)]
pub(crate) struct Seen {
    pub face: Option<MakingFace>,
    pub asked_folder: bool,
    pub gone: bool,
}

pub(crate) struct FakeWindow(pub(crate) Arc<Mutex<Seen>>);

impl MakingView for FakeWindow {
    fn show(&mut self, face: &MakingFace, _: Place) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).face = Some(face.clone());
    }

    fn choose_folder(&mut self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .asked_folder = true;
    }
}

impl Drop for FakeWindow {
    fn drop(&mut self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).gone = true;
    }
}

struct Rig {
    folder: tempfile::TempDir,
    encoder: Encoder,
    seen: Arc<Mutex<Seen>>,
    scraps: Ledger,
    inbox: Receiver<Message>,
    making: Making,
}

fn place() -> Place {
    Place {
        work: Rect::from_edges(0, 0, 1920, 1040),
        dpi: 96,
    }
}

fn pictures(encoder: &Encoder) -> Gif {
    let slot = Slot::default();
    slot.put(Box::new(FakePictures(encoder.clone())));
    Gif {
        reason: StopReason::User,
        duration: Duration::from_secs(3),
        dropped: 0,
        warnings: Vec::new(),
        pictures: slot,
    }
}

impl Rig {
    fn new(tries: &[Try]) -> Self {
        let folder = tempfile::tempdir().expect("a folder");
        let encoder = Encoder::default();
        encoder.tries.lock().expect("free").extend(tries);
        let seen = Arc::<Mutex<Seen>>::default();
        let scraps = Ledger::new(folder.path().join("scraps.txt"));
        let (post, inbox) = inbox();
        let target = Target {
            folder: folder.path().join("out"),
            name: "Recording.gif".to_owned(),
            place: place(),
        };
        let making = Making::start(
            pictures(&encoder),
            target,
            scraps.clone(),
            post,
            Box::new(FakeWindow(seen.clone())),
        )
        .expect("pictures");
        Self {
            folder,
            encoder,
            seen,
            scraps,
            inbox,
            making,
        }
    }

    /// Handles messages until something other than staying happens or `state` is reached.
    #[track_caller]
    fn until(&mut self, state: Option<MakingState>) -> MakingNext {
        loop {
            let Message::Making(message) = next(&self.inbox) else {
                panic!("not for the GIF");
            };
            let done = matches!(message, MakingMessage::Done);
            match self.making.handle(message) {
                MakingNext::Stay if done && Some(self.making.face().state) == state => {
                    return MakingNext::Stay;
                }
                MakingNext::Stay => {}
                other => return other,
            }
        }
    }

    fn command(&mut self, command: MakingCommand) -> MakingNext {
        self.making.handle(MakingMessage::Command(command))
    }
}

#[test]
fn the_gif_is_made_and_its_part_is_forgotten() {
    let mut rig = Rig::new(&[]);
    let MakingNext::Made(saved) = rig.until(None) else {
        panic!("not made");
    };
    assert_eq!(
        saved.path,
        rig.folder.path().join("out").join("Recording.gif")
    );
    assert_eq!((saved.bytes, saved.duration), (6, Duration::from_secs(3)));
    assert!(rig.scraps.parts().is_empty());
    assert!(rig.encoder.deleted.load(SeqCst));
}

#[test]
fn a_full_disk_keeps_the_pictures_for_another_try() {
    let mut rig = Rig::new(&[Try::DiskFull]);
    rig.until(Some(MakingState::Failed));
    assert_eq!(rig.making.face().reason, text::GIF_DISK_FULL);
    assert!(!rig.encoder.deleted.load(SeqCst));
    rig.command(MakingCommand::Retry);
    assert!(matches!(rig.until(None), MakingNext::Made(_)));
}

#[test]
fn a_folder_that_cannot_be_written_offers_another_one() {
    let mut rig = Rig::new(&[Try::DiskFull]);
    rig.until(Some(MakingState::Failed));
    // a file where the folder should be
    let blocked = rig.folder.path().join("file");
    std::fs::write(&blocked, b"x").expect("written");
    rig.command(MakingCommand::ChooseFolder);
    assert!(rig.seen.lock().expect("free").asked_folder);
    rig.making
        .handle(MakingMessage::Folder(Some(blocked.join("below"))));
    // the folder is made on the encoding thread
    assert_eq!(rig.making.face().state, MakingState::Making);
    rig.until(Some(MakingState::Failed));
    assert_eq!(rig.making.face().reason, text::GIF_NOT_WRITTEN);
    let other = rig.folder.path().join("other");
    rig.making
        .handle(MakingMessage::Folder(Some(other.clone())));
    assert!(matches!(rig.until(None), MakingNext::Made(_)));
    assert_eq!(rig.making.folder(), other);
}

#[test]
fn cancel_asks_first_and_discard_stops_the_encoder() {
    let mut rig = Rig::new(&[Try::Held]);
    rig.command(MakingCommand::Cancel);
    assert_eq!(rig.making.face().state, MakingState::Asking);
    rig.command(MakingCommand::Keep);
    assert_eq!(rig.making.face().state, MakingState::Making);
    assert!(!rig.encoder.cancelled.load(SeqCst));
    rig.command(MakingCommand::Cancel);
    assert!(matches!(
        rig.command(MakingCommand::Discard),
        MakingNext::Gone(None)
    ));
    let until = Instant::now() + Duration::from_secs(10);
    while !(rig.encoder.deleted.load(SeqCst) && rig.scraps.parts().is_empty()) {
        assert!(Instant::now() < until, "the encoder did not end");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn quitting_waits_for_the_file() {
    let mut rig = Rig::new(&[Try::Held]);
    rig.encoder.release.store(true, SeqCst);
    assert_eq!(rig.making.quit(), text::STOPPED_AND_SAVED);
    assert!(
        rig.folder
            .path()
            .join("out")
            .join("Recording.gif")
            .is_file()
    );
}

#[test]
fn quitting_after_a_failure_says_the_gif_is_lost() {
    let mut rig = Rig::new(&[Try::DiskFull]);
    rig.until(Some(MakingState::Failed));
    assert_eq!(rig.making.quit(), text::GIF_NOT_SAVED);
}

#[test]
fn the_sweep_removes_only_listed_part_files() {
    let folder = tempfile::tempdir().expect("a folder");
    let list = Ledger::new(folder.path().join("scraps.txt"));
    let part = folder.path().join("a.gif.part");
    let other = folder.path().join("b.gif");
    for file in [&part, &other] {
        std::fs::write(file, b"x").expect("written");
    }
    std::fs::write(
        folder.path().join("scraps.txt"),
        format!("{}\n{}\n", part.display(), other.display()),
    )
    .expect("written");
    list.sweep();
    assert!(!part.exists() && other.exists());
    assert!(list.parts().is_empty());
}

#[test]
fn a_gif_finished_after_discard_is_still_told() {
    let mut rig = Rig::new(&[Try::Late]);
    rig.command(MakingCommand::Cancel);
    assert!(matches!(
        rig.command(MakingCommand::Discard),
        MakingNext::Gone(None)
    ));
    rig.encoder.release.store(true, SeqCst);
    loop {
        match next(&rig.inbox) {
            Message::LateGif(saved, _) => {
                assert!(saved.path.is_file());
                assert_eq!(saved.bytes, 6);
                break;
            }
            Message::Making(MakingMessage::Progress(_)) => {}
            _ => panic!("another message"),
        }
    }
}

#[test]
fn a_part_that_may_still_be_there_stays_listed() {
    let folder = tempfile::tempdir().expect("a folder");
    let list = Ledger::new(folder.path().join("scraps.txt"));
    let kept = folder.path().join("a.gif.part");
    let away = folder.path().join("gone").join("b.gif.part");
    let removed = folder.path().join("c.gif.part");
    std::fs::write(&kept, b"x").expect("written");
    for part in [&kept, &away, &removed] {
        list.add(part);
        list.forget_scrap(part);
    }
    assert_eq!(list.parts(), [kept, away]);
}
