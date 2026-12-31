//! GL-01: the Acrylic background of a popup, seen through the Quick Access popup.

use std::time::Duration;

use e2e::{App, Desk, evidence_dir, wait_until};
use tt_win::backdrop;
use tt_win::test_support::{PatternWindow, pump_until, screen_row, window_at, window_dpi};
use tt_win::window_style::{Point, Rect, window_rect};

use crate::common::VK_ESCAPE;
use crate::quick_access_support::{FILE, NONE, front, layout, open, settings, wait_closed};

/// The pattern reaches past the popup by this much, in physical pixels.
const MARGIN: i32 = 80;
/// Between the board and the bottom edge the popup draws only its own background.
const STRIP: f32 = 6.0;
/// Over all three channels; an opaque popup gives 0.
const DIFFERENT: u32 = 24;
/// The noise of the material stays under this; the glyph of a caption button does not.
const SAME: u32 = 18;

fn pixel(at: Point) -> (u8, u8, u8) {
    screen_row(at.x, at.y, 1).expect("a pixel of the popup")[0]
}

fn distance(a: (u8, u8, u8), b: (u8, u8, u8)) -> u32 {
    [(a.0, b.0), (a.1, b.1), (a.2, b.2)]
        .into_iter()
        .map(|(x, y)| u32::from(x.abs_diff(y)))
        .sum()
}

/// Saves what the screen shows inside `rect`; `screenshot` would draw the window without DWM's
/// material.
fn save_screen(rect: Rect, name: &str) {
    let folder = evidence_dir();
    std::fs::create_dir_all(&folder).expect("evidence folder");
    let file = std::fs::File::create(folder.join(name)).expect("picture file");
    let mut encoder = png::Encoder::new(file, rect.width as u32, rect.height as u32);
    encoder.set_color(png::ColorType::Rgb);
    let pixels: Vec<u8> = (rect.y..rect.y + rect.height)
        .flat_map(|y| screen_row(rect.x, y, rect.width).expect("a row of the popup"))
        .flat_map(|(r, g, b)| [r, g, b])
        .collect();
    let mut writer = encoder.write_header().expect("picture header");
    writer.write_image_data(&pixels).expect("picture data");
}

/// Where DWM would draw its close button, the top right corner holds only the background.
/// Logical pixels: inside the rounded corner and above the icon of the settings button; the
/// reference is taken above the header's buttons.
fn assert_no_caption_button(rect: Rect, scale: f32) {
    let px = |logical: f32| (logical * scale).round() as i32;
    let right = rect.x + rect.width;
    let row = |y: i32, from: f32, to: f32| {
        screen_row(right - px(from), y, px(from) - px(to)).expect("a row of the popup")
    };
    let beside = row(rect.y + px(6.0), 60.0, 40.0);
    let mean = |channel: fn(&(u8, u8, u8)) -> u8| {
        let sum: u32 = beside.iter().map(|p| u32::from(channel(p))).sum();
        (sum / beside.len() as u32) as u8
    };
    let glass = (mean(|p| p.0), mean(|p| p.1), mean(|p| p.2));
    for y in rect.y + px(4.0)..rect.y + px(14.0) {
        let worst = row(y, 30.0, 10.0)
            .into_iter()
            .map(|p| distance(p, glass))
            .max();
        assert!(
            worst.is_some_and(|worst| worst <= SAME),
            "something is drawn in the top right corner, {} rows down: {worst:?}",
            y - rect.y
        );
    }
}

#[test]
#[ignore = "uses the real desktop"]
fn gl01_what_is_behind_the_popup_shows_through_its_background() {
    let Some(desk) = Desk::acquire("GL-01") else {
        return;
    };
    if !backdrop::allowed() {
        desk.skip("transparency effects are off or high contrast is on");
        return;
    }
    let Some(settings) = settings(&desk, "") else {
        return;
    };
    let (_window, other) = front();
    // screen pixels are read below, only inside the popup
    let app = App::launch_prepared("GL-01", &settings, |data| {
        std::fs::write(data.join(FILE), layout(&[])).expect("layout");
    })
    .without_screenshots();

    let popup = open(&desk, &app, &other);
    let rect = window_rect(popup.handle()).expect("the popup's place");
    let around = Rect {
        x: rect.x - MARGIN,
        y: rect.y - MARGIN,
        width: rect.width + 2 * MARGIN,
        height: rect.height + 2 * MARGIN,
    };
    let _pattern = PatternWindow::open_behind(popup.handle(), around).expect("pattern window");

    let scale = window_dpi(popup.handle()) as f32 / 96.0;
    let y = rect.y + rect.height - (STRIP * scale).round() as i32;
    let left = Point {
        x: rect.x + rect.width / 5,
        y,
    };
    let right = Point {
        x: rect.x + rect.width * 4 / 5,
        y,
    };
    assert_eq!(window_at(left), popup.handle(), "the popup is covered");
    assert_eq!(window_at(right), popup.handle(), "the popup is covered");
    wait_until("the two colours behind the popup to show", || {
        pump_until(Duration::from_millis(100), || false);
        distance(pixel(left), pixel(right)) >= DIFFERENT
    });
    save_screen(rect, "glass-quick-access.png");
    assert_no_caption_button(rect, scale);

    popup.press(&desk, NONE, VK_ESCAPE);
    wait_closed(&app);
}
