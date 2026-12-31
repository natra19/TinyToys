//! What the Window switcher scenarios share.
//!
//! The switcher lists the user's own windows. Nothing here dumps it or reads the name of an
//! item other than the selected one, no name is ever printed, and Enter or a release happens
//! only after the selection or the filter is known to hold test windows only.

use std::time::Duration;

use e2e::{App, Desk, Window, hold_hotkey, wait_for, wait_until, windows_of};
use tt_win::focus::Target;
use tt_win::input::{Modifiers, wait_modifiers_released};
use tt_win::pins::probe::set_title;
use tt_win::test_support::{EditKind, HeldKeys, TestWindow, WindowOptions, chord};
use tt_win::windows_list::test_windows::{on_screen, tap};

use crate::common::{SETTINGS, VK_ESCAPE, f_key, wait_name};

pub const OPEN_KEY: u16 = 10;
/// The test hotkey's modifiers: no Win, and no Shift, which means "back".
pub const MODS: Modifiers = Modifiers {
    ctrl: true,
    alt: true,
    shift: false,
    win: false,
};
const WITH_SHIFT: Modifiers = Modifiers {
    ctrl: true,
    alt: true,
    shift: true,
    win: false,
};

/// Text that no window of the user holds, lower case so that a query may repeat it.
pub fn marker(id: &str) -> String {
    format!("ttws{}x{id}", std::process::id())
}

/// `None` after a skip when somebody else holds the test hotkey.
pub fn launch(desk: &Desk) -> Option<App> {
    let free = [MODS, WITH_SHIFT]
        .iter()
        .all(|mods| hold_hotkey(*mods, f_key(OPEN_KEY)).is_some());
    if !free {
        desk.skip("the test hotkey is taken");
        return None;
    }
    let settings = format!(
        "{SETTINGS}\n[quick_access]\nopen_hotkey = \"\"\n\
         [window_switcher]\nopen_hotkey = \"Ctrl+Alt+F{OPEN_KEY}\"\n"
    );
    Some(App::launch(desk.id, &settings).without_screenshots())
}

/// A test window of its own process with a marker title.
pub struct Marked {
    pub window: TestWindow,
    pub handle: isize,
    pub title: String,
}

impl Marked {
    pub fn open(title: String) -> Self {
        let window =
            TestWindow::open(EditKind::Edit, WindowOptions::default()).expect("test window");
        let handle = window.target().expect("target").id();
        set_title(handle, &title);
        Self {
            window,
            handle,
            title,
        }
    }

    pub fn target(&self) -> Target {
        self.window.target().expect("target")
    }

    #[track_caller]
    pub fn focus(&self) {
        wait_until("the test window in front", || self.window.focus());
    }
}

#[track_caller]
pub fn wait_front(window: &Marked) {
    let target = window.target();
    wait_until("the expected window in front", || target.is_foreground());
}

/// How an item of a test window is named: the app is this test binary.
pub fn item_name(title: &str) -> String {
    let exe = std::env::current_exe().expect("test executable");
    let app = exe.file_stem().expect("file name").to_string_lossy();
    format!("{title}, {app}")
}

pub fn switcher(pid: u32) -> Option<Window> {
    windows_of(pid)
        .into_iter()
        .find(|window| window.title() == "Quick Switch")
}

#[track_caller]
pub fn wait_closed(pid: u32) {
    wait_until("the switcher to close", || switcher(pid).is_none());
}

pub fn items(window: &Window) -> usize {
    window.elements_with_prefix("sw-item-").len()
}

/// Waits until the selected item is the test window with this title.
#[track_caller]
pub fn assert_selected(window: &Window, title: &str) {
    let expected = item_name(title);
    wait_until("the test window to be selected", || {
        window
            .elements_with_prefix("sw-item-")
            .into_iter()
            .find(|item| item.selected() == Some(true))
            .is_some_and(|item| item.name().starts_with(&expected))
    });
}

/// The modifiers held down. If the test fails meanwhile, the app is ended before they are
/// released, so that the release cannot switch to a window of the user.
pub struct Hold<'a> {
    app: &'a mut App,
    _keys: HeldKeys,
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        // runs before the field that releases the keys is dropped
        if std::thread::panicking() {
            self.app.kill();
        }
    }
}

/// Holds the modifiers, taps the key with `from` in front and waits for the painted switcher.
#[track_caller]
pub fn hold_open<'a>(desk: &Desk, app: &'a mut App, from: &Marked) -> (Hold<'a>, Window) {
    from.focus();
    wait_modifiers_released(Duration::from_secs(5)).expect("no modifier down");
    let pid = app.pid();
    let target = from.target();
    let keys = HeldKeys::press(&desk.session, &target, MODS).expect("hold");
    let hold = Hold { app, _keys: keys };
    tap(&desk.session, &target, false, f_key(OPEN_KEY)).expect("hotkey");
    let window = wait_for("the switcher", || switcher(pid));
    let handle = window.handle();
    wait_until("the switcher painted and in front", || {
        on_screen(handle) && window.target().is_foreground()
    });
    (hold, window)
}

/// The switcher in search mode with the modifiers up again.
#[track_caller]
pub fn open_search(desk: &Desk, app: &mut App, from: &Marked) -> Window {
    let (hold, window) = hold_open(desk, app, from);
    let search = window.element("sw-search");
    window.click_element(desk, &search, "the search field");
    wait_name(&window, "sw-hint", "Enter to switch");
    drop(hold);
    wait_modifiers_released(Duration::from_secs(5)).expect("released");
    window
}

/// Types a query and waits until exactly `count` items are left.
#[track_caller]
pub fn search(desk: &Desk, window: &Window, query: &str, count: usize) {
    window.type_text(desk, query);
    wait_until("the filtered list", || items(window) == count);
}

#[track_caller]
pub fn cancel(desk: &Desk, window: &Window, pid: u32) {
    window.press(desk, Modifiers::NONE, VK_ESCAPE);
    wait_closed(pid);
}

/// The hotkey tapped and released at once, with `from` in front.
#[track_caller]
pub fn quick_tap(desk: &Desk, from: &Marked) {
    wait_modifiers_released(Duration::from_secs(5)).expect("no modifier down");
    chord(&desk.session, &from.target(), MODS, f_key(OPEN_KEY)).expect("hotkey");
}
