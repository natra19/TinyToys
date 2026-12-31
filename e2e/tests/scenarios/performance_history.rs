//! PH-01 to PH-03: the recorded history. No screenshots: the views show the user's processes.
//! Only the name of this test's own process is looked for.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use e2e::{App, Desk, Window, hold_hotkey, wait_for, wait_until};
use tt_win::input::Modifiers;

use crate::common::{CHORD, VK_ESCAPE, go_to, wait_saved};
use crate::converter_support::CTRL;
use crate::performance_support::*;

const KEY_H: u16 = 0x48;
const VK_LEFT: u16 = 0x25;
/// Longer than the first write, 50 s after the first record, which follows a 10 s baseline.
const RECORDING: Duration = Duration::from_secs(75);

/// The app with its window open from the hotkey; `None` after a skip.
fn open(scenario: &'static str, desk: &Desk) -> Option<(App, Window, Window)> {
    if hold_hotkey(CHORD, OPEN).is_none() {
        desk.skip("another program owns Ctrl+Alt+Shift+F11");
        return None;
    }
    let app = App::launch(scenario, &settings()).without_screenshots();
    let page = app.open_settings();
    page.activate(desk);
    press_hotkey(desk, &page);
    let window = wait_open(&app);
    Some((app, page, window))
}

/// Bytes of all day files.
fn recorded(data: &Path) -> u64 {
    let Ok(files) = fs::read_dir(data.join("history")) else {
        return 0;
    };
    files
        .filter_map(|file| file.ok()?.metadata().ok())
        .map(|found| found.len())
        .sum()
}

/// One busy thread, so that this process is among the busiest.
struct Busy {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Busy {
    fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let seen = stop.clone();
        let thread = thread::spawn(move || {
            while !seen.load(Ordering::Relaxed) {
                std::hint::spin_loop();
            }
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Waits for `time` to pass; the recording itself is what is waited for.
fn let_record(time: Duration) {
    let until = Instant::now() + time;
    while Instant::now() < until {
        thread::sleep(Duration::from_secs(1));
    }
}

#[test]
#[ignore = "uses the real desktop"]
fn ph01_off_by_default() {
    let Some(desk) = Desk::acquire("PH-01") else {
        return;
    };
    let Some((app, _page, window)) = open("PH-01", &desk) else {
        return;
    };
    window.press(&desk, CTRL, KEY_H);
    wait_until("History to say that it is off", || {
        window.shows("History is off.")
    });
    assert!(window.try_element("hist-turn-on").is_some());
    assert!(
        !app.data_dir().join("history").exists(),
        "a history folder while off"
    );
}

#[test]
#[ignore = "uses the real desktop"]
fn ph02_records_with_the_window_closed() {
    let Some(desk) = Desk::acquire("PH-02") else {
        return;
    };
    let Some((app, page, window)) = open("PH-02", &desk) else {
        return;
    };
    window.press(&desk, CTRL, KEY_H);
    window.click(&desk, "hist-turn-on");
    wait_saved(&app, "performance", "record_history", "true");

    let exe = std::env::current_exe().expect("this test");
    let name = exe
        .file_name()
        .expect("a name")
        .to_string_lossy()
        .into_owned();
    let busy = Busy::start();
    window.press(&desk, CTRL, KEY_W);
    wait_closed(&app);
    let_record(RECORDING);
    drop(busy);
    wait_until("a written batch", || recorded(app.data_dir()) > 0);

    page.activate(&desk);
    press_hotkey(&desk, &page);
    let window = wait_open(&app);
    window.press(&desk, CTRL, KEY_H);
    // a click pins; unpinned again, Left starts at the newest and steps back
    wait_for("the charts", || window.try_element("hist-charts"));
    window.click(&desk, "hist-charts");
    window.press(&desk, Modifiers::NONE, VK_ESCAPE);
    let found = (0..60).any(|_| {
        window.press(&desk, Modifiers::NONE, VK_LEFT);
        window.shows(&name)
    });
    assert!(found, "the busy process of this test is not listed");

    page.activate(&desk);
    go_to(&desk, &page, "nav-performance", "open-performance");
    page.click(&desk, "switch-performance");
    wait_saved(&app, "performance", "enabled", "false");
    wait_closed(&app);
    // the last write is made while the module stops
    let size = recorded(app.data_dir());
    let_record(RECORDING);
    assert_eq!(
        recorded(app.data_dir()),
        size,
        "still recording with the module off"
    );
}

#[test]
#[ignore = "uses the real desktop"]
fn ph03_clear_asks_first() {
    let Some(desk) = Desk::acquire("PH-03") else {
        return;
    };
    let Some((app, _page, window)) = open("PH-03", &desk) else {
        return;
    };
    window.press(&desk, CTRL, KEY_H);
    window.click(&desk, "hist-turn-on");
    wait_saved(&app, "performance", "record_history", "true");
    // the view reads again with every batch; the first is about a minute away
    let_record(RECORDING);
    wait_until("a written batch", || recorded(app.data_dir()) > 0);
    wait_for("Clear history", || window.try_element("hist-clear"));

    window.click(&desk, "hist-clear");
    wait_until("the question", || {
        window.try_element("dlg-cancel").is_some()
    });
    window.click(&desk, "dlg-cancel");
    wait_until("the question to go", || {
        window.try_element("dlg-cancel").is_none()
    });
    let kept = recorded(app.data_dir());
    assert!(kept > 0, "Cancel removed the history");

    window.click(&desk, "hist-clear");
    window.click(&desk, "dlg-confirm");
    wait_until("the message", || window.shows("History cleared"));
    // recording goes on into a new file, which starts no sooner than the next batch
    assert!(recorded(app.data_dir()) < kept);
}
