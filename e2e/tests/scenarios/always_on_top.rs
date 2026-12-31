//! What the Always On Top scenarios share (settings, test windows, borders, the hotkey), and
//! AOT-01 to AOT-03.

use std::time::{Duration, Instant};

use e2e::{App, Desk, TIMEOUT, Window, wait_until};
use tt_win::input::wait_modifiers_released;
use tt_win::pins::probe;
use tt_win::test_support::{EditKind, TestWindow, WindowOptions, chord, click};
use tt_win::window_style::{Point, Rect, move_window};

use crate::advanced_copy::{front, let_pass, wait_notice};
use crate::common::{CHORD, f_key, go_to};

pub const TOGGLE: u16 = 5;
const BORDER_CLASS: &str = "TinyToys_PinBorder";
/// The default thickness, in logical pixels.
const THICKNESS: u32 = 2;

/// The pin hotkey without Win, no sound, the other tools off.
pub fn settings(excluded: &[String], theme: &str) -> String {
    let excluded: Vec<String> = excluded.iter().map(|name| format!("'{name}'")).collect();
    let mut text = format!(
        "[general]\ntheme = \"{theme}\"\nplay_sounds = false\n\
         [always_on_top]\ntoggle_hotkey = \"Ctrl+Alt+Shift+F{TOGGLE}\"\nplay_sound = false\n\
         excluded_apps = [{}]\n",
        excluded.join(", ")
    );
    for tool in ["advanced_copy", "desk_notes", "color_picker", "awake"] {
        text.push_str(&format!("[{tool}]\nenabled = false\n"));
    }
    text
}

/// The program of the test windows: this test binary.
pub fn test_exe() -> String {
    let exe = std::env::current_exe().expect("test executable");
    let name = exe.file_name().expect("file name");
    name.to_string_lossy().into_owned()
}

/// A test window of our own, placed at `at`.
pub struct Target {
    pub window: TestWindow,
    pub handle: isize,
    pub title: String,
}

impl Target {
    pub fn open(at: (i32, i32)) -> Self {
        Self::with(at, WindowOptions::default())
    }

    pub fn with(at: (i32, i32), options: WindowOptions) -> Self {
        let window = TestWindow::open(EditKind::Edit, options).expect("test window");
        let target = window.target().expect("target");
        let handle = target.id();
        let title = format!("tt-test-{}", target.pid());
        place(handle, at.0, at.1, 640, 360);
        Self {
            window,
            handle,
            title,
        }
    }

    /// On top and marked as ours.
    pub fn is_pinned(&self) -> bool {
        probe::topmost(self.handle) && probe::marked(self.handle)
    }

    /// Neither on top nor marked.
    pub fn is_free(&self) -> bool {
        !probe::topmost(self.handle) && !probe::marked(self.handle)
    }
}

pub fn place(window: isize, x: i32, y: i32, width: i32, height: i32) {
    let rect = Rect {
        x,
        y,
        width,
        height,
    };
    move_window(window, rect).expect("move");
}

/// The hotkey with this test window in front.
#[track_caller]
pub fn hotkey(desk: &Desk, target: &Target) {
    front(&target.window);
    wait_modifiers_released(TIMEOUT).expect("modifiers");
    let window = target.window.target().expect("target");
    assert!(window.is_foreground(), "the test window is not in front");
    chord(&desk.session, &window, CHORD, f_key(TOGGLE)).expect("hotkey");
}

#[track_caller]
pub fn pin(desk: &Desk, app: &App, target: &Target) {
    hotkey(desk, target);
    wait_until("the window to be pinned", || {
        target.is_pinned() && border_of(app, target.handle).is_some()
    });
}

/// The app's border windows, shown or not.
pub fn borders(app: &App) -> Vec<isize> {
    let mut found = Vec::new();
    let _ = winsafe::EnumWindows(|window| {
        if window.GetWindowThreadProcessId().1 == app.pid()
            && window.GetClassName().is_ok_and(|c| c == BORDER_CLASS)
        {
            found.push(window.ptr() as isize);
        }
        true
    });
    found
}

fn thickness(window: isize) -> i32 {
    ((THICKNESS * probe::dpi(window) + 48) / 96) as i32
}

/// Where the border of a window belongs: outside its frame, on the edge when maximised.
fn expected(window: isize, maximised: bool) -> Rect {
    let frame = probe::frame(window);
    let by = if maximised { 0 } else { thickness(window) };
    Rect {
        x: frame.x - by,
        y: frame.y - by,
        width: frame.width + 2 * by,
        height: frame.height + 2 * by,
    }
}

fn border_at(app: &App, window: isize, maximised: bool) -> Option<isize> {
    let wanted = expected(window, maximised);
    borders(app)
        .into_iter()
        .find(|&border| probe::visible(border) && probe::rect(border) == wanted)
}

pub fn border_of(app: &App, window: isize) -> Option<isize> {
    border_at(app, window, false)
}

/// Waits for a hollow border in the right place, just above its window.
#[track_caller]
fn wait_border(app: &App, window: isize, maximised: bool) -> isize {
    let start = Instant::now();
    loop {
        if let Some(border) = border_at(app, window, maximised)
            && probe::is_above(border, window)
        {
            let (bounds, middle) = probe::region(border);
            let size = probe::rect(border);
            assert!(!middle, "the border covers the window");
            assert_eq!((bounds.width, bounds.height), (size.width, size.height));
            return border;
        }
        assert!(
            start.elapsed() < TIMEOUT,
            "no border at {:?}; borders: {:?}",
            expected(window, maximised),
            borders(app)
                .iter()
                .map(|&b| (probe::rect(b), probe::visible(b)))
                .collect::<Vec<_>>()
        );
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[track_caller]
pub fn wait_free(app: &App, targets: &[&Target]) {
    wait_until("no window on top and no border", || {
        targets.iter().all(|t| t.is_free()) && borders(app).is_empty()
    });
}

/// The settings window on the Always On Top page, large enough to show all of it.
pub fn page(desk: &Desk, app: &App) -> Window {
    let window = app.open_settings();
    probe::maximise(window.handle());
    window.activate(desk);
    go_to(desk, &window, "nav-always-on-top", "pinned-list");
    window
}

/// How many rows with an Unpin button the page lists.
pub fn rows(window: &Window) -> usize {
    (0..5)
        .filter(|at| window.try_element(&format!("unpin-{at}")).is_some())
        .count()
}

#[test]
#[ignore = "uses the real desktop"]
fn aot01_the_hotkey_pins_and_unpins() {
    let Some(desk) = Desk::acquire("AOT-01") else {
        return;
    };
    // at the same place, so that the stacking order decides which one is seen
    let first = Target::open((200, 200));
    let second = Target::open((200, 200));
    let app = App::launch("AOT-01", &settings(&[], "light"));

    pin(&desk, &app, &first);
    wait_notice(&app, &format!("Pinned: {}", first.title));
    assert_eq!(borders(&app).len(), 1);
    front(&second.window);
    let_pass(Duration::from_millis(500));
    assert!(first.is_pinned() && second.is_free());
    assert!(
        probe::is_above(first.handle, second.handle),
        "the pinned window is covered by the focused one"
    );
    wait_border(&app, first.handle, false);

    hotkey(&desk, &first);
    wait_free(&app, &[&first, &second]);
    front(&second.window);
    wait_until("the other window on top", || {
        probe::is_above(second.handle, first.handle)
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn aot02_the_border_follows_and_passes_clicks() {
    let Some(desk) = Desk::acquire("AOT-02") else {
        return;
    };
    let below = Target::open((150, 120));
    place(below.handle, 150, 120, 900, 620);
    let pinned = Target::open((300, 300));
    let app = App::launch("AOT-02", &settings(&[], "light"));
    front(&below.window);
    pin(&desk, &app, &pinned);
    wait_border(&app, pinned.handle, false);

    place(pinned.handle, 520, 360, 640, 360);
    wait_border(&app, pinned.handle, false);
    place(pinned.handle, 520, 360, 480, 300);
    wait_border(&app, pinned.handle, false);
    probe::maximise(pinned.handle);
    wait_until("the window to be maximised", || {
        probe::frame(pinned.handle).width > 900
    });
    wait_border(&app, pinned.handle, true);
    probe::restore(pinned.handle);
    wait_until("the window to be restored", || {
        probe::frame(pinned.handle).width < 600
    });
    wait_border(&app, pinned.handle, false);
    place(pinned.handle, 300, 300, 640, 360);
    let border = wait_border(&app, pinned.handle, false);

    // the top edge lies over the window below
    front(&pinned.window);
    let area = probe::rect(border);
    let edge = Point {
        x: area.x + area.width / 2,
        y: area.y + thickness(pinned.handle) / 2,
    };
    assert_eq!(
        probe::window_at(edge),
        below.handle,
        "the border takes the click"
    );
    let under = below.window.target().expect("target");
    click(&desk.session, &under, edge).expect("click on the border");
    wait_until("the window below to get the click", || {
        under.is_foreground()
    });
    assert!(pinned.is_pinned());
}

#[test]
#[ignore = "uses the real desktop"]
fn aot03_minimise_restore_hide_and_close() {
    let Some(desk) = Desk::acquire("AOT-03") else {
        return;
    };
    let hidden = Target::open((150, 150));
    let closed = Target::open((850, 150));
    let app = App::launch("AOT-03", &settings(&[], "light"));
    let window = page(&desk, &app);
    pin(&desk, &app, &hidden);
    pin(&desk, &app, &closed);
    wait_until("two rows", || rows(&window) == 2);

    probe::minimise(closed.handle);
    wait_until("one border shown", || {
        borders(&app).iter().filter(|&&b| probe::visible(b)).count() == 1
    });
    assert!(closed.is_pinned(), "minimising unpinned the window");
    assert_eq!(rows(&window), 2);
    probe::restore(closed.handle);
    wait_border(&app, closed.handle, false);

    probe::hide(hidden.handle);
    wait_until("the hidden window to be unpinned", || {
        hidden.is_free() && borders(&app).len() == 1 && rows(&window) == 1
    });
    probe::reveal(hidden.handle);
    let_pass(Duration::from_millis(500));
    assert!(hidden.is_free(), "a window shown again was pinned again");

    probe::close(closed.handle);
    wait_until("the closed window to leave the list", || {
        !probe::exists(closed.handle) && borders(&app).is_empty() && rows(&window) == 0
    });
}
