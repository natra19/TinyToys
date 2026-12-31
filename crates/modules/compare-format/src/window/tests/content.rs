//! Content that comes in and goes out: clipboard, files, large input, the tree's copies.

use std::cell::RefCell;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Once;

use slint::platform::Key;
use tt_win::clipboard::{Content, Privacy};

use crate::module::tests::Setup;
use crate::window::{Clip, Reply, SaveTo, TimerKind};

const SECRET: &str = "s3cr3t-marker";

fn content(text: &str, privacy: Privacy) -> Content {
    Content {
        sequence: 1,
        formats: vec![13],
        privacy,
        text: Some(text.to_owned()),
        html: None,
        image: None,
        files: Vec::new(),
    }
}

thread_local! {
    static LOGGED: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// One subscriber for the whole test process, writing to the logging thread's own buffer: a
/// subscriber per test would race over tracing's cached interest.
struct Log;

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        LOGGED.with_borrow_mut(|log| log.extend_from_slice(bytes));
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn capture() {
    static SUBSCRIBED: Once = Once::new();
    SUBSCRIBED.call_once(|| {
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(|| Log)
            .init();
    });
}

fn logged() -> String {
    LOGGED.with_borrow(|log| String::from_utf8(log.clone()).expect("text"))
}

#[test]
fn private_content_never_reaches_the_window_or_the_log() {
    capture();
    let setup = Setup::opened();
    setup.enter("[1]");
    for by in 0..3 {
        match by {
            0 => setup.click("cf-paste"),
            1 => setup.key(&[Key::Control], "v"),
            _ => setup.key(&[Key::Shift], Key::Insert),
        }
        let read = Ok(content(SECRET, Privacy::excluded()));
        setup.clipboard(Clip::of(read));
    }
    assert_eq!(setup.input(), "[1]");
    assert_eq!(setup.notices(), ["Private content isn't shown here."; 3]);
    setup.click("cf-copy-result");
    assert!(!setup.desktop.copies.borrow()[0].contains(SECRET));
    assert!(logged().contains("formatted"), "the log is captured");
    assert!(!logged().contains(SECRET));
}

#[test]
fn content_and_names_are_not_logged() {
    capture();
    let setup = Setup::opened();
    setup.click("cf-paste");
    setup.clipboard(Clip::Text(format!("{{\"{SECRET}\": }}")));
    assert!(setup.status().starts_with("Line 1"));
    let logged = logged();
    assert!(
        logged.contains("syntax") && !logged.contains(SECRET),
        "{logged}"
    );
}

#[test]
fn each_paste_route_reads_once_and_inserts_at_the_caret() {
    let setup = Setup::opened();
    setup.enter("[1]");
    // the caret after the `1`
    setup.select(2, 2);
    for (route, pasted) in [(0, ",2"), (1, ",3"), (2, ",4"), (3, ",5")] {
        match route {
            0 => setup.click("cf-paste"),
            1 => setup.key(&[Key::Control], "v"),
            2 => setup.key(&[Key::Shift], Key::Insert),
            _ => setup.key(&[Key::Control, Key::Shift], "V"),
        }
        assert_eq!(setup.desktop.reads.borrow().len(), 1, "route {route}");
        let read = Ok(content(pasted, Privacy::default()));
        setup.clipboard(Clip::of(read));
    }
    assert_eq!(setup.input(), "[1,2,3,4,5]");
    assert_eq!(setup.status(), "Valid JSON · 7 lines", "validated at once");
}

#[test]
fn ctrl_v_with_caps_lock_is_the_apps_and_outside_an_input_does_nothing() {
    let setup = Setup::opened();
    setup.key(&[Key::Control], "V");
    assert_eq!(setup.desktop.reads.borrow().len(), 1);
    // on an element of the pane it is still the pane's
    setup.ui().invoke_hold_keyboard();
    setup.key(&[Key::Control], "v");
    assert_eq!(setup.desktop.reads.borrow().len(), 1);
}

#[test]
fn clipboard_failures_leave_the_input() {
    let setup = Setup::opened();
    setup.enter("[1]");
    for clip in [Clip::Empty, Clip::Failed, Clip::TooLarge] {
        setup.click("cf-paste");
        setup.clipboard(clip);
    }
    assert_eq!(setup.input(), "[1]");
    assert_eq!(
        setup.notices(),
        [
            "There's no text on the clipboard.",
            "Couldn't read the clipboard. Try again.",
            "That's too large. The limit is 16 MB.",
        ]
    );
}

#[test]
fn a_reply_for_a_closed_window_is_dropped() {
    let mut setup = Setup::opened();
    setup.click("cf-paste");
    setup.key(&[Key::Control], "w");
    tt_core::Module::on_action(&mut setup.module, crate::module::OPEN);
    setup.clipboard(Clip::Text("[1]".into()));
    assert_eq!(setup.input(), "");
}

fn large() -> String {
    let rows: Vec<String> = (0..12_000).map(|i| format!("{{\"id\":{i}}}")).collect();
    format!("[\n{}\n]", rows.join(",\n"))
}

#[test]
fn large_input_is_held_read_only_and_clear_gives_typing_back() {
    let setup = Setup::opened();
    let text = format!("{}\n", large()).repeat(2);
    setup.click("cf-paste");
    setup.clipboard(Clip::Text(text.clone()));
    assert!(setup.data(|d| d.get_input().large));
    assert_eq!(setup.input(), "", "the text box does not hold it");
    assert!(setup.find("cf-input").is_none());
    assert!(setup.find("cf-input-viewer").is_some());
    // the second array is an error, and Go to error scrolls the viewer
    assert!(
        setup.status().starts_with("Line 12003, column 1"),
        "{}",
        setup.status()
    );
    setup.click("cf-go-to-error");
    assert!(setup.data(|d| d.get_input_view().scroll) > 0.0);
    // paste replaces all of it
    setup.click("cf-paste");
    setup.clipboard(Clip::Text("[7]".into()));
    assert!(!setup.data(|d| d.get_input().large));
    assert_eq!(setup.input(), "[7]");
    setup.click("cf-paste");
    setup.clipboard(Clip::Text(large()));
    setup.click("cf-clear");
    assert!(setup.find("cf-input").is_some());
    assert_eq!(setup.status(), "No input");
}

#[test]
fn typing_past_the_limit_turns_read_only() {
    let setup = Setup::opened();
    setup.type_only(&"a".repeat(200 * 1024));
    assert!(
        !setup.data(|d| d.get_input().large),
        "the limit itself is typed"
    );
    setup.type_only(&"a".repeat(200 * 1024 + 1));
    assert!(setup.data(|d| d.get_input().large));
    setup.validate();
    assert_eq!(setup.data(|d| d.get_size()), "201 KB");
}

#[test]
fn cancel_keeps_the_large_input_on_screen() {
    let setup = Setup::opened();
    setup.click("cf-paste");
    let token = setup.desktop.reads.borrow_mut().remove(0);
    let clip = Clip::Text(large().repeat(2));
    setup.reply(Reply::Clipboard { token, clip });
    setup.desktop.fire(TimerKind::Working);
    setup.turn();
    setup
        .element("cf-cancel")
        .invoke_accessible_default_action();
    setup.settle();
    assert_eq!(setup.status(), "Cancelled.");
    assert!(setup.data(|d| slint::Model::row_count(&d.get_input_view().rows)) > 0);
}

fn opened_file(setup: &Setup, path: PathBuf) {
    setup.click("cf-open");
    let (token, _) = setup.desktop.opens.borrow_mut().remove(0);
    setup.reply(Reply::Chosen {
        token,
        path: Some(path),
    });
    setup.settle();
}

struct Target(PathBuf);

impl SaveTo for Target {
    fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
        std::fs::write(&self.0, bytes)
    }
}

fn utf16(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().flat_map(u16::to_le_bytes);
    [0xFF, 0xFE].into_iter().chain(units).collect()
}

#[test]
fn an_opened_file_names_the_input_and_saves_in_its_encoding() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("order.json");
    std::fs::write(&path, utf16("[\"é\"]")).expect("written");
    let setup = Setup::opened();
    opened_file(&setup, path.clone());
    assert_eq!(setup.data(|d| d.get_input().title), "order.json");
    assert!(setup.data(|d| d.get_ready()), "validated at once");

    setup.key(&[Key::Control], "s");
    let (token, request) = setup.desktop.saves.borrow_mut().remove(0);
    assert_eq!(request.file_name, "order.formatted.json");
    assert_eq!(request.default_extension, "json");
    let out = folder.path().join("out.json");
    setup.reply(Reply::Target {
        token,
        target: Some(Box::new(Target(out.clone()))),
    });
    setup.settle();
    assert_eq!(
        std::fs::read(out).expect("saved"),
        utf16("[\r\n  \"é\"\r\n]")
    );
    assert_eq!(std::fs::read(path).expect("kept"), utf16("[\"é\"]"));
    assert!(setup.notices().is_empty());
}

#[test]
fn unreadable_and_missing_files_keep_the_input() {
    let folder = tempfile::tempdir().expect("folder");
    let bad = folder.path().join("bad.txt");
    std::fs::write(&bad, [0xC3, 0x28]).expect("written");
    let setup = Setup::opened();
    setup.enter("[1]");
    opened_file(&setup, bad);
    opened_file(&setup, folder.path().join("missing.json"));
    assert_eq!(setup.input(), "[1]");
    assert_eq!(
        setup.notices(),
        [
            "This file isn't readable text. Use UTF-8, or UTF-16 with a byte order mark.",
            "Couldn't open the file.",
        ]
    );
}

#[test]
fn a_failed_save_says_so_also_after_the_window_closed() {
    let folder = tempfile::tempdir().expect("folder");
    let setup = Setup::opened();
    setup.enter("a = 1");
    setup.click("cf-save-as");
    let (token, request) = setup.desktop.saves.borrow_mut().remove(0);
    assert_eq!(request.file_name, "untitled.toml");
    setup.reply(Reply::Target {
        token,
        target: Some(Box::new(Target(folder.path().join("no/such/place")))),
    });
    setup.key(&[Key::Control], "w");
    assert_eq!(setup.notices(), ["Couldn't save the file."]);
}

#[test]
fn a_failed_copy_says_so() {
    let setup = Setup::opened();
    setup.reply(Reply::Copied(false));
    assert_eq!(setup.notices(), ["Couldn't copy. Try again."]);
}

const DOCUMENT: &str = r#"{"items":[{"first name":"Lan"},{"b":"A\n"}],"n":1.50}"#;

fn tree(setup: &Setup) {
    setup.enter(DOCUMENT);
    setup.click("cf-view-tree");
}

#[test]
fn tree_search_counts_and_copies_path_and_value() {
    let setup = Setup::opened();
    tree(&setup);
    setup.element("cf-tree-search").set_accessible_value("lan");
    setup.settle();
    assert_eq!(setup.data(|d| d.get_search_count()), "1 of 1");
    setup.click("cf-copy-path");
    setup.click("cf-copy-value");
    assert_eq!(
        *setup.desktop.copies.borrow(),
        ["$.items[0][\"first name\"]", "Lan"]
    );
    setup.element("cf-tree-search").set_accessible_value("zz");
    setup.settle();
    assert_eq!(setup.data(|d| d.get_search_count()), "0 of 0");
    setup.key(&[], Key::Escape);
    assert_eq!(setup.data(|d| d.get_search()), "");
    assert_eq!(setup.data(|d| d.get_search_count()), "");
}

#[test]
fn tree_search_steps_through_hits_both_ways() {
    let setup = Setup::opened();
    tree(&setup);
    setup.element("cf-tree-search").set_accessible_value("b");
    setup.settle();
    setup.element("cf-tree-search").set_accessible_value("a");
    setup.settle();
    // `first name` with its value, and the `A\n` string
    assert_eq!(setup.data(|d| d.get_search_count()), "1 of 2");
    setup.data(|d| d.invoke_search_step(-1));
    assert_eq!(setup.data(|d| d.get_search_count()), "2 of 2");
    setup.data(|d| d.invoke_search_step(1));
    assert_eq!(setup.data(|d| d.get_search_count()), "1 of 2");
}

#[test]
fn tree_keys_copy_from_the_selected_row() {
    let setup = Setup::opened();
    tree(&setup);
    setup.click("cf-collapse-all");
    setup.click("cf-expand-all");
    setup.key(&[Key::Control], "f");
    setup.element("cf-tree").invoke_accessible_default_action();
    setup.data(|d| d.invoke_tree_event(key_event(Key::End)));
    setup.settle();
    setup.key(&[Key::Control, Key::Shift], "C");
    assert_eq!(
        setup.desktop.copies.borrow().last().map(String::as_str),
        Some("$.n")
    );
}

fn key_event(key: Key) -> crate::ui::ViewerEvent {
    crate::ui::ViewerEvent {
        kind: crate::ui::ViewerEventKind::Key,
        text: key.into(),
        ..Default::default()
    }
}
