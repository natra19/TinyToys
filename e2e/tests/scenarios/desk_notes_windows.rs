//! DN-13, DN-15, DN-17 and DN-18: restart, Trash, window behaviour, switching off.

use std::fs;
use std::time::Duration;

use e2e::{App, Window, hold_hotkey, wait_for, wait_until, windows_of};
use tt_win::input::Modifiers;
use tt_win::monitors::{Display, displays};
use tt_win::window_style::{Rect, move_window};

use crate::advanced_copy::{front, let_pass, wait_notice};
use crate::common::{CHORD, f_key};
use crate::desk_notes::*;

const FIRST: &str = "20260101-120000-0001";
const SECOND: &str = "20260101-120000-0002";
const THIRD: &str = "20260101-120000-0003";

const WS_EX_TOPMOST: u32 = 0x8;
const WS_EX_TOOLWINDOW: u32 = 0x80;
const WS_EX_APPWINDOW: u32 = 0x4_0000;

fn ex_style(window: &Window) -> u32 {
    let handle = window.handle();
    let mut style = 0;
    let _ = winsafe::EnumWindows(|w| {
        if w.ptr() as isize == handle {
            style = w.style_ex().raw();
        }
        true
    });
    style
}

fn scaled(value: i32, display: &Display) -> i32 {
    (value * display.monitor.dpi as i32 + 48) / 96
}

#[track_caller]
fn wait_rect(app: &App, text: &str, expected: Rect) {
    let start = std::time::Instant::now();
    loop {
        let now = rect_of(&note_showing(app, text));
        if now == expected {
            return;
        }
        assert!(
            start.elapsed() < e2e::TIMEOUT,
            "{text}: {now:?}, not {expected:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn layout(app: &App, id: &str, key: &str) -> Option<toml::Value> {
    let text = fs::read_to_string(app.data_dir().join("notes-layout.toml")).ok()?;
    let table: toml::Table = text.parse().ok()?;
    table.get("notes")?.get(id)?.get(key).cloned()
}

#[test]
#[ignore = "uses the real desktop"]
fn dn13_notes_return_after_a_restart() {
    let Some(notes) = Notes::new("DN-13") else {
        return;
    };
    let mut all = displays().expect("monitors");
    // the primary first, then the others from the most negative coordinates
    all.sort_by_key(|d| (!d.primary, d.monitor.work.x + d.monitor.work.y));
    let primary = all[0].clone();
    let other = all.get(1).unwrap_or(&all[0]).clone();
    let third = all.get(2).unwrap_or(&other).clone();
    // notes on up to three monitors, at stored positions
    let place = |id: &str, display: &Display, x: i32| {
        format!(
            "[notes.{id}]\nopen = true\n[notes.{id}.position]\nmonitor = '{}'\ndpi = {}\n\
             x = {x}\ny = 100\nwidth = {}\nheight = {}\n",
            display.id,
            display.monitor.dpi,
            scaled(300, display),
            scaled(220, display),
        )
    };
    let text =
        place(FIRST, &primary, 120) + &place(SECOND, &other, 140) + &place(THIRD, &third, 600);
    let mut app = App::launch_prepared("DN-13", &settings(), |data| {
        seed(data, FIRST, &format!("{}primary note", front_matter(FIRST)));
        seed(data, SECOND, &format!("{}far note", front_matter(SECOND)));
        seed(
            data,
            THIRD,
            &format!("{}rolled note\r\n- [x] a\r\n- [ ] b", front_matter(THIRD)),
        );
        fs::write(data.join("notes-layout.toml"), &text).expect("layout");
    });
    let at = |display: &Display, x: i32| Rect {
        x: display.monitor.work.x + x,
        y: display.monitor.work.y + 100,
        width: scaled(300, display),
        height: scaled(220, display),
    };
    println!(
        "DN-13: primary dpi {}; others at {:?} dpi {} and {:?} dpi {}",
        primary.monitor.dpi,
        (other.monitor.work.x, other.monitor.work.y),
        other.monitor.dpi,
        (third.monitor.work.x, third.monitor.work.y),
        third.monitor.dpi
    );
    wait_rect(&app, "primary note", at(&primary, 120));
    wait_rect(&app, "far note", at(&other, 140));
    wait_rect(&app, "rolled note", at(&third, 600));

    let pinned = note_showing(&app, "far note");
    pinned.click(&notes.desk, "note-pin");
    pinned.click(&notes.desk, "note-colour");
    let picker = wait_for("the colour picker", || {
        windows_of(app.pid())
            .into_iter()
            .find(|w| w.title() == "Note colour")
    });
    picker.click(&notes.desk, "note-colour-mist");
    let rolled = note_showing(&app, "rolled note");
    rolled.click(&notes.desk, "note-roll");
    rolled.element("note-title");
    // a move by the window manager, to the other monitor
    let moved = note_showing(&app, "primary note");
    let target = Rect {
        x: other.monitor.work.x + 300,
        y: other.monitor.work.y + 450,
        width: scaled(340, &other),
        height: scaled(200, &other),
    };
    move_window(moved.handle(), target).expect("move");
    let_pass(Duration::from_millis(400));
    // a change of monitor scale may resize it once more
    move_window(moved.handle(), target).expect("move");
    let strip = Rect {
        height: scaled(32, &third),
        ..at(&third, 600)
    };
    wait_rect(&app, "rolled note", strip);
    wait_until("the state on disk", || {
        layout(&app, SECOND, "pinned") == Some(true.into())
            && layout(&app, THIRD, "rolled") == Some(true.into())
            && String::from_utf8_lossy(&read(&note_path(app.data_dir(), SECOND)))
                .contains("color: mist\r\n")
    });
    let_pass(Duration::from_millis(1500));
    let before: Vec<Rect> = ["primary note", "far note", "rolled note"]
        .iter()
        .map(|text| rect_of(&note_showing(&app, text)))
        .collect();
    assert_eq!(before[0], target);

    front(&notes.other);
    app.restart();
    wait_notes(&app, 3);
    for (text, rect) in ["primary note", "far note", "rolled note"]
        .iter()
        .zip(&before)
    {
        wait_rect(&app, text, *rect);
    }
    assert!(
        !note_windows(&app)
            .iter()
            .any(|n| n.target().is_foreground())
    );
    assert_ne!(
        ex_style(&note_showing(&app, "far note")) & WS_EX_TOPMOST,
        0,
        "not on top"
    );
    assert_eq!(
        ex_style(&note_showing(&app, "primary note")) & WS_EX_TOPMOST,
        0
    );
    let rolled = note_showing(&app, "rolled note");
    assert!(rolled.element("note-progress").name().contains("1/2"));
    rolled.click(&notes.desk, "note-roll");
    wait_rect(&app, "rolled note", at(&third, 600));
}

#[test]
#[ignore = "uses the real desktop"]
fn dn17_window_behaviour() {
    let Some(notes) = Notes::new("DN-17") else {
        return;
    };
    let app = App::launch("DN-17", &settings());
    let note = notes.open_new(&app, NEW);
    notes.write(&note, "window");
    let style = ex_style(&note);
    assert_ne!(style & WS_EX_TOOLWINDOW, 0, "in Alt+Tab");
    assert_eq!(style & WS_EX_APPWINDOW, 0, "on the taskbar");
    assert_eq!(style & WS_EX_TOPMOST, 0);
    notes.key(&note, CTRL_SHIFT, u16::from(b'T'));
    wait_until("on top", || ex_style(&note) & WS_EX_TOPMOST != 0);
    notes.key(&note, CTRL_SHIFT, u16::from(b'T'));
    wait_until("not on top", || ex_style(&note) & WS_EX_TOPMOST == 0);
    assert_eq!(
        ex_style(&note) & (WS_EX_TOOLWINDOW | WS_EX_APPWINDOW),
        WS_EX_TOOLWINDOW
    );

    let full = rect_of(&note);
    note.click(&notes.desk, "note-roll");
    wait_until("the strip only", || rect_of(&note).height < full.height / 3);
    note.click(&notes.desk, "note-roll");
    wait_until("the size back", || rect_of(&note) == full);

    // a size below the minimum is refused
    let small = Rect {
        width: 40,
        height: 30,
        ..full
    };
    move_window(note.handle(), small).expect("resize");
    let_pass(Duration::from_millis(600));
    let now = rect_of(&note);
    println!(
        "DN-17: asked for 40x30, window is {}x{}",
        now.width, now.height
    );
    let bigger = Rect {
        width: full.width + 80,
        height: full.height + 60,
        ..full
    };
    move_window(note.handle(), bigger).expect("resize");
    let id = only_note(&app);
    wait_until("the size on disk", || {
        layout(&app, &id, "position").and_then(|p| p.get("width").and_then(toml::Value::as_integer))
            == Some(bigger.width.into())
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn dn15_trash_undo_restore_delete_and_purge() {
    let Some(notes) = Notes::new("DN-15") else {
        return;
    };
    let old = "---\r\ndeleted: 2000-01-01T00:00:00\r\n---\r\nvery old";
    let app = App::launch_prepared("DN-15", &settings(), |data| {
        seed(data, FIRST, "x");
        fs::remove_file(note_path(data, FIRST)).expect("only the folders are wanted");
        fs::write(trash_dir(data).join(format!("{SECOND}.md")), old).expect("old");
    });
    let trashed = |id: &str| trash_dir(app.data_dir()).join(format!("{id}.md"));
    wait_until("the aged note to be purged", || !trashed(SECOND).exists());

    let note = notes.open_new(&app, NEW);
    notes.write(&note, "Trash me\n- [ ] item");
    let id = only_note(&app);
    wait_body(&app, &id, "Trash me\r\n- [ ] item");
    let path = note_path(app.data_dir(), &id);
    let original = read(&path);
    notes.ctrl(&note, 'D');
    wait_until("the note in Trash", || {
        trashed(&id).exists() && !path.exists()
    });
    wait_notice(&app, "Note deleted");
    let undo = windows_of(app.pid())
        .into_iter()
        .find(|w| w.title() == "TinyToys notice")
        .expect("notice");
    undo.element("notice-action").invoke();
    wait_bytes(&path, &original);
    let note = note_showing(&app, "Trash me");
    assert!(!trashed(&id).exists());

    note.activate(&notes.desk);
    notes.ctrl(&note, 'D');
    wait_until("the note in Trash", || trashed(&id).exists());
    notes.hotkey(ALL_NOTES);
    let list = list_window(&app);
    list.element("notes-tab-trash").select();
    list.element(&format!("notes-restore-{id}")).invoke();
    wait_bytes(&path, &original);

    list.element("notes-tab-notes").select();
    list.element(&format!("notes-delete-{id}")).invoke();
    wait_until("the note in Trash", || trashed(&id).exists());
    list.element("notes-tab-trash").select();
    list.element(&format!("notes-forever-{id}")).invoke();
    let cancel = list.element(&format!("notes-cancel-{id}"));
    assert!(trashed(&id).exists(), "deleted without asking");
    cancel.invoke();
    list.element(&format!("notes-forever-{id}")).invoke();
    list.element(&format!("notes-confirm-{id}")).invoke();
    wait_until("gone for good", || !trashed(&id).exists() && !path.exists());

    // closing: nothing typed leaves nothing; emptied goes to Trash with its last text
    front(&notes.other);
    let empty = notes.open_new(&app, NEW);
    notes.ctrl(&empty, 'W');
    wait_notes(&app, 0);
    let_pass(Duration::from_secs(1));
    assert!(ids_in(&notes_dir(app.data_dir())).is_empty());
    assert!(ids_in(&trash_dir(app.data_dir())).is_empty());

    let emptied = notes.open_new(&app, NEW);
    notes.write(&emptied, "last words");
    let id = only_note(&app);
    wait_body(&app, &id, "last words");
    notes.ctrl(&emptied, 'A');
    notes.key(&emptied, Modifiers::NONE, 0x2E);
    wait_body(&app, &id, "");
    notes.ctrl(&emptied, 'W');
    wait_until("the last text in Trash", || {
        read(&trashed(&id)).ends_with(b"---\r\nlast words")
    });
    assert!(ids_in(&notes_dir(app.data_dir())).is_empty());
}

#[test]
#[ignore = "uses the real desktop"]
fn dn18_switching_the_tool_off_and_on() {
    let Some(notes) = Notes::new("DN-18") else {
        return;
    };
    let app = App::launch("DN-18", &settings());
    let window = app.open_settings();
    for text in ["first kept", "second kept"] {
        let note = notes.open_new(&app, NEW);
        notes.write(&note, text);
    }
    wait_until("two files", || {
        ids_in(&notes_dir(app.data_dir())).len() == 2
    });
    let free = || {
        [NEW, FROM_CLIPBOARD, TOGGLE, ALL_NOTES]
            .iter()
            .all(|key| hold_hotkey(CHORD, f_key(*key)).is_some())
    };
    assert!(
        hold_hotkey(CHORD, f_key(NEW)).is_none(),
        "the hotkey is not registered"
    );

    window.element("switch-desk-notes").toggle();
    wait_notes(&app, 0);
    wait_until("the hotkeys to be free", free);
    assert_eq!(ids_in(&notes_dir(app.data_dir())).len(), 2);
    notes.hotkey(NEW);
    let_pass(Duration::from_secs(1));
    assert!(note_windows(&app).is_empty(), "a window while switched off");

    window.element("switch-desk-notes").toggle();
    wait_notes(&app, 2);
    note_showing(&app, "first kept");
    note_showing(&app, "second kept");
    wait_until("the hotkeys again", || {
        hold_hotkey(CHORD, f_key(NEW)).is_none()
    });
}
