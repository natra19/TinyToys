//! One session over a fake capture and fake windows.

use std::cell::RefCell;
use std::rc::Rc;

use tt_core::capture::names::Stamp;
use tt_core::capture::scroll::{End, Event, Outcome, ScrollStop};
use tt_core::capture::stitch::{Stitched, Warnings};
use tt_core::capture::{Picture, Rect};
use tt_win::scroll::Report;

use super::geometry::{PRIMARY, flat};
use super::progress;
use crate::flow::tests::fake::rect;
use crate::flow::{Failure, Key, Monitor};
use crate::output::Finish;
use crate::scroll::session::{Capture, Message, Next, ScrollView, Session, Started};
use crate::scroll::{Command, Face, PanelMode};

const NOW: Stamp = Stamp {
    year: 2026,
    month: 12,
    day: 30,
    hour: 10,
    minute: 0,
    second: 0,
};

#[derive(Default)]
struct Seen {
    calls: Vec<&'static str>,
    face: Option<Face>,
}

struct Fake(Rc<RefCell<Seen>>);

impl Capture for Fake {
    fn done(&self) {
        self.0.borrow_mut().calls.push("done");
    }
    fn scroll(&self) {
        self.0.borrow_mut().calls.push("scroll");
    }
    fn stop_scrolling(&self) {
        self.0.borrow_mut().calls.push("stop");
    }
    fn preview(&self, _: u32) {
        self.0.borrow_mut().calls.push("preview");
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.0.borrow_mut().calls.push("gone");
    }
}

struct Panel(Rc<RefCell<Seen>>);

impl ScrollView for Panel {
    fn show(&mut self, face: &Face, _: Rect, _: &[Monitor]) {
        self.0.borrow_mut().face = Some(face.clone());
    }
    fn thumbnail(&mut self, _: &Picture) {}
    fn hide(&mut self) {
        self.0.borrow_mut().face = None;
    }
}

fn session() -> (Session, Rc<RefCell<Seen>>) {
    let seen = Rc::new(RefCell::new(Seen::default()));
    let started = Started {
        capture: Box::new(Fake(seen.clone())),
        elevated: false,
    };
    let view = Box::new(Panel(seen.clone()));
    let session = Session::new(started, view, rect(100, 100, 300, 400), vec![PRIMARY]);
    (session, seen)
}

fn ended(end: End, height: u32) -> Message {
    Message::Report(Box::new(Report::Ended(Outcome {
        end,
        stitched: (height > 0).then(|| {
            Ok(Stitched {
                picture: flat(300, height, 5),
                warnings: Warnings {
                    repeats: true,
                    ..Warnings::default()
                },
                marks: Vec::new(),
            })
        }),
    })))
}

fn report(event: Event) -> Message {
    Message::Report(Box::new(Report::Event(event)))
}

fn command(command: Command) -> Message {
    Message::Command(command)
}

#[test]
fn a_session_hands_a_long_shot_with_its_warnings_to_the_output() {
    let (mut session, seen) = session();
    session.handle(report(progress(900, false)), NOW);
    session.handle(command(Command::Scroll), NOW);
    session.handle(command(Command::Done), NOW);
    assert_eq!(seen.borrow().calls, ["preview", "scroll", "done"]);
    let Next::Output {
        shot,
        finish,
        notice,
    } = session.handle(ended(End::Done, 900), NOW)
    else {
        panic!("no output");
    };
    assert!(shot.long && shot.warnings.repeats);
    assert_eq!((finish, notice), (Finish::Copy, None));
    assert_eq!(shot.base.height(), 900);
}

#[test]
fn the_longest_picture_is_named_with_the_captures_own_number() {
    let (mut session, _) = session();
    session.handle(report(progress(900, false)), NOW);
    let Next::Output { notice, .. } = session.handle(ended(End::Full, 900), NOW) else {
        panic!("no output");
    };
    assert_eq!(
        notice.as_deref(),
        Some("Reached the longest picture (21,000 px).")
    );
}

#[test]
fn a_stopped_capture_keeps_its_part_until_asked() {
    let (mut session, seen) = session();
    assert!(matches!(
        session.handle(ended(End::LostMatch, 900), NOW),
        Next::Stay
    ));
    assert_eq!(seen.borrow().calls, ["gone"], "the thread is joined");
    let face = seen.borrow().face.clone().expect("a panel");
    assert_eq!(
        (face.mode, face.height.as_str()),
        (PanelMode::Stopped, "900 px")
    );
    let next = session.handle(
        Message::Key {
            key: Key::Char('E'),
            control: false,
        },
        NOW,
    );
    assert!(matches!(
        next,
        Next::Output {
            finish: Finish::Preview,
            ..
        }
    ));
}

#[test]
fn dropping_a_session_drops_its_capture() {
    let (session, seen) = session();
    drop(session);
    assert_eq!(seen.borrow().calls, ["gone"]);
}

#[test]
fn a_display_change_ends_the_capture_and_shows_the_part_again() {
    let (mut session, seen) = session();
    session.display_changed(vec![PRIMARY]);
    assert_eq!(seen.borrow().calls, ["done"]);
    assert!(seen.borrow().face.is_none());
    session.handle(ended(End::Done, 900), NOW);
    let face = seen.borrow().face.clone().expect("shown again");
    assert!(face.text.contains("display changed"));
}

#[test]
fn a_picture_that_could_not_be_put_together_is_said() {
    let (mut session, _) = session();
    let outcome = Outcome {
        end: End::Done,
        stitched: Some(Err(tt_core::capture::stitch::OutOfMemory)),
    };
    let next = session.handle(Message::Report(Box::new(Report::Ended(outcome))), NOW);
    assert!(matches!(next, Next::Fail(Failure::Memory)));
}

#[test]
fn why_scrolling_stopped_is_said_although_the_match_is_lost() {
    let (mut session, seen) = session();
    let said = |seen: &Rc<RefCell<Seen>>| seen.borrow().face.clone().expect("a panel").text;
    session.handle(report(progress(900, false)), NOW);
    session.handle(command(Command::Scroll), NOW);
    session.handle(report(Event::ScrollingStarted), NOW);
    // a window over the page loses the match and stops the scrolling
    session.handle(report(progress(900, true)), NOW);
    session.handle(report(Event::ScrollingStopped(ScrollStop::Covered)), NOW);
    assert!(said(&seen).starts_with("Another window covers the page"));
    assert_eq!(
        seen.borrow().face.as_ref().map(|f| f.warning),
        Some("Match lost.")
    );

    // scrolled on by hand, then lost again
    session.handle(report(progress(1000, false)), NOW);
    assert_eq!(said(&seen), "Scroll the page yourself, at a steady pace.");
    session.handle(report(progress(1000, true)), NOW);
    assert_eq!(said(&seen), "Scroll back up a little.");
}
