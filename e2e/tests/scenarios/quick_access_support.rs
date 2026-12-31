//! What the Quick Access popup scenarios share. Every layout pins test files or this test
//! binary only; no scenario starts an app of the user.

use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use e2e::{App, Desk, TIMEOUT, Window, hold_hotkey, wait_until, window_report, windows_titled};
use tt_win::focus::Target;
use tt_win::input::Modifiers;
use tt_win::test_support::{EditKind, TestWindow, WindowOptions, chord};

use crate::common::{CHORD, SETTINGS, f_key};

const OPEN_KEY: u16 = 12;
pub const FILE: &str = "quick-access.toml";

/// Settings with the test hotkey; `None` after a skip when somebody else holds it.
pub fn settings(desk: &Desk, extra: &str) -> Option<String> {
    if hold_hotkey(CHORD, f_key(OPEN_KEY)).is_none() {
        desk.skip("the test hotkey is taken");
        return None;
    }
    Some(format!(
        "{SETTINGS}\n[quick_access]\nopen_hotkey = \"Ctrl+Alt+Shift+F{OPEN_KEY}\"\n\
         [window_switcher]\nopen_hotkey = \"\"\n{extra}"
    ))
}

/// The export the app reads in place of this PC's Start pins. A file that is not there stands
/// for a Start with nothing pinned, so no scenario sees the user's apps.
pub fn fake_start(file: &Path) -> Vec<(&'static str, String)> {
    vec![("TINYTOYS_FAKE_START", file.display().to_string())]
}

/// The app with `layout` as its saved Quick Access layout.
pub fn launch(desk: &Desk, settings: &str, layout: &str) -> App {
    let nothing = fake_start(Path::new("no-start-export"));
    App::launch_with(desk.id, settings, nothing, |data| {
        fs::write(data.join(FILE), layout).expect("layout");
    })
}

/// One group of pinned items, each given as the lines of its table.
pub fn layout(items: &[String]) -> String {
    let mut text = "version = 1\n\n[[group]]\nname = \"Pinned\"\n".to_owned();
    for item in items {
        text += &format!("[[group.item]]\n{item}\n");
    }
    text
}

pub fn file_item(name: &str, path: &Path) -> String {
    format!(
        "type = \"file\"\nname = \"{name}\"\npath = '{}'",
        path.display()
    )
}

/// A window of another process that the focus starts in and has to come back to.
pub fn front() -> (TestWindow, Target) {
    let window = TestWindow::open(EditKind::Edit, WindowOptions::default()).expect("test window");
    let target = window.target().expect("target");
    wait_until("the test window in front", || window.focus());
    (window, target)
}

#[track_caller]
pub fn hotkey(desk: &Desk, from: &Target) {
    chord(&desk.session, from, CHORD, f_key(OPEN_KEY)).expect("hotkey");
}

pub fn popup(app: &App) -> Option<Window> {
    windows_titled(app.pid(), "Quick Access").pop()
}

/// The popup as UI Automation lists it. A failure says how long listing took and what Win32,
/// which cannot stall on another program's window, sees of the app's windows.
#[track_caller]
fn wait_listed(app: &App) -> Window {
    let start = Instant::now();
    let mut slowest = Duration::ZERO;
    loop {
        let asked = Instant::now();
        let found = popup(app);
        slowest = slowest.max(asked.elapsed());
        if let Some(window) = found {
            return window;
        }
        assert!(
            start.elapsed() < TIMEOUT,
            "timed out waiting for the popup after {:?}, the slowest listing took {slowest:?}; \
             the app's windows: {:#?}",
            start.elapsed(),
            window_report(app.pid())
        );
        thread::sleep(Duration::from_millis(50));
    }
}

/// The popup, once it has the keyboard.
#[track_caller]
pub fn wait_popup(app: &App) -> Window {
    let window = wait_listed(app);
    wait_until("the popup in front", || window.target().is_foreground());
    window.element("qa-filter");
    window
}

#[track_caller]
pub fn wait_closed(app: &App) {
    wait_until("the popup closed", || popup(app).is_none());
}

#[track_caller]
pub fn open(desk: &Desk, app: &App, from: &Target) -> Window {
    wait_until("the other window in front", || {
        from.activate() || from.is_foreground()
    });
    hotkey(desk, from);
    wait_popup(app)
}

/// Whether an item's accessible name holds `part`. The names are never printed.
pub fn has_item(window: &Window, part: &str) -> bool {
    window
        .elements_with_prefix("qa-item-")
        .iter()
        .any(|item| item.name().contains(part))
}

pub const NONE: Modifiers = Modifiers::NONE;
