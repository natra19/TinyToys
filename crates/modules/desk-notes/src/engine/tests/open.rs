//! Restarting, hiding, monitors, the clipboard, links, All notes and the log.

use std::fs;
use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use tt_core::notes::place::Rect;
use tt_win::clipboard::{Content, Privacy, cf_html};

use super::desktop::monitor;
use super::*;

const SECOND: Duration = Duration::from_secs(1);

fn clipboard(text: Option<&str>, html: Option<&str>, private: bool) -> Content {
    Content {
        sequence: 1,
        formats: if text.is_none() && html.is_none() {
            vec![]
        } else {
            vec![13]
        },
        privacy: if private {
            Privacy::excluded()
        } else {
            Privacy::default()
        },
        text: text.map(str::to_owned),
        html: html.map(cf_html),
        image: None,
        files: Vec::new(),
    }
}

fn from_clipboard(bench: &mut fake::Bench<'_>, content: Content) {
    bench.disk.clip.0.lock().expect("clip").content = Some(content);
    bench.engine.note_from_clipboard();
    bench.settle();
}

#[test]
fn a_note_returns_after_a_restart_without_taking_focus() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("here");
    let rect = Rect {
        x: 600,
        y: 300,
        width: 400,
        height: 300,
    };
    bench.event(NoteEvent::Moved(rect));
    bench.event(NoteEvent::Pin(true));
    bench.event(NoteEvent::Roll(true));
    bench.event(NoteEvent::Color(tt_core::notes::NoteColor::Lilac));
    bench.pass(SECOND);
    drop(bench);

    let bench = disk.start();

    let view = bench.window().view;
    assert!(!view.activate && !view.editing);
    assert!(view.pinned && view.rolled && view.rect == rect);
    assert_eq!(view.color, tt_core::notes::NoteColor::Lilac);
}

#[test]
fn hidden_notes_stay_hidden_until_shown() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("a");
    bench.note("b");

    bench.engine.toggle_all();
    bench.pass(SECOND);
    assert_eq!(bench.windows(), 0);
    assert_eq!(bench.engine.status(), "All notes hidden");
    drop(bench);
    let mut bench = disk.start();
    assert_eq!(bench.windows(), 0);
    assert!(bench.engine.all_hidden());

    bench.engine.toggle_all();
    assert_eq!(bench.windows(), 2);
    assert!(!bench.engine.all_hidden());
}

#[test]
fn a_note_waits_for_its_monitor() {
    let disk = Disk::new();
    let both = vec![monitor("main", 0, true), monitor("side", 1920, false)];
    disk.world.borrow_mut().monitors = both.clone();
    disk.world.borrow_mut().cursor = (2500, 200);
    let mut bench = disk.start();
    bench.note("on the side");
    let there = bench.window().view.rect;

    disk.world.borrow_mut().monitors.truncate(1);
    // Windows moves the window before the app hears of the change.
    bench.event(NoteEvent::Moved(Rect { x: 10, ..there }));
    bench.engine.display_changed();
    let here = bench.window().view.rect;
    assert!(here.x >= 0 && here.x + here.width <= 1920);
    bench.pass(SECOND);

    disk.world.borrow_mut().monitors = both;
    bench.engine.display_changed();
    assert_eq!(bench.window().view.rect, there);
}

#[test]
fn escape_returns_to_the_window_the_note_came_from() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.engine.new_note();

    bench.event(NoteEvent::EscapeToPrevious);
    bench.event(NoteEvent::Blurred);
    bench.event(NoteEvent::EscapeToPrevious);

    assert_eq!(disk.world.borrow().returned, [Some(42), None]);
    assert_eq!(bench.windows(), 1);
}

#[test]
fn a_clipboard_note_holds_markdown_or_the_exact_text() {
    let disk = Disk::new();
    let mut bench = disk.start();

    from_clipboard(
        &mut bench,
        clipboard(Some("Bold"), Some("<b>Bold</b>"), false),
    );
    assert_eq!(bench.window().view.text, "**Bold**");
    from_clipboard(&mut bench, clipboard(Some("a\nb\r\n c "), None, false));
    assert_eq!(bench.window().view.text, "a\nb\r\n c ");

    assert_eq!(disk.notes(), ["**Bold**", "a\nb\r\n c "]);
}

#[test]
fn a_clipboard_without_usable_text_makes_no_note() {
    let disk = Disk::new();
    let mut bench = disk.start();
    let large = "a".repeat(tt_core::notes::MAX_NOTE_BYTES + 1);
    let mut image = clipboard(None, None, false);
    image.formats = vec![8];
    for content in [
        clipboard(None, None, false),
        image,
        clipboard(Some("secret"), None, true),
        clipboard(Some(&large), None, false),
    ] {
        from_clipboard(&mut bench, content);
    }
    bench.engine.note_from_clipboard();
    bench.settle();

    assert_eq!(bench.windows(), 0);
    assert!(disk.files().is_empty());
    assert_eq!(
        bench.notices(),
        [
            "Clipboard is empty.",
            "Clipboard has no text.",
            "Private content isn't saved to notes.",
            "Text is too large for a note.",
            "Clipboard is busy. Try again.",
        ]
    );
}

#[test]
fn a_paste_takes_text_only_and_never_private_content() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.engine.new_note();
    for (content, after) in [
        (clipboard(Some("secret"), None, true), ""),
        (clipboard(Some("plain"), Some("<b>x</b>"), false), "plain"),
    ] {
        disk.clip.0.lock().expect("clip").content = Some(content);
        bench.event(NoteEvent::PasteWanted);
        bench.settle();
        assert_eq!(bench.window().view.text, after);
    }
}

#[test]
fn only_web_and_mail_links_reach_windows() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.engine.new_note();

    bench.event(NoteEvent::OpenLink("https://example.com".into()));
    bench.event(NoteEvent::OpenLink("file:///c:/windows/notepad.exe".into()));
    bench.settle();

    assert_eq!(
        disk.clip.0.lock().expect("clip").links,
        ["https://example.com"]
    );
    assert_eq!(bench.notices(), ["Can't open this link."]);
}

#[test]
fn all_notes_dates_recovered_copies_so_that_purge_can_take_them() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("# Title\r\nsecond");
    let trash = disk.paths.notes_trash_dir();
    fs::write(trash.join("20260101-000000-0002.md"), "kept copy").expect("write");

    bench.engine.all_notes();
    bench.settle();
    {
        let world = disk.world.borrow();
        assert_eq!(world.rows.len(), 1);
        assert_eq!(world.rows[0].title, "Title");
        assert!(world.rows[0].open);
        assert_eq!(world.trash_rows.len(), 1);
    }
    let dated = fs::read_to_string(trash.join("20260101-000000-0002.md")).expect("read");
    assert!(dated.contains("deleted: 2026-01-01"));

    disk.world.borrow_mut().day = 40;
    bench.engine.all_notes();
    bench.settle();
    assert!(disk.world.borrow().trash_rows.is_empty());
    assert!(disk.trash().is_empty());
}

#[test]
fn either_window_asking_for_settings_reaches_the_app() {
    let disk = Disk::new();
    let mut bench = disk.start();
    bench.note("a");
    bench.event(NoteEvent::Settings);
    bench.engine.all_notes();
    bench.settle();
    bench.engine.list_event(ListEvent::Settings);
    assert_eq!(bench.settings_asks(), 2);
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("log").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn no_note_text_reaches_the_log() {
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let disk = Disk::new();
        let mut bench = disk.start();
        bench.note("ZEBRA one");
        fs::write(disk.file(), "ZEBRA theirs").expect("edit");
        bench.type_text("ZEBRA mine");
        bench.pass(SECOND);
        bench.engine.io.full = true;
        bench.type_text("ZEBRA unsaved");
        bench.pass(SECOND);
        bench.event(NoteEvent::Delete);
        bench.settle();
        bench.event(NoteEvent::OpenLink("ftp://ZEBRA".into()));
        from_clipboard(&mut bench, clipboard(Some("ZEBRA secret"), None, true));
        let path = disk.file_named_by_listing();
        fs::write(path, [0xFF]).expect("damage");
        bench.event(NoteEvent::Focused);
        bench.settle();
        bench.engine.shutdown(SECOND);
    });
    let log = String::from_utf8(log.0.lock().expect("log").clone()).expect("utf-8");
    assert!(log.contains("not saved"), "the capture works: {log}");
    assert!(!log.contains("ZEBRA"), "{log}");
}
