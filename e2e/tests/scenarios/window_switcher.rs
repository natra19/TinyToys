//! WS-01 to WS-05 and WS-07 of the window switcher. WS-06 is in
//! `quick_access_shell`.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use e2e::{Desk, tray_menu, wait_until};
use tt_win::focus::Target;
use tt_win::input::Modifiers;
use tt_win::test_support::move_mouse;
use tt_win::window_style::{Rect, cursor_position};
use tt_win::windows_list::test_windows::{WindowGroup, previous_window, seen_at, tap};

use crate::common::{VK_ENTER, f_key};
use crate::window_switcher_support::{
    Marked, OPEN_KEY, assert_selected, cancel, hold_open, item_name, items, launch, marker,
    open_search, quick_tap, search, switcher, wait_closed, wait_front,
};

const VK_DOWN: u16 = 0x28;

#[test]
#[ignore = "uses the real desktop"]
fn ws01_lists_the_expected_windows() {
    let Some(desk) = Desk::acquire("WS-01") else {
        return;
    };
    let Some(mut app) = launch(&desk) else { return };
    let mark = marker("a");
    let titles = ["main", "dialog", "tool", "plain"].map(|part| format!("{mark} {part}"));
    let group = WindowGroup::open(&titles[0], &titles[1], &titles[2]).expect("windows");
    // the dialog has been active, so it stands for its group
    let dialog = Target::from_window(group.dialog).expect("dialog");
    wait_until("the dialog in front", || {
        if dialog.activate() {
            return true;
        }
        if let Ok(here) = cursor_position() {
            let _ = move_mouse(&desk.session, here);
        }
        dialog.activate()
    });
    let plain = Marked::open(titles[3].clone());

    let window = open_search(&desk, &mut app, &plain);
    search(&desk, &window, &mark, 2);
    assert!(window.has_item(&item_name(&titles[1])), "the dialog");
    assert!(window.has_item(&item_name(&titles[3])), "the plain window");
    assert!(!window.has_item(&item_name(&titles[0])), "the owner");
    assert!(!window.has_item(&item_name(&titles[2])), "the tool window");
    cancel(&desk, &window, app.pid());
}

/// Watches from another thread whether a switcher window of the app can ever be seen; the
/// result is where it was first.
fn watch(pid: u32, stop: Arc<AtomicBool>) -> thread::JoinHandle<Option<Rect>> {
    thread::spawn(move || {
        let mut seen = None;
        while !stop.load(Ordering::SeqCst) {
            let _ = winsafe::EnumWindows(|window| {
                let ours = window.GetWindowThreadProcessId().1 == pid
                    && window.GetWindowText().is_ok_and(|t| t == "Quick Switch");
                if ours {
                    seen = seen.or_else(|| seen_at(window.ptr() as isize));
                }
                true
            });
            thread::sleep(Duration::from_millis(1));
        }
        seen
    })
}

#[test]
#[ignore = "uses the real desktop"]
fn ws02_a_quick_tap_switches_and_shows_nothing() {
    let Some(desk) = Desk::acquire("WS-02") else {
        return;
    };
    let Some(app) = launch(&desk) else { return };
    let mark = marker("b");
    let b = Marked::open(format!("{mark} B"));
    let a = Marked::open(format!("{mark} A"));
    b.focus();
    a.focus();
    if previous_window() != Some(b.handle) {
        desk.skip("another window is between the two test windows");
        return;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let watcher = watch(app.pid(), stop.clone());
    quick_tap(&desk, &a);
    wait_front(&b);
    wait_closed(app.pid());
    // past the paint delay
    thread::sleep(Duration::from_millis(500));
    stop.store(true, Ordering::SeqCst);
    let seen = watcher.join().expect("watcher");
    assert_eq!(seen, None, "the switcher was visible");
}

#[test]
#[ignore = "uses the real desktop"]
fn ws03_holding_steps_forward_and_back() {
    let Some(desk) = Desk::acquire("WS-03") else {
        return;
    };
    let Some(mut app) = launch(&desk) else { return };
    let mark = marker("c");
    let [a, b, c] = ["A", "B", "C"].map(|part| Marked::open(format!("{mark} {part}")));
    a.focus();
    b.focus();
    c.focus();
    let pid = app.pid();
    let (hold, window) = hold_open(&desk, &mut app, &c);
    assert_selected(&window, &b.title);
    let step = |shift| {
        tap(&desk.session, &window.target(), shift, f_key(OPEN_KEY)).expect("hotkey");
    };
    step(false);
    assert_selected(&window, &a.title);
    // past the test windows: a window of the user, or back to the first one
    step(false);
    wait_until("the selection to leave the last test window", || {
        !window
            .elements_with_prefix("sw-item-")
            .iter()
            .any(|item| item.selected() == Some(true) && item.id() == "sw-item-2")
    });
    step(true);
    assert_selected(&window, &a.title);
    drop(hold);
    wait_front(&a);
    wait_closed(pid);
}

#[test]
#[ignore = "uses the real desktop"]
fn ws04_searching_ignores_diacritics_and_escape_returns() {
    let Some(desk) = Desk::acquire("WS-04") else {
        return;
    };
    let Some(mut app) = launch(&desk) else { return };
    let mark = marker("d");
    let note = Marked::open(format!("{mark} Ghi chú"));
    let original = Marked::open(format!("{mark} original"));
    let query = format!("{mark} ghi chu");
    let pid = app.pid();

    let window = open_search(&desk, &mut app, &original);
    search(&desk, &window, &query, 1);
    assert_selected(&window, &note.title);
    window.press(&desk, Modifiers::NONE, VK_ENTER);
    wait_front(&note);
    wait_closed(pid);

    let window = open_search(&desk, &mut app, &original);
    search(&desk, &window, &query, 1);
    cancel(&desk, &window, pid);
    wait_front(&original);
}

#[test]
#[ignore = "uses the real desktop"]
fn ws05_a_window_closed_meanwhile_is_reported() {
    let Some(desk) = Desk::acquire("WS-05") else {
        return;
    };
    let Some(mut app) = launch(&desk) else { return };
    let mark = marker("e");
    let gone = Marked::open(format!("{mark} gone"));
    let kept = Marked::open(format!("{mark} kept"));
    gone.focus();
    let pid = app.pid();
    let window = open_search(&desk, &mut app, &kept);
    search(&desk, &window, &mark, 2);
    assert_selected(&window, &kept.title);
    window.press(&desk, Modifiers::NONE, VK_DOWN);
    assert_selected(&window, &gone.title);

    let Marked {
        window: process,
        title,
        ..
    } = gone;
    let closed = process.target().expect("target");
    drop(process);
    wait_until("the test window to be gone", || !closed.is_valid());
    window.press(&desk, Modifiers::NONE, VK_ENTER);
    wait_until("the message", || {
        window.try_element("sw-message").is_some_and(|message| {
            let text = message.name();
            text.contains("That window has closed") && text.contains(&title)
        })
    });
    wait_until("one window left", || items(&window) == 1);
    assert!(switcher(pid).is_some(), "it stays open");
    cancel(&desk, &window, pid);
    wait_front(&kept);
}

/// Whether a file under `folder` holds the text, as UTF-8 or UTF-16.
fn holds(folder: &Path, text: &str) -> bool {
    let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let found = |bytes: &[u8], needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
    fs::read_dir(folder)
        .expect("data folder")
        .map(|entry| entry.expect("entry").path())
        .any(|path| {
            if path.is_dir() {
                return holds(&path, text);
            }
            let bytes = fs::read(&path).expect("data file");
            found(&bytes, text.as_bytes()) || found(&bytes, &wide)
        })
}

#[test]
#[ignore = "uses the real desktop"]
fn ws07_titles_and_queries_are_not_written() {
    let Some(desk) = Desk::acquire("WS-07") else {
        return;
    };
    let Some(mut app) = launch(&desk) else { return };
    let mark = marker("g");
    let private = Marked::open(format!("{mark} private"));
    let original = Marked::open(format!("{mark} original"));
    let pid = app.pid();

    let window = open_search(&desk, &mut app, &original);
    search(&desk, &window, &format!("{mark} private"), 1);
    assert_selected(&window, &private.title);
    window.press(&desk, Modifiers::NONE, VK_ENTER);
    wait_front(&private);
    wait_closed(pid);

    let window = open_search(&desk, &mut app, &original);
    search(&desk, &window, &format!("{mark} secretquery"), 0);
    cancel(&desk, &window, pid);

    let Some(menu) = tray_menu(pid) else {
        desk.skip("the tray menu did not open");
        return;
    };
    menu.item("Quit").invoke();
    wait_until("the app to quit", || app.has_ended());
    assert!(!holds(app.data_dir(), &mark), "the marker was written");
}
