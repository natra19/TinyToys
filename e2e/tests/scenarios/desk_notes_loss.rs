//! DN-10 and the other ways a note could lose text: a killed process, and every action that
//! closes a note or the app directly after a key press.

use std::time::{Duration, Instant};

use e2e::{App, EndSession, Window, tray_menu, wait_until};

use crate::advanced_copy::let_pass;
use crate::desk_notes::*;

const ID: &str = "20260101-120000-00bb";

/// A new note whose file already holds `"saved "`.
fn started(notes: &Notes, app: &App) -> (Window, String) {
    let note = notes.open_new(app, NEW);
    notes.write(&note, "saved ");
    let id = only_note(app);
    wait_body(app, &id, "saved ");
    (note, id)
}

/// Keys can still be on their way when `type_text` returns; what comes next must not overtake
/// them.
#[track_caller]
fn wait_typed(note: &Window, text: &str) {
    wait_until("the text in the note", || {
        let editor = note.try_element("note-editor");
        editor.and_then(|e| e.value()).as_deref() == Some(text)
    });
}

/// The note file holds exactly this body, and the app shows it again after a new start.
#[track_caller]
fn survives(app: &mut App, id: &str, body: &str) {
    wait_body(app, id, body);
    // window state (open, hidden) is written half a second after it changes
    let_pass(Duration::from_millis(1500));
    app.kill();
    app.start_again();
    let_pass(Duration::from_secs(1));
    wait_body(app, id, body);
    assert_eq!(
        ids_in(&notes_dir(app.data_dir())),
        [id],
        "extra notes appeared"
    );
}

#[test]
#[ignore = "uses the real desktop"]
fn dn10a_kill_one_second_after_typing_stops() {
    let Some(notes) = Notes::new("DN-10a") else {
        return;
    };
    let mut app = App::launch("DN-10a", &settings());
    let (note, id) = started(&notes, &app);
    notes.write(&note, "Đã gõ xong 🎉\nsecond line");
    let_pass(Duration::from_secs(1));
    app.kill();
    let expected = front_matter(&id) + "saved Đã gõ xong 🎉\r\nsecond line";
    assert_eq!(read(&note_path(app.data_dir(), &id)), expected.as_bytes());
    app.start_again();
    note_showing(&app, "second line");
}

#[test]
#[ignore = "uses the real desktop"]
fn dn10b_kill_while_typing_keeps_all_but_the_last_seconds() {
    let Some(notes) = Notes::new("DN-10b") else {
        return;
    };
    let mut app = App::launch("DN-10b", &settings());
    let (note, id) = started(&notes, &app);
    let mut typed = String::from("saved ");
    let mut when = Vec::new();
    let start = Instant::now();
    // a key every 150 ms never leaves the 500 ms pause: only the 5 s limit saves
    while start.elapsed() < Duration::from_secs(13) {
        let letter = char::from(b'a' + (when.len() % 26) as u8);
        notes.write(&note, &letter.to_string());
        typed.push(letter);
        when.push(Instant::now());
        std::thread::sleep(Duration::from_millis(150));
    }
    let killed = Instant::now();
    app.kill();
    let bytes = read(&note_path(app.data_dir(), &id));
    let text = String::from_utf8(bytes).expect("UTF-8");
    let body = text
        .strip_prefix(&front_matter(&id))
        .expect("whole front matter");
    assert!(
        typed.starts_with(body),
        "not a prefix of the typed text: {body:?}"
    );
    let old = when
        .iter()
        .filter(|at| killed.duration_since(**at) > Duration::from_millis(5500))
        .count();
    let kept = body.len() - "saved ".len();
    println!(
        "DN-10b: {kept} of {} keys on disk, {old} older than 5.5 s",
        when.len()
    );
    assert!(kept >= old, "text older than 5.5 s was lost");
    app.start_again();
    note_showing(&app, "saved ");
}

#[test]
#[ignore = "uses the real desktop"]
fn dn10c_kill_during_saves_leaves_a_whole_file() {
    let Some(notes) = Notes::new("DN-10c") else {
        return;
    };
    let front = "---\r\ncreated: 2026-01-01T12:00:00\r\ncolor: straw\r\ntext_size: 14\r\n---\r\n";
    let mut body = format!("{}\r\n", "x".repeat(99)).repeat(400);
    body.push_str("end");
    let seeded = format!("{front}{body}");
    let mut app = App::launch_prepared("DN-10c", &settings(), |data| {
        seed(data, ID, &seeded);
        seed_open(data, &[ID]);
    });
    let path = note_path(app.data_dir(), ID);
    let (mut old_kept, mut new_kept) = (0, 0);
    // around the moment the autosave fires, 500 ms after the key
    for delay in [
        430, 480, 500, 520, 540, 560, 600, 700, 850, 1000, 1500, 3000,
    ] {
        let note = wait_notes(&app, 1).remove(0);
        note.element("note-reading");
        note.activate(&notes.desk);
        notes.enter(&note);
        note.element("note-editor");
        let before = String::from_utf8(read(&path)).expect("UTF-8");
        note.type_text(&notes.desk, "Z");
        std::thread::sleep(Duration::from_millis(delay));
        app.kill();
        let added = format!("{before}Z");
        // between the two renames of `ReplaceFileW` the note has only its backup and its complete
        // new version; the next start puts one of them in place
        let after = match std::fs::read(&path) {
            Ok(bytes) => String::from_utf8(bytes).expect("UTF-8"),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                println!("DN-10c: killed after {delay} ms, in the middle of the replacement");
                app.start_again();
                let recovered = String::from_utf8(read(&path)).expect("UTF-8");
                assert!(!recovered.is_empty(), "the note was not recovered");
                recovered
            }
            Err(error) => panic!("the note cannot be read: {error}"),
        };
        assert!(
            after == before || after == added,
            "a torn file after {delay} ms: {} bytes, {} before",
            after.len(),
            before.len()
        );
        println!("DN-10c: killed after {delay} ms, saved: {}", after == added);
        if after == before {
            old_kept += 1;
        } else {
            new_kept += 1;
        }
        if app.has_ended() {
            app.start_again();
        }
        assert_eq!(
            ids_in(&notes_dir(app.data_dir())),
            [ID],
            "extra notes appeared"
        );
        // a complete new version whose move was cut off is put in place by the next start
        let restarted = read(&path);
        assert!(
            restarted == after.as_bytes() || restarted == added.as_bytes(),
            "a restart lost or tore the file after {delay} ms"
        );
    }
    println!("DN-10c: {old_kept} kills left the old file, {new_kept} the new one");
    // both sides of the write must have been hit, or nothing was tried
    assert!(
        old_kept > 0 && new_kept > 0,
        "no kill on one side of the save"
    );
}

#[test]
#[ignore = "uses the real desktop"]
fn dn10d_close_hide_and_delete_directly_after_a_key() {
    let Some(notes) = Notes::new("DN-10d") else {
        return;
    };
    let mut app = App::launch("DN-10d", &settings());
    let (note, id) = started(&notes, &app);

    notes.write(&note, "W");
    notes.ctrl(&note, 'W');
    wait_notes(&app, 0);
    survives(&mut app, &id, "saved W");
    // closed notes stay closed: open it again through All notes
    notes.hotkey(ALL_NOTES);
    let list = e2e::wait_for("All notes", || {
        e2e::windows_of(app.pid())
            .into_iter()
            .find(|w| w.title() == "All notes - Desk Notes")
    });
    list.click(&notes.desk, &format!("notes-row-{id}"));
    let note = note_showing(&app, "saved W");

    note.activate(&notes.desk);
    notes.enter(&note);
    note.element("note-editor");
    note.type_text(&notes.desk, "H");
    // the hotkey goes to the note itself, so that no blur saves first
    notes.key(&note, crate::common::CHORD, crate::common::f_key(TOGGLE));
    wait_notes(&app, 0);
    survives(&mut app, &id, "saved WH");
    notes.hotkey(TOGGLE);
    let note = note_showing(&app, "saved WH");

    note.activate(&notes.desk);
    notes.enter(&note);
    note.element("note-editor");
    note.type_text(&notes.desk, "D");
    notes.ctrl(&note, 'D');
    wait_notes(&app, 0);
    let trashed = trash_dir(app.data_dir()).join(format!("{id}.md"));
    wait_until("the trashed note", || {
        String::from_utf8_lossy(&read(&trashed)).ends_with("---\r\nsaved WHD")
    });
    assert!(ids_in(&notes_dir(app.data_dir())).is_empty());
}

#[test]
#[ignore = "uses the real desktop"]
fn dn10e_switch_the_tool_off_directly_after_a_key() {
    let Some(notes) = Notes::new("DN-10e") else {
        return;
    };
    let mut app = App::launch("DN-10e", &settings());
    let window = app.open_settings();
    let switch = window.element("switch-desk-notes");
    let (note, id) = started(&notes, &app);
    let path = note_path(app.data_dir(), &id);
    note.type_text(&notes.desk, "off");
    wait_typed(&note, "saved off");
    let early = !read(&path).ends_with(b"off");
    // UI Automation: the note keeps the keyboard, so no blur saves first
    switch.toggle();
    wait_notes(&app, 0);
    println!("DN-10e: switched off before the autosave: {early}");
    survives(&mut app, &id, "saved off");
}

#[test]
#[ignore = "uses the real desktop"]
fn dn10f_session_end_directly_after_a_key() {
    let Some(notes) = Notes::new("DN-10f") else {
        return;
    };
    let mut app = App::launch("DN-10f", &settings());
    let (note, id) = started(&notes, &app);
    let mut session = EndSession::prepare(&app);
    let path = note_path(app.data_dir(), &id);
    note.activate(&notes.desk);
    note.type_text(&notes.desk, "end");
    let early = !read(&path).ends_with(b"end");
    session.send();
    app.wait_ended();
    println!("DN-10f: message sent before the autosave: {early}");
    app.start_again();
    survives(&mut app, &id, "saved end");
}

#[test]
#[ignore = "uses the real desktop"]
fn dn10g_quit_from_the_tray_after_a_key() {
    let Some(notes) = Notes::new("DN-10g") else {
        return;
    };
    let mut app = App::launch("DN-10g", &settings());
    let (note, id) = started(&notes, &app);
    note.type_text(&notes.desk, "quit");
    wait_typed(&note, "saved quit");
    let Some(menu) = tray_menu(app.pid()) else {
        notes.desk.skip("the tray menu cannot be reached");
        return;
    };
    menu.item("Quit").invoke();
    app.wait_ended();
    app.start_again();
    survives(&mut app, &id, "saved quit");
}
