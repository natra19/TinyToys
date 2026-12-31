//! The test window of known colours and what the color picker scenarios look at.

use std::fs;

use e2e::{App, Desk, TIMEOUT, Window, wait_until, window_report, windows_of, windows_titled};
use tt_win::focus::Target;
use tt_win::input::{Modifiers, held_modifiers, wait_modifiers_released};
use tt_win::monitors::displays;
use tt_win::pins::probe::maximise;
use tt_win::screen_pick::probe::{Canvas, Patch, wheel};
use tt_win::test_support::{ClipboardGuard, chord, move_mouse, window_at};
use tt_win::window_style::{Point, Rect, cursor_position, window_rect};

use crate::advanced_copy::wait_notice;
use crate::common::{CHORD, f_key, go_to, wait_saved};

/// The pick hotkey of `common::SETTINGS`.
pub const PICK: u16 = f_key(6);

/// Unusual colours, so that no entry of the user's history can match a code.
pub const A: &str = "#3B7A19";
pub const B: &str = "#C1572E";
pub const C: &str = "#5D2F8B";
pub const D: &str = "#1F7A8C";
/// The one pixel wide stripe the zoom is measured on.
pub const STRIPE: (u8, u8, u8) = (224, 179, 28);

const OVERLAY_CLASS: &str = "TinyToys_ScreenPick";
const NOTICE_TITLE: &str = "TinyToys notice";
const LOUPE_TITLE: &str = "TinyToys color picker";
const WIDTH: i32 = 400;
const HEIGHT: i32 = 300;

fn patch(x: i32, y: i32, width: i32, height: i32, color: (u8, u8, u8)) -> Patch {
    (
        Rect {
            x,
            y,
            width,
            height,
        },
        color,
    )
}

/// `A` on the left, `B` from x 200 to 210, `C` from 210. On the left `D` from y 150 and `C`
/// from y 160. The stripe is at x 102.
fn patches() -> Vec<Patch> {
    let (a, b, c, d) = ((59, 122, 25), (193, 87, 46), (93, 47, 139), (31, 122, 140));
    vec![
        patch(0, 0, 200, 150, a),
        patch(0, 150, 200, 10, d),
        patch(0, 160, 200, HEIGHT - 160, c),
        patch(200, 0, 10, HEIGHT, b),
        patch(210, 0, WIDTH - 210, HEIGHT, c),
        patch(102, 40, 1, 100, STRIPE),
    ]
}

pub struct Scene {
    pub canvas: Canvas,
    pub area: Rect,
}

impl Scene {
    /// Bottom left of the primary monitor: notices come up bottom right, and the controls of a
    /// maximised settings window that the tests click are higher or further right.
    pub fn open() -> Self {
        let primary = displays().expect("monitors");
        let work = primary
            .iter()
            .find(|d| d.primary)
            .expect("a primary monitor")
            .monitor
            .work;
        let area = Rect {
            x: work.x + 20,
            y: work.y + work.height - HEIGHT - 20,
            width: WIDTH,
            height: HEIGHT,
        };
        let canvas = Canvas::open(area, &patches()).expect("test window");
        Self { canvas, area }
    }

    pub fn at(&self, x: i32, y: i32) -> Point {
        Point {
            x: self.area.x + x,
            y: self.area.y + y,
        }
    }

    pub fn target(&self) -> Target {
        Target::from_window(self.canvas.id()).expect("test window")
    }

    #[track_caller]
    pub fn front(&self, desk: &Desk) {
        let target = self.target();
        wait_until("the test window in front", || {
            if target.activate() {
                return true;
            }
            if let Ok(here) = cursor_position() {
                let _ = move_mouse(&desk.session, here);
            }
            target.activate()
        });
    }

    #[track_caller]
    pub fn wait_front(&self) {
        wait_until("the focus back in the test window", || {
            self.target().is_foreground()
        });
    }

    /// The pick hotkey with the test window in front; returns the overlay with the keyboard.
    #[track_caller]
    pub fn pick(&self, desk: &Desk, app: &App) -> Target {
        wait_no_notice(app);
        self.front(desk);
        let middle = self.at(self.area.width / 2, self.area.height / 2);
        for at in [self.at(50, 100), middle] {
            assert_eq!(
                window_at(at),
                self.canvas.id(),
                "a window that stays on top covers the test window at the bottom left"
            );
        }
        wait_modifiers_released(TIMEOUT).expect("modifiers");
        chord(&desk.session, &self.target(), CHORD, PICK).expect("hotkey");
        wait_picking(app)
    }
}

fn app_windows(app: &App, matches: impl Fn(&str, &str) -> bool) -> Vec<isize> {
    let pid = app.pid();
    let mut found = Vec::new();
    let _ = winsafe::EnumWindows(|window| {
        if window.GetWindowThreadProcessId().1 == pid && window.IsWindowVisible() {
            let class = window.GetClassName().unwrap_or_default();
            let title = window.GetWindowText().unwrap_or_default();
            if matches(&class, &title) {
                found.push(window.ptr() as isize);
            }
        }
        true
    });
    found
}

pub fn overlays(app: &App) -> Vec<isize> {
    app_windows(app, |class, _| class == OVERLAY_CLASS)
}

pub fn loupe(app: &App) -> Option<isize> {
    app_windows(app, |_, title| title == LOUPE_TITLE)
        .first()
        .copied()
}

/// The overlay that has the keyboard now; panics if something else is in front.
#[track_caller]
pub fn in_front(app: &App) -> Target {
    let front = Target::foreground().expect("a foreground window");
    assert!(
        overlays(app).contains(&front.id()),
        "no overlay is in front"
    );
    front
}

/// Waits until the overlays have the keyboard and the magnifier shows.
#[track_caller]
pub fn wait_picking(app: &App) -> Target {
    let start = std::time::Instant::now();
    loop {
        let front = Target::foreground().map(|t| t.id());
        let shown = overlays(app);
        if front.is_some_and(|id| shown.contains(&id)) && loupe(app).is_some() {
            break;
        }
        assert!(
            start.elapsed() < TIMEOUT,
            "no overlay in front with its magnifier: overlays {shown:?}, magnifier {:?}, \
             in front {front:?}, windows {:?}",
            loupe(app),
            window_report(app.pid())
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    in_front(app)
}

#[track_caller]
pub fn wait_gone(app: &App) {
    wait_until("no overlay and no magnifier", || {
        overlays(app).is_empty() && loupe(app).is_none()
    });
}

/// Moves the pointer while an overlay has the keyboard.
#[track_caller]
pub fn hover(desk: &Desk, app: &App, at: Point) {
    in_front(app);
    move_mouse(&desk.session, at).expect("mouse");
    wait_until("the pointer to arrive", || {
        cursor_position().is_ok_and(|now| now == at)
    });
}

/// The code the magnifier shows.
pub fn code(app: &App) -> Option<String> {
    let window = windows_titled(app.pid(), LOUPE_TITLE).pop()?;
    // a text element: UI Automation gives the code as its name, not as a value
    Some(window.try_element("loupe-code")?.name())
}

#[track_caller]
pub fn wait_code(app: &App, expected: &str) {
    let start = std::time::Instant::now();
    loop {
        let said = code(app);
        if said.as_deref() == Some(expected) {
            return;
        }
        assert!(
            start.elapsed() < TIMEOUT,
            "the magnifier says {said:?}, not {expected}"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[track_caller]
pub fn key(desk: &Desk, app: &App, modifiers: Modifiers, virtual_key: u16) {
    wait_modifiers_released(TIMEOUT).expect("modifiers");
    let overlay = in_front(app);
    chord(&desk.session, &overlay, modifiers, virtual_key).expect("key");
}

pub fn loupe_rect(app: &App) -> Option<Rect> {
    loupe(app).and_then(|window| window_rect(window).ok())
}

#[track_caller]
pub fn assert_no_modifier() {
    wait_modifiers_released(TIMEOUT).expect("modifiers");
    assert!(!held_modifiers().any(), "{:?}", held_modifiers());
}

/// Colour codes are never logged.
#[track_caller]
pub fn assert_no_codes(app: &App) {
    let log = app.log().to_lowercase();
    let codes = [
        "3b7a19", "c1572e", "5d2f8b", "1f7a8c", "e0b31c", "rgb(59", "rgb(93", "rgb(193", "hsl(99",
        "oklch(",
    ];
    for code in codes {
        assert!(!log.contains(code), "a colour code is in the log: {code}");
    }
}

/// `None` after a skip.
pub fn keep_clipboard(desk: &Desk) -> Option<ClipboardGuard> {
    ClipboardGuard::save()
        .map_err(|reason| desk.skip(&reason))
        .ok()
}

/// The settings window on the Color Picker page, maximised.
pub fn page(desk: &Desk, app: &App) -> Window {
    let window = app.open_settings();
    maximise(window.handle());
    window.activate(desk);
    go_to(desk, &window, "nav-color-picker", "pick-color");
    window
}

/// The colours the page lists, newest first.
#[track_caller]
pub fn wait_recent(window: &Window, expected: &[&str]) {
    wait_until(&format!("the recent colors {expected:?}"), || {
        let listed: Vec<String> = (0..6)
            .filter_map(|at| window.try_element(&format!("recent-{at}")))
            .map(|element| element.name().replace("Copy ", ""))
            .collect();
        listed == expected
    });
}

/// The colours in `colors.toml` of the temporary data folder.
#[track_caller]
pub fn wait_stored(app: &App, expected: &[&str]) {
    wait_until(&format!("colors.toml to hold {expected:?}"), || {
        let text = fs::read_to_string(app.data_dir().join("colors.toml")).unwrap_or_default();
        let table: toml::Table = text.parse().unwrap_or_default();
        table
            .get("colors")
            .and_then(|value| value.as_array())
            .is_some_and(|all| {
                all.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>() == expected
            })
    });
}

/// Turns the wheel over the settings window until the element is there: what is below the fold
/// is not in the tree.
#[track_caller]
pub fn scroll_down_to(desk: &Desk, window: &Window, id: &str) {
    let area = window_rect(window.handle()).expect("window");
    let middle = Point {
        x: area.x + area.width / 2,
        y: area.y + area.height / 2,
    };
    scroll_down_at(desk, window, middle, id);
}

/// [`scroll_down_to`] with the wheel over `at`, for a part that scrolls on its own.
#[track_caller]
pub fn scroll_down_at(desk: &Desk, window: &Window, at: Point, id: &str) {
    window.activate(desk);
    wait_until(&format!("{id} scrolled into view"), || {
        if window.try_element(id).is_some() {
            return true;
        }
        assert!(
            window.target().is_foreground(),
            "the window is not in front"
        );
        move_mouse(&desk.session, at).expect("mouse");
        desk.session.check_user_idle().expect("nobody there");
        wheel(-240);
        false
    });
}

/// The pointer on `(x, y)` of the test window, the magnifier saying `code`.
#[track_caller]
pub fn aim(desk: &Desk, app: &App, scene: &Scene, (x, y): (i32, i32), code: &str) {
    hover(desk, app, scene.at(x, y));
    wait_code(app, code);
}

/// The settings window: change what `ids` name, then close it.
pub fn choose(desk: &Desk, app: &App, choices: &[(&str, &str, &str)]) {
    let window = page(desk, app);
    for (id, key, value) in choices {
        window.click(desk, id);
        wait_saved(app, "color_picker", key, value);
    }
    window.close();
    wait_until("the settings window closed", || {
        app.settings_window().is_none()
    });
}

pub fn details_window(app: &App) -> Option<Window> {
    windows_of(app.pid())
        .into_iter()
        .find(|window| window.title() == "Color details")
}

/// A notice still up would be part of the next frozen picture and could take its click.
#[track_caller]
pub fn wait_no_notice(app: &App) {
    wait_until("no notice on screen", || {
        app_windows(app, |_, title| title == NOTICE_TITLE).is_empty()
    });
}

/// The window first, without UI Automation: a query made while the overlay goes away can take
/// longer than a notice stays. Then its text.
#[track_caller]
pub fn wait_said(app: &App, text: &str) {
    wait_until(&format!("a notice window for {text:?}"), || {
        !app_windows(app, |_, title| title == NOTICE_TITLE).is_empty()
    });
    wait_notice(app, text);
}
