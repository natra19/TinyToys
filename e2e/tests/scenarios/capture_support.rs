//! What the Screen Capture scenarios share: the hotkey, the overlay windows, the test window
//! and what the clipboard and the file hold.
//!
//! The tool is registered only while the app's switch for unfinished tools is on; these
//! scenarios need such a build.

use e2e::{App, Desk, TIMEOUT, Window, has_window, wait_until, windows_of};
use tt_win::focus::Target;
use tt_win::input::{Modifiers, wait_modifiers_released};
use tt_win::test_support::{chord, click, hold_button, move_mouse};
use tt_win::window_style::{Point, cursor_position};

use crate::color_picker_support::Scene;
use crate::common::{CHORD, SETTINGS, f_key};

pub const CAPTURE_KEY: u16 = f_key(10);
pub const OVERLAY_CLASS: &str = "TinyToys_CaptureOverlay";

pub fn launch(scenario: &'static str) -> App {
    launch_with(scenario, "")
}

/// [`launch`] with more lines in the tool's table.
pub fn launch_with(scenario: &'static str, lines: &str) -> App {
    let settings = format!(
        "{SETTINGS}\n[screen_capture]\ncapture_hotkey = \"Ctrl+Alt+Shift+F10\"\nuse_windows_keys = false\n{lines}"
    );
    App::launch(scenario, &settings)
}

pub fn overlays(app: &App) -> Vec<isize> {
    let pid = app.pid();
    let mut found = Vec::new();
    let _ = winsafe::EnumWindows(|window| {
        if window.GetWindowThreadProcessId().1 == pid
            && window.IsWindowVisible()
            && window.GetClassName().unwrap_or_default() == OVERLAY_CLASS
        {
            found.push(window.ptr() as isize);
        }
        true
    });
    found
}

/// The overlay with the keyboard.
#[track_caller]
pub fn wait_overlay(app: &App) -> Target {
    wait_until("an overlay in front", || {
        Target::foreground().is_some_and(|front| overlays(app).contains(&front.id()))
    });
    Target::foreground().expect("a foreground window")
}

/// The capture hotkey with the test window in front.
///
/// It returns once the toolbar is up. The overlay is in front a little before it has finished
/// taking the keyboard, and a test that switches away in between is overruled by that.
#[track_caller]
pub fn start(desk: &Desk, app: &App, scene: &Scene) -> Target {
    scene.front(desk);
    wait_modifiers_released(TIMEOUT).expect("modifiers");
    chord(&desk.session, &scene.target(), CHORD, CAPTURE_KEY).expect("hotkey");
    wait_overlay(app);
    chrome_with(app, "cap-mode-region");
    wait_overlay(app)
}

#[track_caller]
pub fn key(desk: &Desk, app: &App, modifiers: Modifiers, virtual_key: u16) {
    wait_modifiers_released(TIMEOUT).expect("modifiers");
    let overlay = wait_overlay(app);
    chord(&desk.session, &overlay, modifiers, virtual_key).expect("key");
}

#[track_caller]
pub fn point_at(desk: &Desk, at: Point) {
    move_mouse(&desk.session, at).expect("mouse");
    wait_until("the pointer to arrive", || {
        cursor_position().is_ok_and(|now| now == at)
    });
}

#[track_caller]
pub fn click_overlay(desk: &Desk, app: &App, at: Point) {
    wait_overlay(app);
    point_at(desk, at);
    click(&desk.session, &overlay_at(app, at), at).expect("click");
}

/// The overlay of the monitor holding `at`: with several monitors it need not be the one with
/// the keyboard, which is where the pointer was when the capture started.
#[track_caller]
pub fn overlay_at(app: &App, at: Point) -> Target {
    let under = winsafe::HWND::WindowFromPoint(winsafe::POINT::with(at.x, at.y))
        .map(|window| window.ptr() as isize);
    match under.filter(|window| overlays(app).contains(window)) {
        Some(window) => Target::from_window(window).expect("the overlay"),
        None => panic!("no overlay at that point\n{}", windows_report(app, at)),
    }
}

/// Drags on the overlay; both ends are inside the selection.
#[track_caller]
pub fn drag(desk: &Desk, app: &App, from: Point, to: Point) {
    wait_overlay(app);
    point_at(desk, from);
    let overlay = overlay_at(app, from);
    let held = hold_button(&desk.session, &overlay, from)
        .unwrap_or_else(|error| panic!("button: {error}\n{}", windows_report(app, from)));
    point_at(desk, to);
    drop(held);
}

/// The window at `at`, the one in front and every visible window of the app: class, title,
/// process and place. Only the test's and the app's own titles are written out.
pub fn windows_report(app: &App, at: Point) -> String {
    let describe = |window: &winsafe::HWND| {
        let pid = window.GetWindowThreadProcessId().1;
        let ours = pid == app.pid() || pid == std::process::id();
        let title = if ours {
            window.GetWindowText().unwrap_or_default()
        } else {
            "(not ours)".to_owned()
        };
        let place = window.GetWindowRect().map_or_else(
            |_| "?".to_owned(),
            |r| format!("{},{} to {},{}", r.left, r.top, r.right, r.bottom),
        );
        format!(
            "{:?} class {} title {title:?} process {pid}{} at {place} style {:08x}",
            window.ptr(),
            window.GetClassName().unwrap_or_default(),
            if pid == app.pid() { " (the app)" } else { "" },
            window.GetWindowLongPtr(winsafe::co::GWLP::EXSTYLE),
        )
    };
    let under = winsafe::HWND::WindowFromPoint(winsafe::POINT::with(at.x, at.y))
        .and_then(|window| window.GetAncestor(winsafe::co::GA::ROOT));
    let mut report = format!(
        "under {},{}: {}\nin front: {}\nthe app's visible windows, top first:\n",
        at.x,
        at.y,
        under.as_ref().map_or("nothing".to_owned(), describe),
        winsafe::HWND::GetForegroundWindow()
            .as_ref()
            .map_or("nothing".to_owned(), describe),
    );
    let _ = winsafe::EnumWindows(|window| {
        if window.GetWindowThreadProcessId().1 == app.pid() && window.IsWindowVisible() {
            report += &format!("  {}\n", describe(&window));
        }
        true
    });
    report
}

#[track_caller]
pub fn wait_gone(app: &App) {
    let gone = || {
        overlays(app).is_empty()
            // the chrome and the frame of a scrolling capture
            && !has_window(app.pid(), "TinyToys screen capture")
    };
    let asked = std::time::Instant::now();
    while !gone() {
        assert!(
            asked.elapsed() < TIMEOUT,
            "still an overlay or chrome\n{}",
            windows_report(app, Point { x: 100, y: 100 })
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// A window of the chrome holding the element.
#[track_caller]
pub fn chrome_with(app: &App, id: &str) -> Window {
    wait_until(&format!("a capture window with {id}"), || {
        windows_of(app.pid())
            .iter()
            .any(|w| w.try_element(id).is_some())
    });
    windows_of(app.pid())
        .into_iter()
        .find(|w| w.try_element(id).is_some())
        .expect("just seen")
}

/// SC-17: nothing a scenario typed, showed or saved is in the log: no marker text, no title
/// of a test window and no name of a file it made.
#[track_caller]
pub fn assert_log_private(app: &App) {
    // the title of the test windows, the QR code and the typed text
    let mut private = vec![
        "tt-canvas".to_owned(),
        "tt-script-window".to_owned(),
        "example.org".to_owned(),
        "Vi\u{1ec7}t".to_owned(),
    ];
    for folder in ["Pictures", "recordings", "Videos"] {
        let entries = std::fs::read_dir(app.data_dir().join(folder));
        private.extend(entries.into_iter().flatten().filter_map(|entry| {
            let path = entry.ok()?.path();
            Some(path.file_stem()?.to_str()?.to_owned())
        }));
    }
    let log = app.log();
    for text in private {
        assert!(!log.contains(&text), "SC-17: the log holds {text:?}");
    }
}

/// Width, height and the BGR pixels of a `CF_DIB` block of 32 bits, top row first.
pub fn dib_pixels(dib: &[u8]) -> (u32, u32, Vec<(u8, u8, u8)>) {
    let word = |at: usize| u32::from_le_bytes(dib[at..at + 4].try_into().expect("four bytes"));
    let (header, width, height) = (word(0) as usize, word(4), word(8));
    let stride = width as usize * 4;
    let pixels = dib[header..header + stride * height as usize]
        .chunks_exact(stride)
        .rev()
        .flat_map(|row| row.as_chunks::<4>().0)
        .map(|p| (p[2], p[1], p[0]))
        .collect();
    (width, height, pixels)
}
