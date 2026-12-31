//! What copies nothing: CP-02 (keyboard, zoom, the magnifier's place) and the part of CP-01 and
//! CP-04 that needs no pick (the page's button, another format, the recent colours).

use std::fs;

use e2e::{App, Desk, TIMEOUT, wait_until};
use tt_win::focus::Target;
use tt_win::input::Modifiers;
use tt_win::monitors::displays;
use tt_win::screen_pick::probe::{is_above, wheel};
use tt_win::test_support::screen_row;
use tt_win::window_style::{Monitor, Point, Rect, cursor_position};

use crate::color_picker_support::*;
use crate::common::{SETTINGS, VK_ESCAPE, wait_saved};

const LEFT: u16 = 0x25;
const UP: u16 = 0x26;
const RIGHT: u16 = 0x27;
const DOWN: u16 = 0x28;
const ADD: u16 = 0x6B;
const SUBTRACT: u16 = 0x6D;
const PLUS: u16 = 0xBB;
const MINUS: u16 = 0xBD;
/// Logical sizes of the magnifier picture, the gap to the pointer and the colour token.
const PICTURE: f64 = 192.0;
const GAP: f64 = 16.0;
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..Modifiers::NONE
};

#[test]
#[ignore = "uses the real desktop"]
fn cp02_keyboard_zoom_and_magnifier() {
    let Some(desk) = Desk::acquire("CP-02") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let app = App::launch("CP-02", SETTINGS);
    let scene = Scene::open();
    let sequence = tt_win::clipboard::sequence_number();

    scene.pick(&desk, &app);
    arrows(&desk, &app, &scene);
    zoom(&desk, &app, &scene);
    edges(&desk, &app);
    key(&desk, &app, Modifiers::NONE, VK_ESCAPE);
    wait_gone(&app);
    scene.wait_front();

    assert_eq!(scene.canvas.received().1, 0, "a click reached the window");
    assert_eq!(tt_win::clipboard::sequence_number(), sequence);
    assert_no_modifier();
    assert_no_codes(&app);
}

/// One key press moves the pointer by exactly `by` and the code follows.
#[track_caller]
fn step(desk: &Desk, app: &App, keys: (Modifiers, u16), by: (i32, i32), expected: &str) {
    let from = cursor_position().expect("pointer");
    key(desk, app, keys.0, keys.1);
    let to = Point {
        x: from.x + by.0,
        y: from.y + by.1,
    };
    wait_until("the pointer to move exactly", || {
        cursor_position().is_ok_and(|now| now == to)
    });
    wait_code(app, expected);
}

fn arrows(desk: &Desk, app: &App, scene: &Scene) {
    let none = Modifiers::NONE;
    hover(desk, app, scene.at(199, 100));
    wait_code(app, A);
    step(desk, app, (none, RIGHT), (1, 0), B);
    step(desk, app, (none, LEFT), (-1, 0), A);
    step(desk, app, (none, RIGHT), (1, 0), B);
    step(desk, app, (SHIFT, RIGHT), (10, 0), C);
    step(desk, app, (SHIFT, LEFT), (-10, 0), B);
    hover(desk, app, scene.at(150, 149));
    wait_code(app, A);
    step(desk, app, (none, DOWN), (0, 1), D);
    step(desk, app, (SHIFT, DOWN), (0, 10), C);
    step(desk, app, (SHIFT, UP), (0, -10), D);
    step(desk, app, (none, UP), (0, -1), A);
}

/// The width in pixels of the stripe in the magnifier, two cells right of the centre.
fn stripe_width(app: &App) -> usize {
    let Some(rect) = loupe_rect(app) else {
        return 0;
    };
    // the picture is a square in the upper part of the window, so this row crosses its middle
    let row = screen_row(rect.x, rect.y + rect.width / 2, rect.width).expect("screen");
    row.iter().filter(|&&pixel| pixel == STRIPE).count()
}

#[track_caller]
fn wait_cells(app: &App, scale: f64, cells: u32) {
    let expected = PICTURE * scale / f64::from(cells);
    let start = std::time::Instant::now();
    while (stripe_width(app) as f64 - expected).abs() >= 1.0 {
        assert!(
            start.elapsed() < TIMEOUT,
            "{} cells: the stripe is {} px, not {expected}",
            cells,
            stripe_width(app)
        );
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}

fn zoom(desk: &Desk, app: &App, scene: &Scene) {
    let none = Modifiers::NONE;
    hover(desk, app, scene.at(100, 100));
    wait_code(app, A);
    let scale = f64::from(
        tt_win::window_style::monitor_at(scene.at(100, 100))
            .expect("monitor")
            .dpi,
    ) / 96.0;
    wait_cells(app, scale, 9);
    let size = loupe_rect(app).expect("magnifier");
    let turn = |delta: i32| {
        in_front(app);
        desk.session.check_user_idle().expect("nobody there");
        wheel(delta);
    };
    let check = |cells: u32| {
        wait_cells(app, scale, cells);
        wait_code(app, A);
        let now = loupe_rect(app).expect("magnifier");
        assert_eq!((now.width, now.height), (size.width, size.height));
    };
    turn(120);
    check(7);
    turn(120);
    check(5);
    // closer than the closest step changes nothing
    turn(120);
    check(5);
    key(desk, app, none, MINUS);
    check(7);
    key(desk, app, none, SUBTRACT);
    check(9);
    turn(-120);
    check(11);
    turn(-120);
    check(15);
    key(desk, app, none, PLUS);
    check(11);
    key(desk, app, none, ADD);
    check(9);
}

/// How far a point is from a rectangle, on the axis where it is farther.
fn distance(point: Point, rect: Rect) -> i32 {
    let x = (rect.x - point.x)
        .max(point.x - (rect.x + rect.width - 1))
        .max(0);
    let y = (rect.y - point.y)
        .max(point.y - (rect.y + rect.height - 1))
        .max(0);
    x.max(y)
}

/// Why the magnifier is not where it belongs for a pointer at `at`.
fn misplaced(app: &App, monitor: &Monitor, at: Point) -> Option<String> {
    let rect = loupe_rect(app)?;
    let bounds = monitor.bounds;
    let inside = rect.x >= bounds.x
        && rect.y >= bounds.y
        && rect.x + rect.width <= bounds.x + bounds.width
        && rect.y + rect.height <= bounds.y + bounds.height;
    let near = (GAP * f64::from(monitor.dpi) / 96.0).round() as i32 + 1;
    let away = distance(at, rect);
    (!inside || away == 0 || away > near).then(|| {
        format!(
            "magnifier {rect:?}, pointer {:?}, monitor {bounds:?}",
            (at.x, at.y)
        )
    })
}

/// The corners, edge middles and centre of every monitor.
fn edges(desk: &Desk, app: &App) {
    let monitors = displays().expect("monitors");
    println!("CP-02: {} monitor(s)", monitors.len());
    for display in &monitors {
        let monitor = display.monitor;
        let b = monitor.bounds;
        let xs = [b.x, b.x + b.width / 2, b.x + b.width - 1];
        let ys = [b.y, b.y + b.height / 2, b.y + b.height - 1];
        for at in ys
            .iter()
            .flat_map(|&y| xs.iter().map(move |&x| Point { x, y }))
        {
            hover(desk, app, at);
            let start = std::time::Instant::now();
            while let Some(problem) = misplaced(app, &monitor, at) {
                assert!(start.elapsed() < TIMEOUT, "{problem}");
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            let magnifier = loupe(app).expect("magnifier");
            for overlay in overlays(app) {
                assert!(
                    is_above(magnifier, overlay),
                    "an overlay covers the magnifier"
                );
            }
            let front = Target::foreground().expect("foreground").id();
            assert_ne!(front, magnifier, "the magnifier took the focus");
            in_front(app);
        }
    }
}

/// Not the whole of CP-04: the colours come from a file, not from picks.
#[test]
#[ignore = "uses the real desktop"]
fn cp04_list_without_picking() {
    let Some(desk) = Desk::acquire("CP-04-list") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let sequence = tt_win::clipboard::sequence_number();
    let seeded = format!("colors = [\"{A}\", \"{C}\", \"{B}\"]\n");
    let mut app = App::launch_prepared("CP-04-list", SETTINGS, |data| {
        fs::write(data.join("colors.toml"), seeded).expect("colors.toml");
    });
    let window = page(&desk, &app);
    wait_recent(&window, &[A, C, B]);
    window.click(&desk, "remove-recent-1");
    wait_recent(&window, &[A, B]);
    wait_stored(&app, &[A, B]);
    app.restart();
    let window = page(&desk, &app);
    wait_recent(&window, &[A, B]);
    button_and_other_format(&desk, &app, &window);
    scroll_down_to(&desk, &window, "clear-recent");
    window.click(&desk, "clear-recent");
    wait_recent(&window, &[]);
    wait_stored(&app, &[]);
    wait_until("the empty list text", || {
        window.shows("No colors picked yet.")
    });
    app.restart();
    wait_recent(&page(&desk, &app), &[]);
    assert_eq!(tt_win::clipboard::sequence_number(), sequence);
    assert_no_codes(&app);
    drop(app);
    damaged_file_is_left_alone(&desk);
}

/// Opening the page with a file the app cannot read lists nothing and changes no byte. The
/// message comes with a pick: the module's tests cover it.
fn damaged_file_is_left_alone(desk: &Desk) {
    let damaged: &[u8] = b"colors = [ not toml \xff\n";
    let mut app = App::launch_prepared("CP-04-damaged", SETTINGS, |data| {
        fs::write(data.join("colors.toml"), damaged).expect("colors.toml");
    });
    wait_recent(&page(desk, &app), &[]);
    app.kill();
    let kept = fs::read(app.data_dir().join("colors.toml")).expect("colors.toml");
    assert_eq!(kept, damaged);
}

/// The page's button starts a pick, the magnifier speaks the chosen format, Esc goes back.
fn button_and_other_format(desk: &Desk, app: &App, window: &e2e::Window) {
    window.click(desk, "format-rgb");
    wait_saved(app, "color_picker", "format", "rgb");
    let scene = Scene::open();
    window.click(desk, "pick-color");
    wait_picking(app);
    hover(desk, app, scene.at(300, 100));
    wait_code(app, "rgb(93, 47, 139)");
    key(desk, app, Modifiers::NONE, VK_ESCAPE);
    wait_gone(app);
    wait_until("the focus back in the settings window", || {
        window.target().is_foreground()
    });
    assert_eq!(scene.canvas.received().1, 0, "a click reached the window");
}
