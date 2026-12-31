//! Regressions found by the review, and disabling and enabling the tool.

use std::fs;

use tt_core::notes::place::Rect;
use tt_core::notes::{Document, MAX_NOTE_BYTES};

use super::fake::Bench;
use super::*;
use crate::worker::{self, Opened, Out, Reply};

const SECOND: Duration = Duration::from_secs(1);

#[test]
fn a_note_above_the_limit_can_be_edited_and_is_saved() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("small");
    drop(bench);
    let large = "a".repeat(MAX_NOTE_BYTES + 100);
    fs::write(disk.file(), &large).expect("write");

    let mut bench = disk.start();
    assert_eq!(bench.window().view.text.len(), large.len());
    let shorter = "b".repeat(MAX_NOTE_BYTES + 10);
    bench.type_text(&shorter);
    bench.pass(SECOND);
    assert_eq!(disk.notes(), std::slice::from_ref(&shorter));

    let edited = "c".repeat(MAX_NOTE_BYTES + 10);
    bench.type_unsent(&edited);
    bench.event(NoteEvent::Close);
    bench.settle();

    assert_eq!(disk.notes(), [edited]);
}

#[test]
fn a_move_after_a_work_area_change_is_recorded() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("here");
    disk.world.borrow_mut().monitors[0].work.y += 40;
    bench.engine.appearance_changed();
    let rect = Rect {
        x: 111,
        y: 222,
        ..bench.window().view.rect
    };

    bench.event(NoteEvent::Moved(rect));
    bench.pass(SECOND);
    drop(bench);
    disk.world.borrow_mut().windows.clear();

    let bench = disk.start();
    assert_eq!(bench.window().view.rect, rect);
}

#[test]
fn an_emptied_note_still_open_at_a_stop_sends_its_last_text_to_trash() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("last words");
    bench.type_text("");
    bench.pass(SECOND);

    let unsaved = bench.engine.shutdown(SECOND);

    assert!(unsaved.is_empty());
    assert_eq!(disk.trash(), ["last words"]);
    assert!(disk.notes().is_empty());
}

#[test]
fn an_emptied_note_that_cannot_go_to_trash_is_reported_unsaved() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("last words");
    bench.type_text("");
    bench.pass(SECOND);
    bench.engine.io.full = true;
    bench.event(NoteEvent::Close);
    bench.settle();

    let unsaved = bench.engine.flush(SECOND);

    let bodies: Vec<&str> = unsaved.iter().map(|(_, d)| d.body.as_str()).collect();
    assert_eq!(bodies, ["last words"]);
}

#[test]
fn deleting_a_note_changed_outside_says_so_and_keeps_both() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("mine");
    fs::write(disk.file(), "theirs").expect("write");
    bench.type_text("mine, newer");

    bench.event(NoteEvent::Delete);
    bench.settle();

    assert_eq!(disk.notes(), ["theirs"]);
    assert_eq!(disk.trash(), ["mine, newer"]);
    assert!(
        bench
            .notices()
            .iter()
            .any(|n| n.starts_with("The file changed."))
    );
}

#[test]
fn recovered_text_the_folder_refuses_is_shown_and_saved_later() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.engine.io.full = true;
    let note = worker::Note {
        id: "20261226-101500-00aa".parse().expect("id"),
        document: Document {
            body: "recovered".to_owned(),
            ..Document::default()
        },
        plain: false,
    };

    bench.engine.receive(Out {
        reply: Some(Reply::Opened(Ok(Opened {
            layout: Default::default(),
            notes: Vec::new(),
            recovered: false,
            stuck: vec![note],
        }))),
        count: 0,
    });
    bench.settle();

    assert_eq!(bench.window().view.text, "recovered");
    assert!(bench.window().view.not_saved);
    bench.engine.io.full = false;
    bench.pass(Duration::from_secs(2));
    assert_eq!(disk.notes(), ["recovered"]);
}

/// Stops the tool and starts it again.
fn disable_and_enable<'a>(mut bench: Bench<'a>) -> Bench<'a> {
    let disk = bench.disk;
    assert!(bench.engine.shutdown(SECOND).is_empty());
    assert_eq!(bench.windows(), 0, "a window is left");
    // the real worker finishes its queue before it ends
    bench.settle();
    drop(bench);
    disk.start()
}

#[test]
fn disabling_keeps_unsaved_text_and_enabling_brings_an_open_pinned_note_back() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("first");
    bench.event(NoteEvent::Pin(true));
    bench.type_unsent("not yet saved");

    let bench = disable_and_enable(bench);

    assert_eq!(bench.windows(), 1);
    assert_eq!(bench.window().view.text, "not yet saved");
    assert!(bench.window().view.pinned);
}

#[test]
fn disabling_hidden_notes_keeps_them_hidden_and_open() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("hidden");
    bench.engine.toggle_all();
    bench.settle();

    let mut bench = disable_and_enable(bench);

    assert_eq!(bench.windows(), 0);
    bench.engine.toggle_all();
    assert_eq!(bench.window().view.text, "hidden");
}
