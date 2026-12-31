//! The engine and the built app against real windows and the real clipboard. Source content
//! is written with the exclusion format and, in this build, so is every write of the engine.
//!
//! `cargo test -p advanced-copy --lib desktop -- --ignored --test-threads=1`; the test of the
//! real app also needs `TT_APP_EXE`, the path of `tinytoys.exe`.

use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use tt_core::convert::Format;
use tt_win::clipboard::{self, Item, READ_TIMEOUT, cf_html};
use tt_win::input::{Modifiers, held_modifiers};
use tt_win::test_support::{
    ChildProcess, ClipboardGuard, DesktopSession, EditKind, TestWindow, WindowOptions, chord, skip,
    write_clipboard,
};

use super::super::convert::Converter;
use super::super::windows::RealDesktop;
use super::super::{CopyKind, Engine, Event, Options, messages};
use super::options;

const HTML_TEXT: &str = "TT-MARK bold";
const VK_F9: u16 = 0x78;

/// Lock, saved clipboard and test window; dropped in the order that restores them safely.
struct Desk {
    window: TestWindow,
    _clipboard: ClipboardGuard,
    session: DesktopSession,
}

fn desk() -> Option<Desk> {
    let session = match DesktopSession::acquire() {
        Ok(session) => session,
        Err(error) => {
            skip(&error.to_string());
            return None;
        }
    };
    let guard = match ClipboardGuard::save() {
        Ok(guard) => guard,
        Err(error) => {
            skip(&error);
            return None;
        }
    };
    let window = TestWindow::open(EditKind::Edit, WindowOptions::default()).expect("test window");
    assert!(window.focus(), "the test window did not come to the front");
    Some(Desk {
        window,
        _clipboard: guard,
        session,
    })
}

fn engine() -> (
    Engine<RealDesktop>,
    mpsc::Receiver<Event>,
    tempfile::TempDir,
) {
    let (sender, events) = mpsc::channel();
    let temp = tempfile::tempdir().expect("temp dir");
    let desktop = RealDesktop {
        stop: Arc::new(AtomicBool::new(false)),
    };
    let engine = Engine::new(
        desktop,
        temp.path().to_path_buf(),
        Converter::default(),
        move |event| {
            let _ = sender.send(event);
        },
    );
    (engine, events, temp)
}

fn notices(events: &mpsc::Receiver<Event>) -> Vec<String> {
    events
        .try_iter()
        .filter_map(|event| match event {
            Event::Notice(text) => Some(text),
            _ => None,
        })
        .collect()
}

fn put_formatted() {
    let html = cf_html("<b>TT-MARK bold</b>");
    write_clipboard(vec![Item::Text(HTML_TEXT.to_owned()), Item::Html(html)]).expect("write");
}

fn clipboard_text() -> Option<String> {
    clipboard::read(READ_TIMEOUT).expect("read").text
}

fn wait_for_text(window: &TestWindow, expected: &str) -> bool {
    let start = Instant::now();
    while window.text() != expected {
        if start.elapsed() > Duration::from_secs(3) {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
    true
}

/// Checked before every run: the engine sends keys to the foreground window.
fn ready(desk: &Desk) -> tt_win::focus::Target {
    desk.session.check_user_idle().expect("nobody is there");
    let target = desk.window.target().expect("window");
    assert!(target.is_foreground(), "the test window is not in front");
    assert!(!held_modifiers().any(), "a modifier is down");
    target
}

#[test]
#[ignore = "uses the desktop"]
fn direct_paste_delivers_and_restores() {
    let Some(desk) = desk() else { return };
    let (mut engine, events, temp) = engine();
    put_formatted();
    let target = ready(&desk);
    engine.paste_direct(Some(target), Format::PlainText, &options());
    assert_eq!(notices(&events), Vec::<String>::new());
    assert!(wait_for_text(&desk.window, HTML_TEXT));
    let restored = clipboard::read(READ_TIMEOUT).expect("read");
    assert!(restored.html.is_some() && !restored.privacy.is_private());
    assert_eq!(restored.text.as_deref(), Some(HTML_TEXT));
    // the file format pastes the file, which the edit control shows as nothing
    desk.window.set_text("");
    let target = ready(&desk);
    engine.paste_direct(Some(target), Format::TextFile, &options());
    assert_eq!(notices(&events), Vec::<String>::new());
    assert_eq!(temp.path().read_dir().expect("dir").count(), 1);
}

#[test]
#[ignore = "uses the desktop"]
fn append_copy_collects_two_selections() {
    let Some(desk) = desk() else { return };
    let (mut engine, events, _temp) = engine();
    write_clipboard(vec![Item::Text("TT-MARK before".to_owned())]).expect("write");
    for text in ["TT-MARK one", "TT-MARK two"] {
        desk.window.set_text(text);
        desk.window.select_all();
        let target = ready(&desk);
        engine.copy(Some(target), CopyKind::Append, &options());
    }
    assert_eq!(notices(&events), ["Collected 1 item", "Collected 2 items"]);
    assert_eq!(
        clipboard_text().as_deref(),
        Some("TT-MARK one\r\nTT-MARK two")
    );
}

#[test]
#[ignore = "uses the desktop"]
fn copy_without_line_breaks_joins_and_an_empty_selection_changes_nothing() {
    let Some(desk) = desk() else { return };
    let (mut engine, events, _temp) = engine();
    write_clipboard(vec![Item::Text("TT-MARK before".to_owned())]).expect("write");
    desk.window.set_text("TT-MARK nothing");
    desk.window.select_none();
    let before = clipboard::sequence_number();
    let target = ready(&desk);
    let options = Options {
        copy_timeout: Duration::from_millis(300),
        ..options()
    };
    engine.copy(Some(target), CopyKind::NoLineBreaks, &options);
    assert_eq!(notices(&events), [messages::NO_TEXT]);
    assert_eq!(clipboard::sequence_number(), before);
    desk.window.set_text("TT-MARK wrapped\r\nline");
    desk.window.select_all();
    let target = ready(&desk);
    engine.copy(Some(target), CopyKind::NoLineBreaks, &options);
    assert_eq!(clipboard_text().as_deref(), Some("TT-MARK wrapped line"));
}

#[test]
#[ignore = "uses the desktop and the built app"]
fn the_real_app_pastes_plain_text_by_hotkey() {
    let Some(exe) = std::env::var_os("TT_APP_EXE") else {
        return skip("TT_APP_EXE is not set");
    };
    let data = tempfile::tempdir().expect("data dir");
    std::fs::write(
        data.path().join("settings.toml"),
        "[advanced_copy]\nplain_text_hotkey = \"Ctrl+Alt+F9\"\n",
    )
    .expect("settings");
    let Some(desk) = desk() else { return };
    put_formatted();
    let mut command = Command::new(exe);
    command.env("TINYTOYS_DATA_DIR", data.path());
    let _app = ChildProcess::spawn(&mut command).expect("app");
    let mods = Modifiers {
        ctrl: true,
        alt: true,
        ..Modifiers::NONE
    };
    let start = Instant::now();
    // the hotkey is registered some time after the start
    while desk.window.text().is_empty() && start.elapsed() < Duration::from_secs(30) {
        thread::sleep(Duration::from_secs(2));
        if !desk.window.text().is_empty() {
            break;
        }
        assert!(desk.window.focus());
        let target = ready(&desk);
        chord(&desk.session, &target, mods, VK_F9).expect("chord");
        wait_for_text(&desk.window, HTML_TEXT);
    }
    assert_eq!(desk.window.text(), HTML_TEXT);
    let restore_done = Instant::now();
    let restored = loop {
        thread::sleep(Duration::from_millis(100));
        let content = clipboard::read(READ_TIMEOUT).expect("read");
        if content.html.is_some() || restore_done.elapsed() > Duration::from_secs(3) {
            break content;
        }
    };
    assert!(restored.html.is_some(), "the original was not restored");
}
