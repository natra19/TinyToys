//! Every way text could get lost.

use super::fake::Bench;
use super::*;
use crate::store::{recovery_folder, write_recovery};

const SECOND: Duration = Duration::from_secs(1);

#[test]
fn a_kill_a_second_after_typing_loses_nothing() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("typed");
    drop(bench);

    let bench = disk.start();

    assert_eq!(bench.window().view.text, "typed");
}

#[test]
fn a_failed_save_keeps_the_text_and_retries_with_growing_pauses() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.engine.new_note();
    bench.engine.io.full = true;
    bench.type_text("precious");
    bench.pass(Duration::from_millis(500));

    assert!(bench.window().view.not_saved);
    assert!(disk.files().is_empty());
    let mut pauses = Vec::new();
    for _ in 0..7 {
        let at = bench.engine.next_deadline().expect("a retry");
        let pause = at - disk.world.borrow().now;
        pauses.push(pause.as_secs());
        bench.pass(pause);
    }
    assert_eq!(pauses, [1, 2, 4, 8, 16, 30, 30]);

    bench.engine.io.full = false;
    bench.pass(Duration::from_secs(30));
    assert_eq!(disk.notes(), ["precious"]);
    assert!(!bench.window().view.not_saved);
    bench.pass(SECOND);
    assert_eq!(bench.engine.next_deadline(), None);
}

#[test]
fn closing_or_hiding_a_note_that_cannot_be_saved_brings_it_back() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.engine.new_note();
    bench.engine.io.full = true;
    bench.type_text("precious");

    bench.event(NoteEvent::Close);
    assert_eq!(bench.windows(), 0);
    bench.settle();
    assert_eq!(bench.window().view.text, "precious");
    assert!(bench.window().view.not_saved);

    bench.engine.toggle_all();
    bench.settle();
    assert_eq!(bench.window().view.text, "precious");

    bench.engine.io.full = false;
    bench.event(NoteEvent::Close);
    bench.settle();
    assert_eq!(disk.notes(), ["precious"]);
    assert_eq!(bench.windows(), 0);
}

#[test]
fn stopping_while_a_save_is_under_way_saves_the_newest_text() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.engine.new_note();
    bench.type_text("first");
    bench.event(NoteEvent::Blurred);
    bench.type_text("first and second");

    let unsaved = bench.engine.shutdown(SECOND);

    assert!(unsaved.is_empty());
    assert_eq!(disk.notes(), ["first and second"]);
    assert_eq!(bench.windows(), 0);
}

#[test]
fn text_that_cannot_be_saved_at_stop_is_handed_back_and_recovers() {
    for stuck in [false, true] {
        let disk = Disk::new();
        let mut bench = disk.start();
        bench.note("old");
        bench.engine.io.full = !stuck;
        bench.engine.io.stuck = stuck;
        bench.type_text("new and unsaved");

        let unsaved = bench.engine.shutdown(SECOND);

        assert_eq!(unsaved.len(), 1, "stuck: {stuck}");
        drop(bench);
        let folder = recovery_folder(&disk.paths);
        write_recovery(&folder, unsaved[0].0, &unsaved[0].1).expect("copy");
        let bench = disk.start();
        assert_eq!(disk.notes(), ["new and unsaved", "old"]);
        assert_eq!(bench.windows(), 2);
        assert!(std::fs::read_dir(folder).expect("read").next().is_none());
    }
}

#[test]
fn a_note_reopened_while_closing_stays_and_keeps_what_is_typed() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.engine.new_note();
    bench.type_text("first");
    let id = {
        bench.event(NoteEvent::Blurred);
        bench.settle();
        bench.engine.all_notes();
        bench.settle();
        disk.world.borrow().rows[0].id
    };
    bench.type_text("second");
    bench.event(NoteEvent::Close);

    bench.engine.list_event(ListEvent::Open(id));
    assert_eq!(bench.window().view.text, "second");
    bench.type_text("third");
    bench.pass(SECOND);

    assert_eq!(disk.notes(), ["third"]);
    assert_eq!(bench.windows(), 1);
}

#[test]
fn deleting_while_a_save_is_under_way_trashes_the_newest_text() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.engine.new_note();
    bench.type_text("first");
    bench.event(NoteEvent::Blurred);
    bench.type_text("newest");

    bench.event(NoteEvent::Delete);
    bench.settle();

    assert!(disk.files().is_empty());
    assert_eq!(disk.trash(), ["newest"]);
}

#[test]
fn undoing_a_delete_after_an_edit_brings_the_edit_back() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("before");
    bench.type_text("after");

    bench.event(NoteEvent::Delete);
    bench.settle();
    assert_eq!(bench.notices(), ["Note deleted"]);
    bench.engine.undo_delete();
    bench.settle();

    assert_eq!(disk.notes(), ["after"]);
    assert!(disk.trash().is_empty());
    assert_eq!(bench.window().view.text, "after");
}

#[test]
fn a_delete_that_fails_leaves_the_note_on_screen() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("stays");
    bench.engine.io.full = true;
    bench.type_text("stays, edited");

    bench.event(NoteEvent::Delete);
    bench.settle();

    assert_eq!(bench.window().view.text, "stays, edited");
    assert!(bench.window().view.not_saved);
    bench.engine.io.full = false;
    bench.pass(Duration::from_secs(5));
    assert_eq!(disk.notes(), ["stays, edited"]);
}

#[test]
fn text_whose_event_has_not_arrived_survives_every_way_a_window_goes() {
    type Way = (&'static str, fn(&mut Bench<'_>));
    let ways: [Way; 6] = [
        ("close", |b| b.event(NoteEvent::Close)),
        ("hide", |b| b.engine.toggle_all()),
        ("delete", |b| b.event(NoteEvent::Delete)),
        ("delete from All notes", |b| {
            let id = b.engine.notes.values().next().expect("a note").id;
            b.engine.list_event(ListEvent::Delete(id));
        }),
        ("quit question", |b| {
            b.engine.flush(SECOND);
        }),
        ("quit, disable or session end", |b| {
            b.engine.shutdown(SECOND);
        }),
    ];
    for (name, way) in ways {
        let disk = Disk::new();
        let mut bench = disk.start();
        bench.note("saved");
        bench.type_unsent("saved and the rest");

        way(&mut bench);
        bench.settle();

        let files = if name.starts_with("delete") {
            disk.trash()
        } else {
            disk.notes()
        };
        assert_eq!(files, ["saved and the rest"], "{name}");
    }
}

#[test]
fn a_new_note_closed_before_its_first_event_is_kept() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.engine.new_note();
    bench.type_unsent("quick");
    bench.event(NoteEvent::Close);
    bench.settle();
    assert_eq!(disk.notes(), ["quick"]);
}

#[test]
fn a_refused_change_says_that_the_note_is_full() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("kept");
    bench.event(NoteEvent::TooLarge);
    assert_eq!(bench.notices(), ["Text is too large for a note."]);
    assert_eq!(bench.window().view.text, "kept");
}

#[test]
fn a_note_that_cannot_be_shown_is_left_alone_and_the_others_open() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("good");
    bench.note("hostile");
    drop(bench);
    let before = disk.files();
    disk.world.borrow_mut().windows.clear();
    disk.world.borrow_mut().broken = Some("hostile".to_owned());

    let mut bench = disk.start();
    bench.pass(SECOND);

    assert_eq!(bench.windows(), 1);
    assert_eq!(bench.window().view.text, "good");
    bench.engine.all_notes();
    bench.settle();
    let rows = disk.world.borrow().rows.clone();
    assert_eq!(rows.iter().filter(|row| row.unreadable).count(), 1);
    let id = rows.iter().find(|row| row.unreadable).expect("the note").id;
    bench.engine.list_event(ListEvent::Open(id));
    bench.engine.shutdown(SECOND);
    assert_eq!(disk.files(), before);
}
