use std::time::Duration;

use super::super::CopyKind;
use super::super::desktop::Chord;
use super::super::messages;
use super::fake::{Clip, Fault, Happening, Step};
use super::{Rig, options};

const TARGET: Option<u8> = Some(1);

fn rig() -> Rig {
    let mut rig = Rig::new();
    rig.engine.desktop.clip = Clip::text("before");
    rig
}

fn select(rig: &mut Rig, clip: Clip) {
    rig.engine.desktop.selection = Some((clip, Duration::from_millis(40)));
}

fn copy(rig: &mut Rig, kind: CopyKind) {
    rig.take_events();
    rig.engine.copy(TARGET, kind, &options());
}

fn text(rig: &Rig) -> Option<&str> {
    rig.engine.desktop.clip.text.as_deref()
}

fn collected(rig: &mut Rig) -> usize {
    rig.status().collected.map_or(0, |(count, at)| {
        if at == rig.engine.desktop.sequence {
            count
        } else {
            0
        }
    })
}

#[test]
fn two_appends_join_with_the_separator() {
    let mut rig = rig();
    select(&mut rig, Clip::text("one"));
    copy(&mut rig, CopyKind::Append);
    assert_eq!(rig.notices(), ["Collected 1 item"]);
    assert_eq!(text(&rig), Some("one"));
    select(&mut rig, Clip::text("two"));
    copy(&mut rig, CopyKind::Append);
    assert_eq!(rig.notices(), ["Collected 2 items"]);
    assert_eq!(text(&rig), Some("one\r\ntwo"));
    assert_eq!(collected(&mut rig), 2);
}

#[test]
fn a_normal_copy_or_clear_starts_a_new_collection() {
    let mut rig = rig();
    select(&mut rig, Clip::text("one"));
    copy(&mut rig, CopyKind::Append);
    rig.engine.desktop.put(Clip::text("normal"));
    select(&mut rig, Clip::text("two"));
    copy(&mut rig, CopyKind::Append);
    assert_eq!(text(&rig), Some("two"));
    rig.engine.clear_collection();
    assert_eq!(text(&rig), Some("two"));
    select(&mut rig, Clip::text("three"));
    copy(&mut rig, CopyKind::Append);
    assert_eq!(text(&rig), Some("three"));
}

#[test]
fn a_paste_with_restore_keeps_the_collection() {
    let mut rig = rig();
    select(&mut rig, Clip::text("one"));
    copy(&mut rig, CopyKind::Append);
    rig.engine
        .paste_direct(TARGET, tt_core::convert::Format::PlainText, &options());
    assert_eq!(collected(&mut rig), 1);
}

#[test]
fn copy_without_line_breaks_joins_the_selection() {
    let mut rig = rig();
    select(&mut rig, Clip::text("The quick brown\r\nfox jumps."));
    copy(&mut rig, CopyKind::NoLineBreaks);
    assert_eq!(text(&rig), Some("The quick brown fox jumps."));
    assert!(rig.notices().is_empty());
}

#[test]
fn steps_run_in_order_and_modifiers_come_first() {
    let mut rig = rig();
    select(&mut rig, Clip::text("x"));
    rig.engine.desktop.keys_held = true;
    rig.engine.desktop.later = vec![(Duration::from_millis(100), Happening::ReleaseKeys)];
    copy(&mut rig, CopyKind::Append);
    let steps = &rig.engine.desktop.steps;
    assert_eq!(
        steps[..3],
        [Step::Snapshot, Step::Send(Chord::Copy), Step::Read]
    );
}

/// The clipboard ends as it was.
fn unchanged(rig: &mut Rig, kind: CopyKind, message: &[&str]) {
    let before = rig.engine.desktop.clip.clone();
    copy(rig, kind);
    assert_eq!(rig.notices(), message);
    assert_eq!(rig.engine.desktop.clip, before);
}

#[test]
fn nothing_selected_changes_nothing() {
    let mut rig = rig();
    unchanged(&mut rig, CopyKind::Append, &[messages::NO_TEXT]);
    assert_eq!(rig.engine.desktop.sequence, 10);
    assert!(rig.engine.desktop.clock >= Duration::from_millis(1000));
}

#[test]
fn a_copy_without_text_writes_the_snapshot_back() {
    let mut rig = rig();
    let files = Clip {
        files: vec!["a".into()],
        ..Clip::default()
    };
    select(&mut rig, files);
    unchanged(&mut rig, CopyKind::NoLineBreaks, &[messages::NO_TEXT]);
}

#[test]
fn private_content_is_never_collected() {
    let secret = Clip {
        private: true,
        ..Clip::text("secret")
    };
    let mut rig = rig();
    select(&mut rig, secret.clone());
    unchanged(
        &mut rig,
        CopyKind::Append,
        &[messages::PRIVATE_NOT_COLLECTED],
    );
    assert_eq!(collected(&mut rig), 0);
    // the other command leaves the private copy as the source made it
    copy(&mut rig, CopyKind::NoLineBreaks);
    assert_eq!(rig.notices(), [messages::PRIVATE_UNCHANGED]);
    assert_eq!(rig.engine.desktop.clip, secret);
}

#[test]
fn too_much_text_keeps_the_previous_state() {
    let mut rig = rig();
    select(&mut rig, Clip::text(&"a".repeat(16 * 1024 * 1024 + 1)));
    unchanged(&mut rig, CopyKind::Append, &[messages::TOO_LARGE]);
}

#[test]
fn an_oversized_collection_keeps_the_previous_one() {
    let mut rig = rig();
    select(&mut rig, Clip::text(&"a".repeat(9 * 1024 * 1024)));
    copy(&mut rig, CopyKind::Append);
    unchanged(&mut rig, CopyKind::Append, &[messages::TOO_LARGE]);
    assert_eq!(collected(&mut rig), 1);
}

#[test]
fn terminals_and_elevated_windows_get_no_input() {
    let mut console = rig();
    console.engine.desktop.console = true;
    unchanged(&mut console, CopyKind::Append, &[messages::TERMINAL]);
    let mut elevated = rig();
    elevated.engine.desktop.elevated = true;
    unchanged(
        &mut elevated,
        CopyKind::NoLineBreaks,
        &[messages::COPY_ELEVATED],
    );
    for rig in [console, elevated] {
        assert!(rig.engine.desktop.steps.is_empty());
    }
}

#[test]
fn held_modifiers_cancel_a_copy() {
    let mut rig = rig();
    rig.engine.desktop.keys_held = true;
    unchanged(&mut rig, CopyKind::Append, &[messages::COPY_KEYS_HELD]);
    assert!(rig.engine.desktop.steps.is_empty());
}

#[test]
fn a_busy_clipboard_stops_before_ctrl_c() {
    let mut rig = rig();
    rig.engine.desktop.snapshot_fault = Some(Fault::Busy);
    unchanged(&mut rig, CopyKind::Append, &[messages::BUSY]);
    assert_eq!(rig.engine.desktop.count(Step::Send(Chord::Copy)), 0);
}

#[test]
fn an_unreadable_copy_is_undone() {
    let mut rig = rig();
    select(&mut rig, Clip::text("x"));
    rig.engine.desktop.read_fault = Some(Fault::Timeout);
    unchanged(&mut rig, CopyKind::Append, &[messages::BUSY]);
}

#[test]
fn a_failed_write_is_reported_and_an_emptied_clipboard_refilled() {
    for fault in [Fault::Busy, Fault::Modified] {
        let mut rig = rig();
        select(&mut rig, Clip::text("x"));
        rig.engine.desktop.write_fault = Some(fault);
        copy(&mut rig, CopyKind::Append);
        assert_eq!(rig.notices(), [messages::BUSY]);
        assert_eq!(collected(&mut rig), 0);
        let expected = if fault == Fault::Modified {
            "before"
        } else {
            "x"
        };
        assert_eq!(text(&rig), Some(expected));
    }
}

#[test]
fn a_stop_while_waiting_for_the_copy_rolls_it_back() {
    let mut rig = rig();
    select(&mut rig, Clip::text("x"));
    rig.engine.desktop.later = vec![(Duration::from_millis(10), Happening::Stop)];
    unchanged(&mut rig, CopyKind::Append, &[]);
}

#[test]
fn a_stop_does_not_wait_out_a_long_copy_timeout() {
    let mut rig = rig();
    rig.engine.desktop.later = vec![(Duration::from_millis(10), Happening::Stop)];
    let mut options = options();
    options.copy_timeout = Duration::from_millis(5000);
    rig.engine.copy(TARGET, CopyKind::Append, &options);
    assert!(rig.engine.desktop.clock <= Duration::from_millis(1010));
}
