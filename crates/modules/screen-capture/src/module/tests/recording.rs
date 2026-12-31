use tt_core::capture::record::stop::StopReason;
use tt_win::capture_overlay::CloseReason;

use super::*;
use crate::record::session::tests::fake::{next, saved, wait_line};
use crate::record::session::{Command, Phase};
use crate::record::tape::{Finished, StartError};
use crate::record::text;

impl Rig {
    /// Without countdown or sound.
    fn ready() -> Self {
        let mut rig = Self::new();
        let mut settings = crate::record::Settings::default();
        settings.choices.countdown = 0;
        rig.engine.set_record_settings(settings);
        rig
    }

    /// Handles the next message of the recording's threads.
    #[track_caller]
    fn deliver_record(&mut self) {
        let receiver = self
            .log
            .borrow()
            .inbox
            .as_ref()
            .expect("a recording")
            .1
            .clone();
        let message = next(&receiver);
        let id = self.engine.record_id;
        self.engine.record_message(id, message);
    }

    /// The record shortcut, an area, `Enter`, and the recorder started.
    fn record_area(&mut self) {
        self.engine.record();
        self.drag(at(10, 10), at(309, 209));
        self.key(Key::Enter);
        self.deliver_record();
        assert_eq!(self.engine.record_phase(), Some(Phase::Recording));
    }

    fn deck_lines(&self) -> Vec<String> {
        self.log.borrow().deck.lines()
    }

    #[track_caller]
    fn recorder_ends(&mut self, reason: StopReason) {
        let deck = self.log.borrow().deck.clone();
        deck.end(reason, saved());
        self.deliver_record();
    }
}

#[test]
fn the_record_shortcut_opens_the_setup_and_again_stops_the_recording() {
    let mut rig = Rig::ready();
    rig.record_area();
    assert!(rig.all_gone(), "the overlay is gone while recording");
    let order = rig.log.borrow().deck.get().orders[0].clone();
    assert_eq!(order.name, "Recording 2026-12-29 14-20-05.mp4");
    assert_eq!((order.region.width, order.region.height), (300, 200));
    rig.engine.record();
    assert_eq!(rig.engine.record_phase(), Some(Phase::Saving));
    wait_line(&rig.log.borrow().deck.clone(), "finish User");
    rig.recorder_ends(StopReason::User);
    assert_eq!(rig.engine.record_phase(), None);
    let log = rig.log.borrow();
    let clip = &log.recorded[0];
    assert_eq!(clip.saved.bytes, 8_808_038);
    let picture = clip.picture.as_ref().expect("the look of the area");
    assert_eq!((picture.width(), picture.height()), (300, 200));
}

#[test]
fn the_shortcut_cancels_a_setup_and_turns_a_capture_into_one() {
    let mut rig = Rig::ready();
    rig.engine.record();
    rig.engine.record();
    assert!(rig.all_gone());
    rig.engine.capture();
    rig.engine.record();
    assert_eq!(
        rig.log.borrow().chrome.strip.expect("strip").mode,
        crate::flow::Mode::Record
    );
}

#[test]
fn a_still_capture_works_while_recording_and_a_second_recording_does_not_start() {
    let mut rig = Rig::ready();
    rig.record_area();
    rig.engine.capture();
    rig.drag(at(10, 10), at(309, 209));
    rig.key(Key::Enter);
    assert_eq!(rig.log.borrow().finished.len(), 1);
    assert_eq!(rig.engine.record_phase(), Some(Phase::Recording));
    rig.engine.capture();
    rig.key(Key::Char('R'));
    assert!(rig.all_gone());
    assert!(rig.lines().contains(&text::ALREADY_RECORDING.to_owned()));
}

#[test]
fn the_setup_choices_are_remembered() {
    let mut rig = Rig::ready();
    rig.engine.record();
    rig.drag(at(10, 10), at(309, 209));
    rig.key(Key::Char('M'));
    let remembered = rig.log.borrow().remembered.expect("kept");
    assert!(remembered.microphone);
    // the next setup starts from them
    rig.engine.end();
    rig.engine.record();
    rig.drag(at(10, 10), at(309, 209));
    let chrome = rig.log.borrow().chrome.clone();
    let Some(crate::toolbar::Bar::Record(_, choices, _)) = chrome.bar else {
        panic!("no setup");
    };
    assert_eq!(choices, remembered);
}

#[test]
fn a_refused_microphone_brings_the_setup_back_with_the_reason() {
    let mut rig = Rig::ready();
    rig.log.borrow().deck.get().fail = Some(StartError::Microphone);
    rig.engine.record();
    rig.drag(at(10, 10), at(309, 209));
    rig.key(Key::Enter);
    rig.deliver_record();
    assert_eq!(rig.engine.record_phase(), None);
    let chrome = rig.log.borrow().chrome.clone();
    assert!(matches!(chrome.bar, Some(crate::toolbar::Bar::Record(..))));
    assert_eq!(
        chrome.panel.expect("why").title,
        tt_win::record::audio::MICROPHONE_UNAVAILABLE
    );
}

#[test]
fn switching_off_finishes_the_recording_first_and_says_so() {
    let mut rig = Rig::ready();
    rig.record_area();
    rig.engine.end();
    assert_eq!(
        rig.engine.record_phase(),
        Some(Phase::Recording),
        "ending a capture leaves the recording"
    );
    rig.engine.finish_recording();
    assert!(rig.deck_lines().contains(&"finish Quit".to_owned()));
    assert!(rig.lines().contains(&text::STOPPED_AND_SAVED.to_owned()));
    assert_eq!(rig.engine.record_phase(), None);
}

#[test]
fn dropping_the_engine_finishes_the_recording() {
    let mut rig = Rig::ready();
    rig.record_area();
    let deck = rig.log.borrow().deck.clone();
    drop(rig);
    assert!(deck.lines().contains(&"finish Quit".to_owned()));
}

#[test]
fn the_end_of_a_recording_is_told_with_its_card() {
    let mut rig = Rig::ready();
    rig.record_area();
    rig.recorder_ends(StopReason::DisplayChanged);
    assert!(
        rig.lines()
            .contains(&"Recording stopped: the display changed.".to_owned())
    );
    assert_eq!(rig.log.borrow().recorded.len(), 1);
}

#[test]
fn a_message_of_an_earlier_recording_is_dropped() {
    let mut rig = Rig::ready();
    rig.record_area();
    let id = rig.engine.record_id - 1;
    rig.engine
        .record_message(id, crate::record::session::Message::Command(Command::Stop));
    assert_eq!(rig.engine.record_phase(), Some(Phase::Recording));
}

#[test]
fn a_lock_cancels_the_delay_countdown() {
    let mut rig = Rig::new();
    rig.engine.capture();
    rig.input(Input::Do(Action::Delay(3)));
    let watched = rig.log.borrow().watching.expect("watching");
    rig.engine.event(watched, Event::Gone(CloseReason::Locked));
    assert!(rig.all_gone());
    assert_eq!(rig.log.borrow().countdown, None);
    assert_eq!(rig.log.borrow().watching, None, "the watch is closed");
}

#[test]
fn a_delay_in_the_setup_comes_back_to_the_setup() {
    let mut rig = Rig::ready();
    rig.engine.record();
    rig.input(Input::Do(Action::Delay(3)));
    for _ in 0..3 {
        rig.send(Event::Tick);
    }
    assert_eq!(
        rig.log.borrow().chrome.strip.expect("strip").mode,
        crate::flow::Mode::Record
    );
}

#[test]
fn switching_off_does_not_claim_a_file_that_was_not_saved() {
    let mut rig = Rig::ready();
    rig.record_area();
    rig.log.borrow().deck.get().finished = Some(Finished::NotSaved);
    rig.engine.finish_recording();
    assert!(rig.lines().contains(&text::RECORDING_STOPPED.to_owned()));
    assert!(!rig.lines().contains(&text::STOPPED_AND_SAVED.to_owned()));
}

#[test]
fn a_capture_during_the_countdown_has_escape_for_itself() {
    let mut rig = Rig::new();
    rig.engine.record();
    rig.drag(at(10, 10), at(309, 209));
    rig.key(Key::Enter);
    assert_eq!(rig.engine.record_phase(), Some(Phase::Counting));
    rig.engine.capture();
    assert_eq!(
        rig.deck_lines().last().map(String::as_str),
        Some("escape free")
    );
    rig.engine.end();
    assert_eq!(
        rig.deck_lines().last().map(String::as_str),
        Some("escape held")
    );
    assert_eq!(rig.engine.record_phase(), Some(Phase::Counting));
}

impl Rig {
    /// A GIF into `folder`, running.
    fn record_gif(folder: &std::path::Path) -> Self {
        let mut rig = Self::new();
        rig.log.borrow_mut().folder = Some(folder.to_path_buf());
        let mut settings = crate::record::Settings::default();
        settings.choices.countdown = 0;
        settings.choices.format = tt_core::settings::RecordFormat::Gif;
        rig.engine.set_record_settings(settings);
        rig.record_area();
        rig
    }

    fn until_the_gif_is_done(&mut self) {
        while self.engine.making.is_some() {
            self.deliver_record();
        }
    }
}

#[test]
fn a_gif_is_recorded_without_sound_then_made_and_gets_its_card() {
    let folder = tempfile::tempdir().expect("a folder");
    let mut rig = Rig::record_gif(folder.path());
    let order = rig.log.borrow().deck.get().orders[0].clone();
    assert!(order.name.ends_with(".gif"));
    assert!(!order.system && !order.microphone);
    rig.engine.record();
    let deck = rig.log.borrow().deck.clone();
    deck.end_gif(StopReason::User);
    rig.deliver_record();
    assert_eq!(rig.engine.record_phase(), None);
    assert!(rig.engine.making.is_some());
    // another capture works meanwhile, another recording does not start
    rig.engine.capture();
    rig.drag(at(10, 10), at(309, 209));
    rig.key(Key::Enter);
    assert_eq!(rig.log.borrow().finished.len(), 1);
    rig.engine.record();
    assert!(rig.lines().contains(&text::GIF_BUSY.to_owned()));
    rig.until_the_gif_is_done();
    let log = rig.log.borrow();
    assert!(log.recorded[0].saved.path.starts_with(folder.path()));
    assert!(log.recorded[0].picture.is_some());
}

#[test]
fn quitting_while_a_gif_records_encodes_it_first() {
    let folder = tempfile::tempdir().expect("a folder");
    let mut rig = Rig::record_gif(folder.path());
    rig.engine.finish_recording();
    assert!(rig.lines().contains(&text::STOPPED_AND_SAVED.to_owned()));
    let made = std::fs::read_dir(folder.path())
        .expect("readable")
        .filter_map(Result::ok)
        .any(|entry| entry.path().extension().is_some_and(|e| e == "gif"));
    assert!(made);
}

#[test]
fn without_media_foundation_a_gif_still_records() {
    let folder = tempfile::tempdir().expect("a folder");
    let mut rig = Rig::new();
    rig.log.borrow_mut().folder = Some(folder.path().to_path_buf());
    rig.log.borrow().deck.get().unavailable = true;
    let mut settings = crate::record::Settings::default();
    settings.choices.countdown = 0;
    rig.engine.set_record_settings(settings);
    rig.engine.record();
    rig.drag(at(10, 10), at(309, 209));
    rig.key(Key::Enter);
    assert!(rig.log.borrow().deck.get().orders.is_empty(), "no MP4 here");
    rig.key(Key::Char('F'));
    rig.key(Key::Enter);
    rig.deliver_record();
    assert_eq!(rig.engine.record_phase(), Some(Phase::Recording));
}
