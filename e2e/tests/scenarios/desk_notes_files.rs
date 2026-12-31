//! DN-11 and DN-12: a file that cannot be written, and files changed behind the app.

use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::time::Duration;

use e2e::{App, Window, notices_of, tray_menu, wait_for, wait_until};

use crate::advanced_copy::{front, let_pass, wait_notice};
use crate::desk_notes::*;

const ID: &str = "20260101-120000-00cc";

/// Holds the file so that nothing else can read, write or replace it; freed on drop.
fn lock(path: &Path) -> File {
    OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .expect("exclusive handle")
}

fn notice_window(app: &App, text: &str) -> Window {
    wait_for("the notice", || {
        notices_of(app.pid()).into_iter().find(|w| w.shows(text))
    })
}

const QUESTION: &str = "Some notes aren't saved. Quit anyway?";

fn ask_to_quit(notes: &Notes, app: &App) -> bool {
    let Some(menu) = tray_menu(app.pid()) else {
        notes
            .desk
            .skip("the tray menu cannot be reached: quit question not verified");
        return false;
    };
    menu.item("Quit").invoke();
    true
}

#[test]
#[ignore = "uses the real desktop"]
fn dn11_save_failure_shows_keeps_and_retries() {
    let Some(notes) = Notes::new("DN-11") else {
        return;
    };
    let mut app = App::launch("DN-11", &settings());
    let note = notes.open_new(&app, NEW);
    notes.write(&note, "one ");
    let id = only_note(&app);
    wait_body(&app, &id, "one ");
    let path = note_path(app.data_dir(), &id);

    let held = lock(&path);
    notes.write(&note, "two ");
    note.element("note-not-saved");
    // closing does not lose it: the note comes back and says so
    notes.ctrl(&note, 'W');
    let note = wait_for("the note to come back", || {
        note_windows(&app)
            .into_iter()
            .find(|n| n.try_element("note-not-saved").is_some())
    });
    drop(held);
    wait_body(&app, &id, "one two ");
    wait_until("the mark to go", || {
        note.try_element("note-not-saved").is_none()
    });

    // quit while unsaved asks; ignored, the app stays
    let held = lock(&path);
    note.activate(&notes.desk);
    notes.enter(&note);
    note.element("note-editor");
    notes.write(&note, "three ");
    note.element("note-not-saved");
    if !ask_to_quit(&notes, &app) {
        return;
    }
    notice_window(&app, QUESTION);
    let_pass(Duration::from_secs(12));
    assert!(!app.has_ended(), "the app quit without an answer");
    drop(held);
    wait_body(&app, &id, "one two three ");

    // Quit anyway: the text is kept aside and becomes a note at the next start
    let held = lock(&path);
    let note = note_windows(&app).remove(0);
    note.activate(&notes.desk);
    notes.enter(&note);
    note.element("note-editor");
    notes.write(&note, "four");
    note.element("note-not-saved");
    assert!(ask_to_quit(&notes, &app));
    notice_window(&app, QUESTION)
        .element("notice-action")
        .invoke();
    app.wait_ended();
    let recovery = app
        .data_dir()
        .join("notes-recovery")
        .join(format!("{id}.md"));
    assert!(
        read(&recovery).ends_with(b"one two three four"),
        "no recovery copy of the text"
    );
    drop(held);
    app.start_again();
    wait_until("the recovered text in a note file", || {
        let dir = notes_dir(app.data_dir());
        ids_in(&dir)
            .iter()
            .any(|id| read(&note_path(app.data_dir(), id)).ends_with(b"one two three four"))
    });
}

/// A seeded open note, in reading state, without the keyboard.
fn seeded(name: &'static str, notes: &Notes) -> (App, Window) {
    let text = format!("{}original", front_matter(ID));
    let app = App::launch_prepared(name, &settings(), |data| {
        seed(data, ID, &text);
        seed_open(data, &[ID]);
    });
    let note = note_showing(&app, "original");
    front(&notes.other);
    (app, note)
}

fn edit(notes: &Notes, note: &Window) {
    note.activate(&notes.desk);
    notes.enter(note);
    note.element("note-editor");
}

#[test]
#[ignore = "uses the real desktop"]
fn dn12a_changed_and_deleted_without_unsaved_text() {
    let Some(notes) = Notes::new("DN-12a") else {
        return;
    };
    let (app, note) = seeded("DN-12a", &notes);
    let path = note_path(app.data_dir(), ID);
    let changed = format!("{}changed outside", front_matter(ID));
    fs::write(&path, &changed).expect("change");
    note.activate(&notes.desk);
    note_showing(&app, "changed outside");
    let_pass(Duration::from_secs(1));
    assert_eq!(read(&path), changed.as_bytes());
    assert_eq!(ids_in(&notes_dir(app.data_dir())), [ID]);

    front(&notes.other);
    let_pass(Duration::from_millis(500));
    fs::remove_file(&path).expect("delete");
    // the window closes as soon as it gets the keyboard, so there is nothing to wait in front
    let target = note.target();
    wait_until("the note to close", || {
        target.activate();
        note_windows(&app).is_empty()
    });
    let_pass(Duration::from_secs(1));
    assert!(
        ids_in(&notes_dir(app.data_dir())).is_empty(),
        "written again"
    );
}

#[test]
#[ignore = "uses the real desktop"]
fn dn12b_changed_with_unsaved_text_keeps_both() {
    let Some(notes) = Notes::new("DN-12b") else {
        return;
    };
    let (app, note) = seeded("DN-12b", &notes);
    let path = note_path(app.data_dir(), ID);
    edit(&notes, &note);
    let outside = format!("{}theirs", front_matter(ID));
    notes.write(&note, " mine");
    fs::write(&path, &outside).expect("change");
    wait_notice(&app, "The file changed. Your text was saved as a new note.");
    wait_until("two notes", || {
        ids_in(&notes_dir(app.data_dir())).len() == 2
    });
    assert_eq!(
        read(&path),
        outside.as_bytes(),
        "the changed file was touched"
    );
    let ids = ids_in(&notes_dir(app.data_dir()));
    let mine = ids.iter().find(|id| *id != ID).expect("new note");
    assert!(read(&note_path(app.data_dir(), mine)).ends_with(b"original mine"));
}

#[test]
#[ignore = "uses the real desktop"]
fn dn12c_deleted_with_unsaved_text_is_written_again() {
    let Some(notes) = Notes::new("DN-12c") else {
        return;
    };
    let (app, note) = seeded("DN-12c", &notes);
    let path = note_path(app.data_dir(), ID);
    edit(&notes, &note);
    notes.write(&note, " mine");
    fs::remove_file(&path).expect("delete");
    wait_body(&app, ID, "original mine");
    assert_eq!(note_windows(&app).len(), 1);
}

#[test]
#[ignore = "uses the real desktop"]
fn dn12d_corrupted_files_are_left_untouched() {
    let Some(notes) = Notes::new("DN-12d") else {
        return;
    };
    let (app, note) = seeded("DN-12d", &notes);
    let path = note_path(app.data_dir(), ID);
    let broken: &[u8] = b"\xff\xfe broken \xc3";
    fs::write(&path, broken).expect("corrupt");
    note.activate(&notes.desk);
    wait_notice(&app, "Can't read this note.");
    assert_eq!(read(&path), broken);

    // with unsaved text on top
    edit(&notes, &note);
    notes.write(&note, " mine");
    let_pass(Duration::from_secs(4));
    assert_eq!(read(&path), broken, "the unreadable file was overwritten");
    let elsewhere = ids_in(&notes_dir(app.data_dir()))
        .iter()
        .any(|id| id != ID && read(&note_path(app.data_dir(), id)).ends_with(b" mine"));
    let marked = note_windows(&app)
        .iter()
        .any(|n| n.try_element("note-not-saved").is_some());
    println!("DN-12d: saved elsewhere: {elsewhere}, marked not saved: {marked}");
    assert!(
        elsewhere || marked,
        "the typed text is neither saved nor marked"
    );
    assert!(
        note_windows(&app).iter().any(|n| n.shows(" mine")
            || n.try_element("note-editor")
                .and_then(|e| e.value())
                .is_some_and(|v| v.contains(" mine"))),
        "the typed text is not on screen"
    );
}
