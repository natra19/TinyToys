//! Autosave, discarding and external edits.

use std::fs;

use super::*;

const SECOND: Duration = Duration::from_secs(1);

#[test]
fn a_new_note_opens_at_the_cursor_and_is_saved_after_typing_stops() {
    let disk = Disk::new();
    let mut bench = disk.start();

    bench.engine.new_note();
    let view = bench.window().view;
    assert!(view.activate && view.editing);
    assert_eq!((view.rect.x, view.rect.y), (100, 100));
    bench.pass(SECOND);
    assert!(disk.files().is_empty(), "no text, no file");

    bench.type_text("mua sữa");
    bench.pass(Duration::from_millis(499));
    assert!(disk.files().is_empty());
    bench.pass(Duration::from_millis(1));
    assert_eq!(disk.notes(), ["mua sữa"]);
    assert_eq!(bench.engine.status(), "1 note, 1 open");
}

#[test]
fn typing_without_pause_is_saved_every_five_seconds() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.engine.new_note();
    let mut text = String::new();

    for _ in 0..14 {
        text.push('a');
        bench.type_text(&text);
        bench.pass(Duration::from_millis(400));
    }

    assert!(disk.notes()[0].len() >= 12, "saved while typing");
}

#[test]
fn losing_focus_saves_at_once() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.engine.new_note();
    bench.type_text("now");

    bench.event(NoteEvent::Blurred);
    bench.settle();

    assert_eq!(disk.notes(), ["now"]);
}

#[test]
fn a_note_that_never_had_text_leaves_nothing() {
    let disk = Disk::new();
    let mut bench = disk.start();
    for checklist in [false, true] {
        if checklist {
            bench.engine.new_checklist();
            assert_eq!(bench.window().view.text, "- [ ] ");
        } else {
            bench.engine.new_note();
        }
        bench.event(NoteEvent::Color(tt_core::notes::NoteColor::Sage));
        bench.event(NoteEvent::Close);
        bench.settle();
    }

    assert_eq!(bench.windows(), 0);
    assert!(disk.files().is_empty() && disk.trash().is_empty());
    assert_eq!(bench.engine.status(), "No notes yet");
}

#[test]
fn an_emptied_note_leaves_its_last_text_in_trash() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("kept text");

    bench.type_text("");
    bench.pass(SECOND);
    bench.event(NoteEvent::Close);
    bench.settle();

    assert!(disk.files().is_empty());
    assert_eq!(disk.trash(), ["kept text"]);
    assert_eq!(disk.world.borrow().undo_offered, 0);
}

#[test]
fn a_file_without_front_matter_stays_so_until_colour_or_size_change() {
    let disk = Disk::new();
    fs::create_dir_all(disk.paths.notes_dir()).expect("folder");
    let path = disk.paths.notes_dir().join("20260101-000000-0001.md");
    fs::write(&path, "plain\n").expect("write");
    let mut bench = disk.start();
    bench.engine.set_options(Options {
        color: tt_core::notes::NoteColor::Clay,
        text_size: 18,
        trash_days: 30,
    });
    let id = "20260101-000000-0001".parse().expect("id");

    bench.engine.list_event(ListEvent::Open(id));
    bench.settle();
    assert_eq!(bench.window().view.text_size, 18);
    assert_eq!(bench.window().view.color, tt_core::notes::NoteColor::Straw);
    bench.event(NoteEvent::Close);
    bench.settle();
    assert_eq!(fs::read_to_string(&path).expect("read"), "plain\n");

    bench.engine.list_event(ListEvent::Open(id));
    bench.settle();
    bench.type_text("plain, edited\n");
    bench.pass(SECOND);
    assert_eq!(fs::read_to_string(&path).expect("read"), "plain, edited\n");
    bench.event(NoteEvent::Color(tt_core::notes::NoteColor::Mist));
    bench.settle();
    let text = fs::read_to_string(&path).expect("read");
    assert!(text.contains("color: mist") && text.contains("text_size: 18"));
}

#[test]
fn an_edit_elsewhere_is_taken_over_when_nothing_is_unsaved() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("mine");
    fs::write(disk.file(), "theirs").expect("edit");

    bench.event(NoteEvent::Focused);
    bench.settle();
    assert_eq!(bench.window().view.text, "theirs");

    bench.type_text("theirs and mine");
    bench.pass(SECOND);
    assert_eq!(disk.notes(), ["theirs and mine"]);
    assert!(bench.notices().is_empty());
}

#[test]
fn an_edit_on_both_sides_keeps_both() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("start");
    let original = disk.file();
    fs::write(&original, "theirs").expect("edit");

    bench.type_text("mine");
    bench.event(NoteEvent::Focused);
    bench.pass(SECOND);
    bench.type_text("mine, more");
    bench.pass(SECOND);

    assert_eq!(disk.notes(), ["mine, more", "theirs"]);
    assert_eq!(fs::read_to_string(original).expect("read"), "theirs");
    let conflicts = bench.notices();
    assert_eq!(conflicts.len(), 1, "{conflicts:?}");
    assert!(conflicts[0].contains("saved as a new note"));
}

#[test]
fn a_file_deleted_elsewhere_closes_a_clean_note_and_returns_for_unsaved_text() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("one");
    fs::remove_file(disk.file()).expect("delete");

    bench.type_text("one, edited");
    bench.event(NoteEvent::Focused);
    bench.pass(SECOND);
    assert_eq!(disk.notes(), ["one, edited"]);

    fs::remove_file(disk.file()).expect("delete");
    bench.event(NoteEvent::Focused);
    bench.settle();
    assert_eq!(bench.windows(), 0);
    assert!(disk.files().is_empty());
}
