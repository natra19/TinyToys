pub(crate) mod fake;

use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use tt_core::capture::record::stop::StopReason;
use tt_win::record::audio::{SoundStatus, SourceState};
use tt_win::record::video::Kept;
use tt_win::session_watch::SessionEvent;

use self::fake::{FakeStudio, FakeView, Shared, inbox, next, saved, wait_line};
use super::*;
use crate::flow::tests::fake::rect;
use crate::record::tape::{Finished, Format, Order, Report, StartError};
use crate::record::text;

struct Rig {
    deck: Shared,
    inbox: Receiver<Message>,
    run: Run,
}

fn order() -> Order {
    Order {
        format: Format::Mp4,
        region: rect(10, 10, 640, 480),
        folder: fake::folder().to_path_buf(),
        name: "Recording.mp4".to_owned(),
        frame_rate: 30,
        system: true,
        microphone: true,
        clicks: true,
    }
}

impl Rig {
    fn new(countdown: u32) -> Self {
        Self::with(countdown, Shared::default())
    }

    fn with(countdown: u32, deck: Shared) -> Self {
        let (post, inbox) = inbox();
        let run = Run::new(
            order(),
            Vec::new(),
            countdown,
            "Win+Shift+E".to_owned(),
            Arc::new(FakeStudio(deck.clone())),
            Box::new(FakeView(deck.clone())),
            post,
        );
        Self { deck, inbox, run }
    }

    /// A recording that is running.
    fn recording() -> Self {
        let mut rig = Self::new(0);
        rig.deliver();
        assert_eq!(rig.run.phase(), Phase::Recording);
        rig
    }

    /// Handles the next message of the recording's threads.
    #[track_caller]
    fn deliver(&mut self) -> Next {
        let message = next(&self.inbox);
        self.run.handle(message)
    }

    #[track_caller]
    fn command(&mut self, command: Command) -> Next {
        self.run.handle(Message::Command(command))
    }

    fn face(&self) -> Face {
        self.deck.get().face.clone().expect("a bar")
    }

    #[track_caller]
    fn ended(&mut self, reason: StopReason, kept: Kept) -> Ending {
        self.deck.end(reason, kept);
        match self.deliver() {
            Next::Over(ending) => *ending,
            Next::Stay => panic!("not over"),
        }
    }
}

#[test]
fn the_countdown_counts_and_then_the_recording_starts() {
    let mut rig = Rig::new(3);
    assert_eq!(rig.run.phase(), Phase::Counting);
    assert_eq!(rig.deck.get().countdown, Some(3));
    rig.run.handle(Message::Tick);
    rig.run.handle(Message::Tick);
    assert_eq!(rig.deck.get().countdown, Some(1));
    assert!(
        rig.deck.get().orders.is_empty(),
        "no device before its time"
    );
    rig.run.handle(Message::Tick);
    assert_eq!(rig.deck.get().countdown, None);
    rig.deliver();
    assert_eq!(rig.run.phase(), Phase::Recording);
    assert!(rig.deck.get().running);
    assert_eq!(rig.deck.get().orders, [order()]);
}

#[test]
fn cancelling_the_countdown_opens_nothing() {
    let mut rig = Rig::new(3);
    let Next::Over(ending) = rig.command(Command::Discard) else {
        panic!("not over");
    };
    assert!(ending.notice.is_none() && ending.saved.is_none());
    assert!(rig.deck.get().orders.is_empty());
}

#[test]
fn pause_and_resume_reach_the_recorder_and_show() {
    let mut rig = Rig::recording();
    rig.deck.get().status.elapsed = Duration::from_secs(42);
    rig.command(Command::Pause);
    assert_eq!(rig.run.phase(), Phase::Paused);
    assert_eq!(rig.face().time, "00:42");
    assert_eq!(rig.face().pause_tip, "Resume  Alt+Shift+E");
    rig.command(Command::Pause);
    assert_eq!(rig.run.phase(), Phase::Recording);
    assert_eq!(rig.deck.lines(), ["start", "pause", "resume"]);
}

#[test]
fn stopping_finishes_off_this_thread_and_the_card_follows() {
    let mut rig = Rig::recording();
    rig.command(Command::Stop);
    assert_eq!(rig.run.phase(), Phase::Saving);
    assert_eq!(rig.face().phase, Phase::Saving, "something stays visible");
    assert!(!rig.deck.get().running, "its shortcuts are released");
    wait_line(&rig.deck, "finish User");
    let ending = rig.ended(StopReason::User, saved());
    assert!(ending.notice.is_none());
    let saved = ending.saved.expect("a file");
    assert_eq!(saved.bytes, 8_808_038);
    assert!(saved.warnings.is_empty());
}

#[test]
fn discarding_asks_first() {
    let mut rig = Rig::recording();
    rig.command(Command::Discard);
    assert!(rig.face().asking);
    rig.command(Command::Keep);
    assert!(!rig.face().asking);
    rig.command(Command::ConfirmDiscard);
    assert_eq!(rig.run.phase(), Phase::Recording, "nothing was asked");
    rig.command(Command::Discard);
    rig.command(Command::ConfirmDiscard);
    wait_line(&rig.deck, "finish Discard");
    let ending = rig.ended(StopReason::Discard, Kept::Nothing);
    assert!(ending.notice.is_none() && ending.saved.is_none());
}

#[test]
fn lock_and_sleep_finish_and_keep_with_their_texts() {
    for (event, reason, text) in [
        (
            SessionEvent::Locked,
            StopReason::Locked,
            "Recording stopped: the PC was locked.",
        ),
        (
            SessionEvent::Suspending,
            StopReason::Slept,
            "Recording stopped: the PC went to sleep.",
        ),
    ] {
        let mut rig = Rig::recording();
        rig.run.handle(Message::Session(event));
        wait_line(&rig.deck, &format!("finish {reason:?}"));
        let ending = rig.ended(reason, saved());
        assert_eq!(ending.notice.as_deref(), Some(text));
        assert!(ending.saved.is_some());
    }
}

#[test]
fn a_recorder_that_ends_by_itself_is_explained() {
    for (reason, text) in [
        (
            StopReason::DisplayChanged,
            "Recording stopped: the display changed.",
        ),
        (
            StopReason::DiskFull,
            r"Recording stopped: the disk is full. Kept the first 0:42 in Videos\TinyToys.",
        ),
        (
            StopReason::FileTooLarge,
            "Recording stopped: the file reached the drive\u{2019}s limit. Kept the first 0:42 \
             in Videos\\TinyToys.",
        ),
        (
            StopReason::TimeLimit,
            "Recording stopped: the time limit was reached.",
        ),
        (
            StopReason::SizeLimit,
            "Recording stopped: the size limit was reached.",
        ),
        (
            StopReason::Failed,
            "Recording stopped unexpectedly. The part recorded so far was kept.",
        ),
    ] {
        let mut rig = Rig::recording();
        let ending = rig.ended(reason, saved());
        assert_eq!(ending.notice.as_deref(), Some(text));
        assert!(ending.saved.is_some());
        wait_line(&rig.deck, &format!("finish {reason:?}"));
    }
}

#[test]
fn nothing_written_and_a_file_that_stays_a_part_are_said() {
    let ending = Rig::recording().ended(StopReason::Failed, Kept::Nothing);
    assert_eq!(ending.notice.as_deref(), Some(text::NOT_STARTED));
    let part = Kept::Part("C:\\rec\\a.mp4.part".into());
    let ending = Rig::recording().ended(StopReason::User, part);
    assert_eq!(ending.notice.as_deref(), Some(text::NOT_MOVED));
}

#[test]
fn lost_devices_show_on_the_bar_and_stay_lost() {
    let mut rig = Rig::recording();
    assert_eq!(rig.face().sound_label, "System sound on, microphone on");
    let status =
        |system, microphone| Message::Report(Report::Sound(SoundStatus { system, microphone }));
    rig.run.handle(status(SourceState::Live, SourceState::Lost));
    assert_eq!(rig.face().hint, "Microphone lost");
    assert!(!rig.face().microphone && rig.face().system);
    rig.run.handle(status(SourceState::Lost, SourceState::Live));
    assert_eq!(rig.face().hint, "System sound lost \u{b7} Microphone lost");
    assert_eq!(rig.run.phase(), Phase::Recording, "recording goes on");
    let ending = rig.ended(StopReason::User, saved());
    assert_eq!(
        ending.saved.expect("a file").warnings,
        [text::SYSTEM_LOST, text::MICROPHONE_LOST]
    );
}

#[test]
fn a_failed_sound_thread_finishes_the_recording() {
    let mut rig = Rig::recording();
    rig.run.handle(Message::Report(Report::SoundFailed));
    wait_line(&rig.deck, "finish Failed");
}

#[test]
fn washed_out_colours_and_dropped_pictures_are_told() {
    let deck = Shared::default();
    deck.get().washed_out = true;
    let mut rig = Rig::with(0, deck);
    rig.deliver();
    rig.deck.get().status.dropped = 3;
    rig.run.handle(Message::Poll);
    assert_eq!(
        rig.face().hint,
        "Colours may look washed out on this HDR display. \u{b7} Some pictures were dropped."
    );
}

#[test]
fn a_taken_shortcut_is_said_in_its_tooltip() {
    let deck = Shared::default();
    deck.get().taken.discard = true;
    let mut rig = Rig::with(0, deck);
    rig.deliver();
    assert_eq!(
        rig.face().discard_tip,
        "Discard recording. Ctrl+Alt+Shift+D is in use."
    );
    assert_eq!(rig.face().pause_tip, "Pause  Alt+Shift+E");
}

#[test]
fn each_start_failure_has_its_text() {
    for (error, text) in [
        (StartError::NoMediaFoundation, text::NEEDS_MEDIA_PACK),
        (StartError::OldWindows, text::NEEDS_NEWER_WINDOWS),
        (StartError::OneScreen, text::ONE_SCREEN),
        (StartError::TooSmall, text::TOO_SMALL),
        (StartError::NoSpace, text::NO_SPACE),
        (StartError::Folder, text::BAD_FOLDER),
        (StartError::Failed, text::NOT_STARTED),
        (
            StartError::Microphone,
            tt_win::record::audio::MICROPHONE_UNAVAILABLE,
        ),
    ] {
        let deck = Shared::default();
        deck.get().fail = Some(error);
        let mut rig = Rig::with(0, deck);
        let Next::Over(ending) = rig.deliver() else {
            panic!("not over");
        };
        assert_eq!(ending.notice.as_deref(), Some(text));
        assert_eq!(ending.microphone, error == StartError::Microphone);
    }
}

#[test]
fn a_stop_while_starting_is_done_when_the_recording_is_there() {
    let mut rig = Rig::new(0);
    rig.run.handle(Message::Session(SessionEvent::Locked));
    assert_eq!(rig.run.phase(), Phase::Starting);
    rig.deliver();
    assert_eq!(rig.run.phase(), Phase::Saving);
    wait_line(&rig.deck, "finish Locked");
}

#[test]
fn an_end_before_the_handle_arrives_is_not_lost() {
    let mut rig = Rig::new(0);
    // the recorder's report overtakes `Started`
    let started = next(&rig.inbox);
    rig.deck.end(StopReason::DiskFull, saved());
    let report = next(&rig.inbox);
    assert!(matches!(rig.run.handle(report), Next::Stay));
    let Next::Over(ending) = rig.run.handle(started) else {
        panic!("not over");
    };
    assert!(ending.saved.is_some());
    wait_line(&rig.deck, "finish DiskFull");
}

#[test]
fn dropping_a_recording_finishes_it_before_returning() {
    let rig = Rig::recording();
    let deck = rig.deck.clone();
    drop(rig);
    assert_eq!(deck.lines(), ["start", "finish Quit", "view gone"]);
}

#[test]
fn dropping_while_starting_waits_for_the_recording_and_finishes_it() {
    let rig = Rig::new(0);
    let deck = rig.deck.clone();
    drop(rig);
    assert!(deck.lines().contains(&"finish Quit".to_owned()));
}

#[test]
fn a_display_change_cancels_a_countdown_and_leaves_a_recording_to_the_recorder() {
    let mut rig = Rig::new(5);
    let Next::Over(ending) = rig.run.display_changed(Vec::new()) else {
        panic!("not over");
    };
    assert_eq!(ending.notice.as_deref(), Some(text::DISPLAY_CHANGED));
    let mut rig = Rig::recording();
    assert!(matches!(rig.run.display_changed(Vec::new()), Next::Stay));
    assert_eq!(rig.run.phase(), Phase::Recording);
}

#[test]
fn quitting_says_saved_only_when_a_file_was_saved() {
    for (finished, text) in [
        (Finished::Saved, text::STOPPED_AND_SAVED),
        (Finished::NotSaved, text::RECORDING_STOPPED),
        (Finished::Unknown, text::RECORDING_STOPPED),
    ] {
        let mut rig = Rig::recording();
        rig.deck.get().finished = Some(finished);
        assert_eq!(rig.run.quit().notice, Some(text));
        assert_eq!(rig.run.quit().notice, None, "said once");
    }
    // while the file is being finished
    let mut rig = Rig::recording();
    rig.command(Command::Stop);
    assert_eq!(rig.run.quit().notice, Some(text::STOPPED_AND_SAVED));
}

#[test]
fn quitting_after_a_discard_says_nothing() {
    let mut rig = Rig::recording();
    rig.command(Command::Discard);
    rig.command(Command::ConfirmDiscard);
    assert_eq!(rig.run.quit().notice, None);
    let mut rig = Rig::new(0);
    rig.command(Command::Discard);
    assert_eq!(rig.run.quit().notice, None);
    assert!(rig.deck.lines().contains(&"finish Discard".to_owned()));
    assert_eq!(Rig::new(3).run.quit().notice, None, "nothing was recorded");
}

#[test]
fn quitting_while_a_start_fails_does_not_say_saved() {
    let deck = Shared::default();
    deck.get().fail = Some(StartError::Failed);
    let mut rig = Rig::with(0, deck);
    assert_eq!(rig.run.quit().notice, Some(text::RECORDING_STOPPED));
}

#[test]
fn a_start_that_fails_after_a_stop_ends_without_a_word() {
    for command in [Command::Stop, Command::Discard] {
        let deck = Shared::default();
        deck.get().fail = Some(StartError::Microphone);
        let mut rig = Rig::with(0, deck);
        rig.command(command);
        let Next::Over(ending) = rig.deliver() else {
            panic!("not over");
        };
        assert!(ending.notice.is_none() && !ending.microphone);
    }
}

#[test]
fn a_file_saved_before_a_pending_discard_is_shown_and_not_deleted() {
    let mut rig = Rig::new(0);
    let started = next(&rig.inbox);
    rig.command(Command::Discard);
    rig.deck.end(StopReason::DisplayChanged, saved());
    let report = next(&rig.inbox);
    rig.run.handle(report);
    let Next::Over(ending) = rig.run.handle(started) else {
        panic!("not over");
    };
    assert!(ending.saved.is_some() && ending.notice.is_some());
    wait_line(&rig.deck, "finish DisplayChanged");
}

#[test]
fn a_countdown_that_cannot_be_shown_ends_the_recording() {
    let deck = Shared::default();
    deck.get().no_countdown = true;
    let mut rig = Rig::with(3, deck);
    let Next::Over(ending) = rig.deliver() else {
        panic!("not over");
    };
    assert_eq!(ending.notice.as_deref(), Some(text::NOT_STARTED));
    assert!(rig.deck.get().orders.is_empty());
}

#[test]
fn a_bar_that_cannot_be_shown_ends_the_recording_with_a_clear_message() {
    let deck = Shared::default();
    deck.get().no_bar = true;
    let mut rig = Rig::with(0, deck);
    // `NoBar` was posted by `start()`; wait until `Started` arrives too.
    let first = rig.deliver();
    assert!(matches!(first, Next::Stay));
    let second = rig.deliver();
    assert!(matches!(second, Next::Stay));
    wait_line(&rig.deck, "finish Discard");
    let ending = rig.ended(StopReason::Discard, Kept::Nothing);
    assert_eq!(ending.notice.as_deref(), Some(text::NO_BAR));
    assert!(ending.saved.is_none());
}

#[test]
fn a_bar_that_cannot_be_shown_when_start_fails_still_reports_no_bar() {
    let deck = Shared::default();
    deck.get().no_bar = true;
    deck.get().fail = Some(StartError::Failed);
    let mut rig = Rig::with(0, deck);
    // Deliver until over (either order of NoBar / Started)
    let mut ending = None;
    for _ in 0..3 {
        if let Next::Over(done) = rig.deliver() {
            ending = Some(*done);
            break;
        }
    }
    let ending = ending.expect("ended");
    assert_eq!(ending.notice.as_deref(), Some(text::NO_BAR));
}

#[test]
fn the_line_under_the_bar_says_how_to_stop_and_what_the_question_means() {
    let mut rig = Rig::new(0);
    rig.run.handle(Message::Poll);
    assert_eq!(rig.face().footer, "", "nothing to say while starting");
    rig.deliver();
    assert_eq!(rig.face().footer, "Stop  Win+Shift+E");
    rig.command(Command::Discard);
    assert_eq!(rig.face().footer, "The recording goes on until you choose.");
    rig.command(Command::Keep);
    rig.command(Command::Pause);
    rig.command(Command::Discard);
    assert_eq!(
        rig.face().footer,
        "The recording stays paused until you choose."
    );
    rig.command(Command::Keep);
    rig.command(Command::Stop);
    assert_eq!(rig.face().footer, "", "nothing to say while saving");
}

fn gif_order(countdown: u32) -> Rig {
    let (post, inbox) = inbox();
    let deck = Shared::default();
    let mut order = order();
    order.format = Format::Gif {
        temp: fake::folder().join("temp"),
    };
    let run = Run::new(
        order,
        Vec::new(),
        countdown,
        String::new(),
        Arc::new(FakeStudio(deck.clone())),
        Box::new(FakeView(deck.clone())),
        post,
    );
    Rig { deck, inbox, run }
}

fn gif_recording() -> Rig {
    let mut rig = gif_order(0);
    rig.deliver();
    assert_eq!(rig.run.phase(), Phase::Recording);
    rig
}

#[test]
fn a_gif_shows_its_time_against_the_limit_and_says_why_it_stopped_there() {
    let mut rig = gif_recording();
    rig.deck.get().status.elapsed = Duration::from_secs(12);
    rig.run.handle(Message::Poll);
    assert_eq!(rig.face().time, "00:12 / 00:30");
    assert_eq!(rig.face().sound_label, "A GIF has no sound");
    rig.deck.end_gif(StopReason::TimeLimit);
    let Next::Over(ending) = rig.deliver() else {
        panic!("not over");
    };
    assert_eq!(ending.notice, None, "it is said on the card");
    let gif = ending.gif.expect("pictures");
    assert_eq!(gif.warnings, [text::GIF_LIMIT]);
    assert!(gif.pictures.full());
}

#[test]
fn a_discarded_gif_leaves_nothing_to_encode() {
    let mut rig = gif_recording();
    rig.command(Command::Discard);
    rig.command(Command::ConfirmDiscard);
    rig.deck.end_gif(StopReason::Discard);
    loop {
        if let Next::Over(ending) = rig.deliver() {
            assert!(ending.gif.is_none() && ending.notice.is_none());
            break;
        }
    }
}

#[test]
fn quitting_while_a_gif_records_hands_its_pictures_over() {
    let mut rig = gif_recording();
    let quit = rig.run.quit();
    assert_eq!(quit.notice, None);
    assert!(quit.gif.expect("pictures").pictures.full());
}
