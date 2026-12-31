use tt_core::capture::scroll::{End, Outcome};
use tt_core::capture::stitch::{Stitched, Warnings};
use tt_win::scroll::Report;

use super::*;
use crate::scroll::{Command, Message, PanelMode};

impl Rig {
    fn scroll_message(&mut self, message: Message) {
        let capture = *self
            .log
            .borrow()
            .starts
            .last()
            .expect("a scrolling capture");
        self.engine.scroll_message(capture, message);
    }

    /// Scrolling mode, then a drag over a tall area.
    fn scroll(&mut self) {
        self.engine.capture();
        self.key(Key::Char('S'));
        self.drag(at(10, 10), at(309, 409));
    }

    fn running(&mut self) {
        self.scroll();
        self.scroll_message(Message::Start);
    }
}

fn ended(end: End) -> Message {
    let picture = tt_core::capture::Picture::new(300, 900, vec![0; 300 * 900 * 4]);
    Message::Report(Box::new(Report::Ended(Outcome {
        end,
        stitched: Some(Ok(Stitched {
            picture: picture.expect("whole"),
            warnings: Warnings::default(),
            marks: Vec::new(),
        })),
    })))
}

#[test]
fn nothing_of_scrolling_runs_while_the_switch_is_off() {
    if crate::SCROLLING_CAPTURE {
        return;
    }
    let mut rig = Rig::new();
    rig.scroll();
    assert_eq!(rig.log.borrow().overlays, 1, "still a normal selection");
    assert!(rig.log.borrow().scrolls.is_empty());
    assert_eq!(rig.log.borrow().panels, 0);
    assert!(!rig.engine.in_scrolling());
    rig.engine.end();
    rig.engine.start_scrolling_mode();
    assert_eq!(rig.log.borrow().overlays, 0);
    assert!(!rig.engine.busy());
}

#[test]
fn the_overlay_is_gone_before_the_capture_starts() {
    if !crate::SCROLLING_CAPTURE {
        return;
    }
    let mut rig = Rig::new();
    rig.scroll();
    assert_eq!(rig.log.borrow().overlays, 0);
    assert!(rig.log.borrow().scrolls.is_empty());
    assert!(rig.engine.busy());
    rig.scroll_message(Message::Start);
    let log = rig.log.borrow();
    assert_eq!(log.scrolls, [rect(10, 10, 300, 400)]);
    assert_eq!(log.panels, 1);
    let order: Vec<_> = log
        .lines
        .iter()
        .filter(|l| ["overlay gone", "start later", "capture"].contains(&l.as_str()))
        .collect();
    assert_eq!(order, ["overlay gone", "start later", "capture"]);
}

#[test]
fn the_shortcut_means_done() {
    if !crate::SCROLLING_CAPTURE {
        return;
    }
    let mut rig = Rig::new();
    rig.running();
    rig.engine.capture();
    assert!(rig.log.borrow().lines.contains(&"done".to_owned()));
    rig.scroll_message(ended(End::Done));
    assert!(!rig.engine.busy());
    let log = rig.log.borrow();
    assert_eq!(log.finished, [(300, 900, Finish::Copy)]);
    assert_eq!(log.panels, 0);
}

#[test]
fn the_tool_off_and_a_drop_stop_the_capture_and_remove_the_panel() {
    if !crate::SCROLLING_CAPTURE {
        return;
    }
    for drop_engine in [false, true] {
        let mut rig = Rig::new();
        rig.running();
        let log = rig.log.clone();
        if drop_engine {
            drop(rig);
        } else {
            rig.engine.end();
        }
        let log = log.borrow();
        assert!(log.lines.contains(&"capture gone".to_owned()));
        assert_eq!(log.panels, 0);
    }
}

#[test]
fn an_end_before_the_start_starts_nothing() {
    if !crate::SCROLLING_CAPTURE {
        return;
    }
    let mut rig = Rig::new();
    rig.scroll();
    rig.engine.capture();
    rig.scroll_message(Message::Start);
    assert!(rig.log.borrow().scrolls.is_empty());
    assert!(!rig.engine.busy());
}

#[test]
fn a_capture_that_cannot_start_says_why() {
    if !crate::SCROLLING_CAPTURE {
        return;
    }
    let mut rig = Rig::new();
    rig.log.borrow_mut().scroll_refused = Some("There is no window to capture there.");
    rig.running();
    assert!(!rig.engine.busy());
    let log = rig.log.borrow();
    assert!(
        log.lines
            .contains(&"There is no window to capture there.".to_owned())
    );
}

#[test]
fn a_display_change_offers_what_was_joined() {
    if !crate::SCROLLING_CAPTURE {
        return;
    }
    let mut rig = Rig::new();
    rig.running();
    rig.engine.display_changed();
    rig.scroll_message(ended(End::Done));
    let face = rig.log.borrow().face.clone().expect("a panel");
    assert_eq!(face.mode, PanelMode::Stopped);
    assert!(rig.log.borrow().finished.is_empty());
}

#[test]
fn start_again_opens_the_frozen_screen_in_scrolling_mode() {
    if !crate::SCROLLING_CAPTURE {
        return;
    }
    let mut rig = Rig::new();
    rig.running();
    rig.scroll_message(ended(End::TargetChanged));
    rig.scroll_message(Message::Command(Command::Again));
    assert_eq!(rig.log.borrow().overlays, 1);
    assert_eq!(rig.log.borrow().panels, 0);
    let strip = rig.log.borrow().chrome.strip.expect("a strip");
    assert_eq!(strip.mode, crate::flow::Mode::Scrolling);
}
