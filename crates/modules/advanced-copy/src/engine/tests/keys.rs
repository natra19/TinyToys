//! A modifier pressed just before a chord, and a chord whose window left the front.

use std::time::Duration;

use tt_core::convert::Format;

use super::super::desktop::Chord;
use super::super::{CopyKind, messages};
use super::fake::{Clip, Happening, Step};
use super::{Rig, options};

const TARGET: Option<u8> = Some(1);

fn rig() -> Rig {
    let mut rig = Rig::new();
    rig.engine.desktop.clip = Clip::text("before");
    rig
}

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn sent(rig: &Rig, chord: Chord) -> usize {
    rig.engine.desktop.count(Step::Send(chord))
}

fn paste(rig: &mut Rig) {
    rig.engine
        .paste_direct(TARGET, Format::PlainText, &options());
}

#[test]
fn a_key_pressed_during_the_pause_before_ctrl_v_is_waited_for() {
    let mut rig = rig();
    rig.engine.desktop.later = vec![
        (ms(1), Happening::PressKeys),
        (ms(300), Happening::ReleaseKeys),
    ];
    paste(&mut rig);
    assert_eq!(sent(&rig, Chord::Paste), 1);
    assert!(rig.notices().is_empty(), "{:?}", rig.notices());
}

#[test]
fn a_key_held_past_the_limit_stops_the_paste() {
    let mut rig = rig();
    rig.engine.desktop.later = vec![(ms(1), Happening::PressKeys)];
    paste(&mut rig);
    assert_eq!(sent(&rig, Chord::Paste), 0);
    assert_eq!(rig.notices(), [messages::PASTE_KEYS_HELD]);
    assert!(rig.engine.desktop.clock <= ms(1300));
}

#[test]
fn a_window_left_while_waiting_again_gets_no_ctrl_v() {
    let mut rig = rig();
    rig.engine.desktop.later = vec![
        (ms(1), Happening::PressKeys),
        (ms(100), Happening::Switch),
        (ms(300), Happening::ReleaseKeys),
    ];
    paste(&mut rig);
    assert_eq!(sent(&rig, Chord::Paste), 0);
    assert_eq!(rig.notices(), [messages::WINDOW_CHANGED]);
}

#[test]
fn a_key_pressed_before_ctrl_c_is_waited_for() {
    let mut rig = rig();
    rig.engine.desktop.selection = Some((Clip::text("picked"), ms(40)));
    rig.engine.desktop.keys_at_snapshot = true;
    rig.engine.desktop.later = vec![(ms(200), Happening::ReleaseKeys)];
    rig.engine.copy(TARGET, CopyKind::Append, &options());
    assert_eq!(sent(&rig, Chord::Copy), 1);
    assert_eq!(rig.notices(), ["Collected 1 item"]);
}

#[test]
fn a_copy_whose_window_left_the_front_is_not_reported_as_empty() {
    let mut rig = rig();
    rig.engine.desktop.send_switches = true;
    rig.engine.copy(TARGET, CopyKind::Append, &options());
    assert_eq!(rig.notices(), [messages::COPY_WINDOW_CHANGED]);
    assert_eq!(sent(&rig, Chord::Copy), 1);
}
