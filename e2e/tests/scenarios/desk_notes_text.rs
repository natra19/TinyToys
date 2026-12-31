//! DN-05 to DN-09 and DN-16: the two states, formatting, check boxes, undo, redo and search.

use std::time::Duration;

use e2e::{App, Window, evidence_dir, wait_until};
use tt_win::input::Modifiers;
use tt_win::test_support::screenshot;
use tt_win::window_style::{Rect, move_window};

use crate::advanced_copy::let_pass;
use crate::common::{VK_ESCAPE, VK_TAB};
use crate::desk_notes::*;

const ID: &str = "20260101-120000-00aa";
const OTHER_ID: &str = "20260101-120000-00ab";

/// One seeded note, open in reading state.
fn seeded(id: &'static str, text: &str) -> Option<(Notes, App, Window)> {
    let notes = Notes::new(id)?;
    let app = App::launch_prepared(id, &settings(), |data| {
        seed(data, ID, text);
        seed_open(data, &[ID]);
    });
    let note = wait_notes(&app, 1).remove(0);
    note.element("note-reading");
    Some((notes, app, note))
}

#[test]
#[ignore = "uses the real desktop"]
fn dn05_formatted_view_and_untouched_file() {
    // LF and CRLF, an unknown key, supported and unsupported syntax
    let text = "---\ncreated: 2026-01-01T12:00:00\nmine: keep me\ncolor: sage\n---\n\
                # Heading one\n###### Heading six\r\n- bullet a\n  * nested b\n+ plus c\n\
                1. first\n7. seventh\n- [ ] open task\n- [x] done task\n\
                **strong** __also__ *it* _em_ ~~gone~~ `mono`\n\
                [named](https://a.example/) https://b.example/\n\
                | a | b |\n> quoted\n```\nfenced\n```\n![img](x.png)\n<u>under</u>\n\n\n end ";
    let Some((notes, app, note)) = seeded("DN-05", text) else {
        return;
    };
    // lines out of sight are not in the accessibility tree: make room for all of them
    let small = rect_of(&note);
    let tall = Rect {
        height: small.height * 4,
        ..small
    };
    move_window(note.handle(), tall).expect("resize");
    wait_until("the last line", || note.shows("end"));
    for part in [
        "Heading one",
        "Heading six",
        "bullet a",
        "nested b",
        "plus c",
        "first",
        "seventh",
        "open task",
        "done task",
        "strong also it em gone mono",
        "named",
        "| a | b |",
        "> quoted",
        "```",
        "fenced",
        "![img](x.png)",
        "<u>under</u>",
        "end",
    ] {
        assert!(
            note.shows(part),
            "no line shows {part:?}: {:#?}",
            note.dump()
        );
    }
    assert_eq!(note.checkbox("open task").toggled(), Some(false));
    assert_eq!(note.checkbox("done task").toggled(), Some(true));
    // the resized window needs a frame before it is captured
    let_pass(Duration::from_millis(800));
    let _ = std::fs::create_dir_all(evidence_dir());
    screenshot(note.handle(), &evidence_dir().join("DN-05-view.png")).expect("screenshot");

    // into editing and out again, then closed: not one byte changes
    note.activate(&notes.desk);
    notes.enter(&note);
    note.element("note-editor");
    notes.key(&note, Modifiers::NONE, VK_ESCAPE);
    notes.ctrl(&note, 'W');
    wait_notes(&app, 0);
    let_pass(Duration::from_millis(1500));
    assert_eq!(read(&note_path(app.data_dir(), ID)), text.as_bytes());
}

#[test]
#[ignore = "uses the real desktop"]
fn dn06_click_enter_and_escape() {
    let Some((notes, app, note)) = seeded("DN-06", "line one\r\nline two\r\nline three") else {
        return;
    };
    let line = note.item("line two");
    note.click_element(&notes.desk, &line, "line two");
    note.element("note-editor");
    notes.write(&note, " X");
    let path = note_path(app.data_dir(), ID);
    wait_bytes(&path, b"line one\r\nline two X\r\nline three");

    notes.key(&note, Modifiers::NONE, VK_ESCAPE);
    wait_until("the reading state", || {
        note.try_element("note-reading").is_some() && note.try_element("note-editor").is_none()
    });
    assert!(note.target().is_foreground(), "the first Esc left the note");
    notes.enter(&note);
    notes.write(&note, "Y");
    wait_bytes(&path, b"line one\r\nline two X\r\nline threeY");

    // a note made by hotkey gives the keyboard back to where it was pressed
    let new = notes.open_new(&app, NEW);
    notes.write(&new, "from the other window");
    notes.key(&new, Modifiers::NONE, VK_ESCAPE);
    wait_until("the reading state", || {
        new.try_element("note-editor").is_none()
    });
    notes.key(&new, Modifiers::NONE, VK_ESCAPE);
    wait_until("the other window in front", || {
        notes.other.target().is_ok_and(|t| t.is_foreground())
    });
    assert_eq!(note_windows(&app).len(), 2, "Esc closed a note");
}

#[test]
#[ignore = "uses the real desktop"]
fn dn07_format_keys_buttons_and_lists() {
    let Some(notes) = Notes::new("DN-07") else {
        return;
    };
    let app = App::launch("DN-07", &settings());
    let note = notes.open_new(&app, NEW);
    let word = "Tiếng Việt 🎉";
    notes.write(&note, word);
    let id = only_note(&app);
    wait_body(&app, &id, word);
    let formats: [(Modifiers, u8, &str); 9] = [
        (CTRL, b'B', "**Tiếng Việt 🎉**"),
        (CTRL, b'I', "*Tiếng Việt 🎉*"),
        (CTRL_SHIFT, b'X', "~~Tiếng Việt 🎉~~"),
        (CTRL, b'E', "`Tiếng Việt 🎉`"),
        (CTRL_SHIFT, b'H', "# Tiếng Việt 🎉"),
        (CTRL_SHIFT, b'8', "- Tiếng Việt 🎉"),
        (CTRL_SHIFT, b'7', "1. Tiếng Việt 🎉"),
        (CTRL_SHIFT, b'C', "- [ ] Tiếng Việt 🎉"),
        (CTRL, b'K', "[Tiếng Việt 🎉]()"),
    ];
    for (modifiers, key, wrapped) in formats {
        notes.ctrl(&note, 'A');
        notes.key(&note, modifiers, u16::from(key));
        wait_body(&app, &id, wrapped);
        // the selection stays in the text (a link puts the caret into the address)
        notes.key(&note, modifiers, u16::from(key));
        wait_body(&app, &id, word);
    }
    for (button, wrapped) in [
        ("note-format-bold", "**Tiếng Việt 🎉**"),
        ("note-format-italic", "*Tiếng Việt 🎉*"),
    ] {
        notes.ctrl(&note, 'A');
        note.click(&notes.desk, button);
        wait_body(&app, &id, wrapped);
        note.click(&notes.desk, button);
        wait_body(&app, &id, word);
    }

    notes.ctrl(&note, 'A');
    notes.write(&note, "- a\nb\n\n9. n\nm\n\n- [x] done\nnext\n\nplain");
    wait_body(
        &app,
        &id,
        "- a\r\n- b\r\n9. n\r\n10. m\r\n- [x] done\r\n- [ ] next\r\nplain",
    );
}

#[test]
#[ignore = "uses the real desktop"]
fn dn08_check_box_by_mouse_and_space() {
    let text = "- [ ] buy milk\r\n- [x] done thing\r\nplain";
    let Some((notes, app, note)) = seeded("DN-08", text) else {
        return;
    };
    let path = note_path(app.data_dir(), ID);
    let ticked = "- [x] buy milk\r\n- [x] done thing\r\nplain";

    let boxed = note.checkbox("buy milk");
    note.click_element(&notes.desk, &boxed, "check box");
    wait_bytes(&path, ticked.as_bytes());
    assert!(
        note.try_element("note-editor").is_none(),
        "the click started editing"
    );
    notes.ctrl(&note, 'Z');
    wait_bytes(&path, text.as_bytes());

    for _ in 0..30 {
        if note.checkbox("done thing").has_focus() {
            break;
        }
        notes.key(&note, Modifiers::NONE, VK_TAB);
        let_pass(Duration::from_millis(150));
    }
    assert!(
        note.checkbox("done thing").has_focus(),
        "Tab never reached the box"
    );
    notes.key(&note, Modifiers::NONE, u16::from(b' '));
    wait_bytes(&path, b"- [ ] buy milk\r\n- [ ] done thing\r\nplain");
    assert!(note.try_element("note-editor").is_none());
    notes.ctrl(&note, 'Z');
    wait_bytes(&path, text.as_bytes());
}

#[test]
#[ignore = "uses the real desktop"]
fn dn09_undo_and_redo_across_states() {
    let Some(notes) = Notes::new("DN-09") else {
        return;
    };
    let app = App::launch("DN-09", &settings());
    let note = notes.open_new(&app, NEW);
    notes.write(&note, "alpha ");
    let_pass(Duration::from_millis(1200));
    notes.write(&note, "beta");
    let id = only_note(&app);
    wait_body(&app, &id, "alpha beta");
    notes.ctrl(&note, 'A');
    notes.ctrl(&note, 'B');
    wait_body(&app, &id, "**alpha beta**");
    notes.key(&note, CTRL_SHIFT, u16::from(b'C'));
    wait_body(&app, &id, "- [ ] **alpha beta**");
    notes.key(&note, Modifiers::NONE, VK_ESCAPE);
    let boxed = note.checkbox("alpha beta");
    note.click_element(&notes.desk, &boxed, "check box");
    wait_body(&app, &id, "- [x] **alpha beta**");

    let states = [
        "- [ ] **alpha beta**",
        "**alpha beta**",
        "alpha beta",
        "alpha ",
        "",
    ];
    // the first undo in reading state, the rest in editing
    notes.ctrl(&note, 'Z');
    wait_body(&app, &id, states[0]);
    notes.enter(&note);
    note.element("note-editor");
    for state in &states[1..] {
        notes.ctrl(&note, 'Z');
        wait_body(&app, &id, state);
    }
    for state in states.iter().rev().skip(1).chain([&"- [x] **alpha beta**"]) {
        notes.ctrl(&note, 'Y');
        wait_body(&app, &id, state);
    }
}

#[test]
#[ignore = "uses the real desktop"]
fn dn16_search_ignores_case_and_diacritics() {
    let Some(notes) = Notes::new("DN-16") else {
        return;
    };
    let app = App::launch_prepared("DN-16", &settings(), |data| {
        seed(data, ID, "Ghi chú Đà Nẵng\r\nmột dòng");
        seed(data, OTHER_ID, "shopping list");
    });
    notes.hotkey(ALL_NOTES);
    let list = list_window(&app);
    let row = |id: &str| format!("notes-row-{id}");
    list.element(&row(ID));
    list.element(&row(OTHER_ID));
    list.click(&notes.desk, "notes-search");
    list.type_text(&notes.desk, "GHI CHU da");
    wait_until("only the match", || {
        list.try_element(&row(OTHER_ID)).is_none() && list.try_element(&row(ID)).is_some()
    });
    list.press(&notes.desk, CTRL, u16::from(b'A'));
    list.type_text(&notes.desk, "nothing like it");
    wait_until("the empty state", || {
        list.shows("No notes match \"nothing like it\".")
    });
    list.press(&notes.desk, CTRL, u16::from(b'A'));
    list.type_text(&notes.desk, "mot dong");
    list.element(&row(ID));
    list.press(&notes.desk, Modifiers::NONE, crate::common::VK_ENTER);
    let note = note_showing(&app, "một dòng");
    wait_until("the note to have the keyboard", || {
        note.target().is_foreground()
    });
    assert_eq!(note_windows(&app).len(), 1, "the wrong notes opened");
    assert!(
        !app.log().contains("mot dong"),
        "the search query was logged"
    );
    assert!(!app.log().contains("Ghi ch"), "note text in the log");
}
