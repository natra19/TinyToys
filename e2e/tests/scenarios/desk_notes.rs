//! What the Desk Notes scenarios share (settings, note files, note windows, keys), and DN-01,
//! DN-04.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use e2e::{App, Desk, Window, wait_for, wait_until, windows_of};
use tt_win::input::Modifiers;
use tt_win::test_support::{
    ClipboardGuard, EditKind, TestWindow, WindowOptions, chord, move_mouse,
};
use tt_win::window_style::{Point, Rect, window_rect};

use crate::advanced_copy::{Bench, front, let_pass};
use crate::common::{CHORD, VK_ENTER, f_key};

pub const NEW: u16 = 1;
pub const FROM_CLIPBOARD: u16 = 2;
pub const TOGGLE: u16 = 3;
pub const ALL_NOTES: u16 = 5;

pub const CTRL: Modifiers = Modifiers {
    ctrl: true,
    ..Modifiers::NONE
};
pub const CTRL_SHIFT: Modifiers = Modifiers {
    ctrl: true,
    shift: true,
    ..Modifiers::NONE
};

/// Every shortcut without Win; the other tools off.
pub fn settings() -> String {
    let mut text = String::from("[desk_notes]\n");
    for (name, key) in [
        ("new_note_hotkey", NEW),
        ("clipboard_note_hotkey", FROM_CLIPBOARD),
        ("toggle_all_hotkey", TOGGLE),
        ("new_checklist_hotkey", 4),
        ("all_notes_hotkey", ALL_NOTES),
    ] {
        text.push_str(&format!("{name} = \"Ctrl+Alt+Shift+F{key}\"\n"));
    }
    for tool in ["advanced_copy", "always_on_top", "color_picker", "awake"] {
        text.push_str(&format!("[{tool}]\nenabled = false\n"));
    }
    text
}

pub struct Notes {
    /// Restored while the desk is still held, so it comes first.
    _clipboard: Option<ClipboardGuard>,
    pub desk: Desk,
    /// Another application: where hotkeys are pressed and where the focus returns.
    pub other: TestWindow,
}

impl Notes {
    pub fn new(id: &'static str) -> Option<Self> {
        let desk = Desk::acquire(id)?;
        Some(Self::with(None, desk))
    }

    /// For scenarios that write the clipboard: it is saved first and put back afterwards.
    pub fn with_clipboard(id: &'static str) -> Option<Self> {
        let (clipboard, desk) = Bench::new(id)?.into_parts();
        Some(Self::with(Some(clipboard), desk))
    }

    fn with(clipboard: Option<ClipboardGuard>, desk: Desk) -> Self {
        let other =
            TestWindow::open(EditKind::Edit, WindowOptions::default()).expect("test window");
        Self {
            _clipboard: clipboard,
            desk,
            other,
        }
    }

    /// A global hotkey, pressed with the other application in front.
    #[track_caller]
    pub fn hotkey(&self, number: u16) {
        front(&self.other);
        let target = self.other.target().expect("target");
        chord(&self.desk.session, &target, CHORD, f_key(number)).expect("hotkey");
    }

    /// Presses a hotkey that makes a note; returns it once it has the keyboard.
    #[track_caller]
    pub fn open_new(&self, app: &App, hotkey: u16) -> Window {
        let before = handles(app);
        self.hotkey(hotkey);
        wait_for("a new note with the keyboard", || {
            note_windows(app).into_iter().find(|note| {
                !before.contains(&note.handle())
                    && note.target().is_foreground()
                    && note.try_element("note-editor").is_some()
            })
        })
    }

    #[track_caller]
    pub fn key(&self, note: &Window, modifiers: Modifiers, key: u16) {
        note.press(&self.desk, modifiers, key);
    }

    #[track_caller]
    pub fn ctrl(&self, note: &Window, letter: char) {
        self.key(note, CTRL, letter as u16);
    }

    #[track_caller]
    pub fn enter(&self, note: &Window) {
        self.key(note, Modifiers::NONE, VK_ENTER);
    }

    /// Types `text`; `\n` is the Enter key.
    #[track_caller]
    pub fn write(&self, note: &Window, text: &str) {
        for (at, line) in text.split('\n').enumerate() {
            if at > 0 {
                self.enter(note);
            }
            if !line.is_empty() {
                note.type_text(&self.desk, line);
            }
        }
    }
}

pub fn note_windows(app: &App) -> Vec<Window> {
    windows_of(app.pid())
        .into_iter()
        .filter(|window| window.title() == "Note")
        .collect()
}

pub fn handles(app: &App) -> Vec<isize> {
    note_windows(app).iter().map(Window::handle).collect()
}

#[track_caller]
pub fn wait_notes(app: &App, count: usize) -> Vec<Window> {
    wait_until(&format!("{count} note windows"), || {
        note_windows(app).len() == count
    });
    note_windows(app)
}

/// The note window that shows a line holding `text`.
#[track_caller]
pub fn note_showing(app: &App, text: &str) -> Window {
    wait_for(&format!("a note showing {text:?}"), || {
        note_windows(app).into_iter().find(|note| note.shows(text))
    })
}

pub fn list_window(app: &App) -> Window {
    wait_for("All notes", || {
        windows_of(app.pid())
            .into_iter()
            .find(|w| w.title() == "All notes - Desk Notes")
    })
}

pub fn rect_of(window: &Window) -> Rect {
    window_rect(window.handle()).expect("window rect")
}

pub fn point_in(notes: &Notes, x: i32, y: i32) {
    move_mouse(&notes.desk.session, Point { x, y }).expect("pointer");
}

/// Ids of the `.md` files of a folder, oldest first.
pub fn ids_in(folder: &Path) -> Vec<String> {
    let mut ids: Vec<String> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter_map(|name| name.strip_suffix(".md").map(str::to_owned))
        .collect();
    ids.sort();
    ids
}

pub fn notes_dir(data: &Path) -> PathBuf {
    data.join("notes")
}

pub fn note_path(data: &Path, id: &str) -> PathBuf {
    notes_dir(data).join(format!("{id}.md"))
}

pub fn trash_dir(data: &Path) -> PathBuf {
    notes_dir(data).join("trash")
}

/// The only note there is.
#[track_caller]
pub fn only_note(app: &App) -> String {
    wait_for("one note file", || {
        let ids = ids_in(&notes_dir(app.data_dir()));
        (ids.len() == 1).then(|| ids[0].clone())
    })
}

/// The front matter the app writes for a new note with default settings.
pub fn front_matter(id: &str) -> String {
    let t = |from: usize, to: usize| &id[from..to];
    format!(
        "---\r\ncreated: {}-{}-{}T{}:{}:{}\r\ncolor: straw\r\ntext_size: 14\r\n---\r\n",
        t(0, 4),
        t(4, 6),
        t(6, 8),
        t(9, 11),
        t(11, 13),
        t(13, 15)
    )
}

pub fn read(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_default()
}

/// Waits for the file of a new note to be exactly its front matter and `body`.
#[track_caller]
pub fn wait_body(app: &App, id: &str, body: &str) {
    let expected = front_matter(id) + body;
    wait_bytes(&note_path(app.data_dir(), id), expected.as_bytes());
}

/// Test content only, so it may be shown when it differs.
#[track_caller]
pub fn wait_bytes(path: &Path, expected: &[u8]) {
    let start = std::time::Instant::now();
    while read(path) != expected {
        assert!(
            start.elapsed() < e2e::TIMEOUT,
            "the file holds {:?}, not {:?}",
            String::from_utf8_lossy(&read(path)),
            String::from_utf8_lossy(expected)
        );
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// Puts a note file in place before the app starts.
pub fn seed(data: &Path, id: &str, text: &str) {
    fs::create_dir_all(trash_dir(data)).expect("notes folder");
    fs::write(note_path(data, id), text).expect("seed note");
}

/// A layout in which these notes are open, so that they show at start.
pub fn seed_open(data: &Path, ids: &[&str]) {
    let text: String = ids
        .iter()
        .map(|id| format!("[notes.{id}]\nopen = true\n"))
        .collect();
    fs::write(data.join("notes-layout.toml"), text).expect("seed layout");
}

#[test]
#[ignore = "uses the real desktop"]
fn dn01_hotkey_opens_a_note_on_the_cursors_monitor() {
    let Some(notes) = Notes::new("DN-01") else {
        return;
    };
    let app = App::launch("DN-01", &settings());
    for (round, display) in tt_win::monitors::displays()
        .expect("monitors")
        .iter()
        .enumerate()
    {
        let work = display.monitor.work;
        point_in(&notes, work.x + work.width / 3, work.y + work.height / 3);
        let note = notes.open_new(&app, NEW);
        let at = rect_of(&note);
        assert!(
            at.x >= work.x
                && at.y >= work.y
                && at.x + at.width <= work.x + work.width
                && at.y + at.height <= work.y + work.height,
            "note {at:?} not inside work area {work:?}"
        );
        let text = format!("màn hình {round}");
        notes.write(&note, &text);
        wait_until("a file with the typed text", || {
            let dir = notes_dir(app.data_dir());
            ids_in(&dir).iter().any(|id| {
                read(&note_path(app.data_dir(), id)) == (front_matter(id) + &text).into_bytes()
            })
        });
        notes.ctrl(&note, 'W');
        wait_notes(&app, 0);
    }
}

#[test]
#[ignore = "uses the real desktop"]
fn dn04_hide_and_show_all() {
    let Some(notes) = Notes::new("DN-04") else {
        return;
    };
    let mut app = App::launch("DN-04", &settings());
    let texts = ["alpha one", "beta two", "gamma three"];
    for (at, text) in texts.iter().enumerate() {
        point_in(&notes, 200 + 320 * at as i32, 200);
        let note = notes.open_new(&app, NEW);
        notes.write(&note, text);
    }
    wait_until("three files", || {
        ids_in(&notes_dir(app.data_dir())).len() == 3
    });
    front(&notes.other);
    let places = |app: &App| -> Vec<(i32, i32, i32, i32)> {
        texts
            .iter()
            .map(|text| {
                let r = rect_of(&note_showing(app, text));
                (r.x, r.y, r.width, r.height)
            })
            .collect()
    };
    let before = places(&app);

    notes.hotkey(TOGGLE);
    wait_notes(&app, 0);
    notes.hotkey(TOGGLE);
    wait_notes(&app, 3);
    let_pass(Duration::from_millis(500));
    assert_eq!(
        places(&app),
        before,
        "the notes did not return to their places"
    );

    // hidden notes stay hidden across a restart
    notes.hotkey(TOGGLE);
    wait_notes(&app, 0);
    let_pass(Duration::from_millis(1500));
    app.restart();
    let_pass(Duration::from_secs(2));
    assert!(
        note_windows(&app).is_empty(),
        "hidden notes showed at start"
    );
    notes.hotkey(TOGGLE);
    wait_notes(&app, 3);
    assert_eq!(places(&app), before);
}
