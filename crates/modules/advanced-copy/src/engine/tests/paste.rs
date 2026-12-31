use std::sync::mpsc;
use std::time::{Duration, SystemTime};

use tt_core::convert::Format;
use tt_win::clipboard::Retention;

use super::super::convert::{Converted, Converter, Failure};
use super::super::desktop::Chord;
use super::super::messages;
use super::fake::{Clip, Fault, Happening, Step};
use super::{Rig, options};

const TARGET: Option<u8> = Some(1);

fn rig(clip: Clip) -> Rig {
    let mut rig = Rig::new();
    rig.engine.desktop.clip = clip;
    rig
}

fn formatted() -> Clip {
    Clip {
        html: Some("<b>bold</b>".to_owned()),
        ..Clip::text("bold")
    }
}

fn paste(rig: &mut Rig) {
    rig.engine
        .paste_direct(TARGET, Format::PlainText, &options());
}

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

#[test]
fn steps_run_in_the_order_of_the_spec() {
    let mut rig = rig(formatted());
    paste(&mut rig);
    let desktop = &rig.engine.desktop;
    assert_eq!(
        desktop.steps,
        [
            Step::Snapshot,
            Step::Read,
            Step::Write(Retention::Temporary),
            Step::Settle,
            Step::Send(Chord::Paste),
            Step::Restore,
        ]
    );
    let waited = desktop.restored_at.expect("restored") - desktop.sent_at.expect("sent");
    assert_eq!(waited, ms(500));
    assert_eq!(desktop.clip, formatted());
    assert!(rig.notices().is_empty());
}

#[test]
fn with_restore_off_the_result_stays_as_a_normal_entry() {
    let mut rig = rig(formatted());
    let mut options = options();
    options.restore = false;
    rig.engine.paste_direct(TARGET, Format::PlainText, &options);
    let desktop = &rig.engine.desktop;
    assert_eq!(desktop.count(Step::Write(Retention::Normal)), 1);
    assert_eq!(desktop.count(Step::Restore), 0);
    assert_eq!(desktop.clip, Clip::text("bold"));
}

/// Nothing may be written when a run fails before the write.
fn refused(rig: &mut Rig, format: Format, message: &str) {
    let before = rig.engine.desktop.clip.clone();
    rig.engine.paste_direct(TARGET, format, &options());
    assert_eq!(rig.notices(), [message]);
    assert_eq!(rig.engine.desktop.clip, before);
    assert_eq!(rig.engine.desktop.sequence, 10);
}

#[test]
fn an_empty_clipboard_does_nothing() {
    refused(
        &mut rig(Clip::default()),
        Format::PlainText,
        messages::EMPTY,
    );
}

#[test]
fn a_format_the_content_does_not_allow_does_nothing() {
    let mut rig = rig(Clip::text("no html"));
    refused(&mut rig, Format::Markdown, messages::NOTHING_TO_PASTE);
}

#[test]
fn a_locked_or_slow_clipboard_is_busy() {
    for fault in [Fault::Busy, Fault::Timeout] {
        let mut locked = rig(Clip::text("a"));
        locked.engine.desktop.snapshot_fault = Some(fault);
        refused(&mut locked, Format::PlainText, messages::BUSY);
        let mut slow = rig(Clip::text("a"));
        slow.engine.desktop.read_fault = Some(fault);
        refused(&mut slow, Format::PlainText, messages::BUSY);
    }
}

#[test]
fn too_much_text_is_refused() {
    let mut huge = rig(Clip::text("a"));
    huge.engine.desktop.read_fault = Some(Fault::TooLarge);
    refused(&mut huge, Format::PlainText, messages::TOO_LARGE);
    let mut long = rig(Clip::text(&"a".repeat(16 * 1024 * 1024 + 1)));
    refused(&mut long, Format::PlainText, messages::TOO_LARGE);
}

#[test]
fn an_unfaithful_snapshot_cancels_a_direct_paste() {
    let mut rig = rig(Clip {
        unfaithful: true,
        ..Clip::text("a")
    });
    refused(&mut rig, Format::PlainText, messages::UNFAITHFUL);
}

#[test]
fn with_restore_off_an_unfaithful_snapshot_does_not_matter() {
    let mut rig = rig(Clip {
        unfaithful: true,
        ..Clip::text("a")
    });
    let mut options = options();
    options.restore = false;
    rig.engine.paste_direct(TARGET, Format::PlainText, &options);
    assert_eq!(rig.engine.desktop.count(Step::Send(Chord::Paste)), 1);
}

#[test]
fn a_failed_conversion_leaves_the_clipboard() {
    let failing = Converter::new(ms(5000), |_, _| Err(Failure::Failed));
    let mut rig = Rig::with_converter(failing);
    rig.engine.desktop.clip = Clip::text("a");
    refused(&mut rig, Format::PlainText, messages::CONVERT_FAILED);
}

#[test]
fn a_slow_conversion_is_given_up_without_blocking_the_next_and_without_piling_up() {
    let (release, gate) = mpsc::channel::<()>();
    let gate = std::sync::Mutex::new(gate);
    let converter = Converter::new(ms(300), move |format, _| {
        if format == Format::Json {
            let _ = gate.lock().expect("gate").recv();
        }
        Ok(Converted::Text("done".to_owned()))
    });
    let mut rig = Rig::with_converter(converter);
    rig.engine.desktop.clip = Clip::text("a");
    refused(&mut rig, Format::Json, messages::CONVERT_FAILED);
    rig.take_events();
    paste(&mut rig);
    assert!(rig.notices().is_empty());
    assert_eq!(rig.engine.desktop.count(Step::Send(Chord::Paste)), 1);
    // two stuck ones: further conversions are refused instead of piling up
    for _ in 0..2 {
        rig.engine.paste_direct(TARGET, Format::Json, &options());
    }
    rig.take_events();
    paste(&mut rig);
    assert_eq!(rig.notices(), [messages::CONVERT_FAILED]);
    drop(release);
}

#[test]
fn a_busy_write_leaves_the_clipboard() {
    let mut rig = rig(Clip::text("a"));
    rig.engine.desktop.write_fault = Some(Fault::Busy);
    paste(&mut rig);
    assert_eq!(rig.notices(), [messages::BUSY]);
    assert_eq!(rig.engine.desktop.clip, Clip::text("a"));
    assert_eq!(rig.engine.desktop.count(Step::Send(Chord::Paste)), 0);
}

#[test]
fn a_write_that_emptied_the_clipboard_is_undone_at_once() {
    let mut rig = rig(formatted());
    rig.engine.desktop.write_fault = Some(Fault::Modified);
    paste(&mut rig);
    assert_eq!(rig.engine.desktop.clip, formatted());
    assert_eq!(rig.engine.desktop.restored_at, Some(Duration::ZERO));
    assert_eq!(rig.notices(), [messages::BUSY]);
}

#[test]
fn a_copy_made_between_snapshot_and_write_is_not_lost() {
    let mut rig = rig(Clip::text("a"));
    rig.engine.desktop.keys_held = true;
    rig.engine.desktop.later = vec![
        (ms(100), Happening::ForeignCopy("newer")),
        (ms(200), Happening::ReleaseKeys),
    ];
    paste(&mut rig);
    assert_eq!(rig.engine.desktop.clip, Clip::text("newer"));
    assert_eq!(rig.engine.desktop.count(Step::Send(Chord::Paste)), 0);
}

#[test]
fn a_copy_made_during_the_restore_delay_is_not_overwritten() {
    let mut rig = rig(Clip::text("a"));
    rig.engine.desktop.later = vec![(ms(200), Happening::ForeignCopy("newer"))];
    paste(&mut rig);
    assert_eq!(rig.engine.desktop.clip, Clip::text("newer"));
    assert!(rig.notices().is_empty());
}

#[test]
fn a_restore_that_stays_busy_offers_the_original_in_the_tray() {
    let mut rig = rig(formatted());
    rig.engine.desktop.restore_fault = Some(Fault::Busy);
    paste(&mut rig);
    assert_eq!(rig.notices(), [messages::RESTORE_PENDING]);
    assert_eq!(rig.status().restore, Some(rig.engine.desktop.sequence));
    rig.engine.desktop.restore_fault = None;
    rig.engine.restore_previous();
    assert_eq!(rig.engine.desktop.clip, formatted());
    assert_eq!(rig.status().restore, None);
}

/// The clipboard was written but Ctrl+V was not sent (or not fully).
fn undelivered(rig: &mut Rig, message: &str) {
    paste(rig);
    assert_eq!(rig.notices(), [message]);
    assert_eq!(rig.engine.desktop.clip, Clip::text("bold"));
    assert_eq!(rig.status().restore, Some(rig.engine.desktop.sequence));
    rig.engine.restore_previous();
    assert_eq!(rig.engine.desktop.clip, formatted());
}

#[test]
fn a_closed_target_leaves_the_result_and_offers_the_original() {
    let mut rig = rig(formatted());
    rig.engine.desktop.valid = false;
    undelivered(&mut rig, messages::WINDOW_CHANGED);
    assert_eq!(rig.engine.desktop.count(Step::Send(Chord::Paste)), 0);
}

#[test]
fn an_elevated_target_gets_no_input() {
    let mut rig = rig(formatted());
    rig.engine.desktop.elevated = true;
    undelivered(&mut rig, messages::PASTE_ELEVATED);
    assert_eq!(rig.engine.desktop.count(Step::Send(Chord::Paste)), 0);
}

#[test]
fn a_target_that_loses_focus_during_the_settle_gets_no_input() {
    let mut rig = rig(formatted());
    rig.engine.desktop.later = vec![(ms(10), Happening::Switch)];
    undelivered(&mut rig, messages::WINDOW_CHANGED);
    assert_eq!(rig.engine.desktop.count(Step::Send(Chord::Paste)), 0);
}

#[test]
fn modifiers_held_too_long_mean_no_input() {
    let mut rig = rig(formatted());
    rig.engine.desktop.keys_held = true;
    undelivered(&mut rig, messages::PASTE_KEYS_HELD);
    assert_eq!(rig.engine.desktop.count(Step::Send(Chord::Paste)), 0);
}

#[test]
fn modifiers_released_in_time_let_the_paste_through() {
    let mut rig = rig(formatted());
    rig.engine.desktop.keys_held = true;
    rig.engine.desktop.later = vec![(ms(900), Happening::ReleaseKeys)];
    paste(&mut rig);
    assert!(rig.notices().is_empty());
    assert_eq!(rig.engine.desktop.clip, formatted());
}

#[test]
fn a_partly_sent_chord_is_a_failure() {
    let mut rig = rig(formatted());
    rig.engine.desktop.send_fault = true;
    undelivered(&mut rig, messages::WINDOW_CHANGED);
}

#[test]
fn a_failed_private_paste_restores_at_once_and_keeps_nothing() {
    let secret = Clip {
        private: true,
        ..formatted()
    };
    let mut rig = rig(secret.clone());
    rig.engine.desktop.elevated = true;
    paste(&mut rig);
    assert_eq!(rig.notices(), [messages::PRIVATE_FAILED]);
    assert_eq!(rig.engine.desktop.clip, secret);
    assert_eq!(rig.status().restore, None);
}

#[test]
fn a_private_result_keeps_its_flags() {
    let secret = Clip {
        private: true,
        ..formatted()
    };
    let mut rig = rig(secret);
    let mut options = options();
    options.restore = false;
    rig.engine.paste_direct(TARGET, Format::PlainText, &options);
    assert!(rig.engine.desktop.clip.private);
}

#[test]
fn the_offer_lasts_until_someone_else_copies() {
    let mut rig = rig(formatted());
    rig.engine.desktop.valid = false;
    paste(&mut rig);
    rig.engine.desktop.valid = true;
    paste(&mut rig);
    assert_eq!(rig.status().restore, Some(rig.engine.desktop.sequence));
    rig.engine.desktop.put(Clip::text("foreign"));
    paste(&mut rig);
    assert_eq!(rig.status().restore, None);
}

#[test]
fn the_offer_does_not_overwrite_a_newer_copy() {
    let mut rig = rig(formatted());
    rig.engine.desktop.valid = false;
    paste(&mut rig);
    rig.engine.desktop.put(Clip::text("newer"));
    rig.engine.restore_previous();
    assert_eq!(rig.engine.desktop.clip, Clip::text("newer"));
}

#[test]
fn a_stop_during_the_restore_delay_restores_early() {
    let mut rig = rig(formatted());
    let mut options = options();
    options.restore_delay = ms(5000);
    rig.engine.desktop.later = vec![(ms(400), Happening::Stop)];
    rig.engine.paste_direct(TARGET, Format::PlainText, &options);
    assert_eq!(rig.engine.desktop.clip, formatted());
    assert!(rig.engine.desktop.clock <= ms(800));
    // early, but not before the target could read
    let desktop = &rig.engine.desktop;
    let waited = desktop.restored_at.expect("restored") - desktop.sent_at.expect("sent");
    assert_eq!(waited, ms(500));
}

#[test]
fn a_stop_before_ctrl_v_rolls_back() {
    let mut rig = rig(formatted());
    rig.engine.desktop.later = vec![(ms(10), Happening::Stop)];
    paste(&mut rig);
    assert_eq!(rig.engine.desktop.count(Step::Send(Chord::Paste)), 0);
    assert_eq!(rig.engine.desktop.clip, formatted());
    assert!(rig.notices().is_empty());
}

#[test]
fn a_stop_while_keys_are_held_writes_nothing() {
    let mut rig = rig(formatted());
    rig.engine.desktop.keys_held = true;
    rig.engine.desktop.later = vec![(ms(100), Happening::Stop)];
    paste(&mut rig);
    assert_eq!(rig.engine.desktop.sequence, 10);
}

#[test]
fn file_pastes_in_one_second_get_two_files_and_old_ones_go() {
    let mut rig = rig(Clip::text("content"));
    let old = rig.temp.path().join("TinyToys_2000-01-01_000000.txt");
    let file = std::fs::File::create(&old).expect("old file");
    file.set_modified(SystemTime::now() - Duration::from_secs(25 * 60 * 60))
        .expect("age");
    drop(file);
    let mut pasted = Vec::new();
    for _ in 0..3 {
        rig.engine.desktop.later = Vec::new();
        rig.engine
            .paste_direct(TARGET, Format::TextFile, &options());
        pasted.push(rig.temp.path().read_dir().expect("dir").count());
    }
    assert!(!old.exists());
    assert_eq!(pasted, [1, 2, 3]);
    for entry in rig.temp.path().read_dir().expect("dir") {
        let content = std::fs::read(entry.expect("entry").path()).expect("read");
        assert_eq!(content, b"content");
    }
}

#[test]
fn a_file_that_cannot_be_written_leaves_the_clipboard() {
    let mut rig = rig(Clip::text("content"));
    let blocker = rig.temp.path().join("blocker");
    std::fs::write(&blocker, b"").expect("file");
    rig.engine.temp_dir = blocker.join("temp");
    refused(&mut rig, Format::TextFile, messages::CONVERT_FAILED);
}
