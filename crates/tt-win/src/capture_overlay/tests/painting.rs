//! The scene and its pixels, composed in memory. Nothing is shown.

use tt_core::Rgb;
use tt_core::capture::{Picture, Point, Rect};

use super::super::announce;
use super::super::paint::{self, Canvas, Studio};
use super::super::scene::{self, Item, Monitor};
use super::super::stage::Stage;
use super::super::theme::{Fonts, Theme};
use super::super::{Appearance, Handles, Outline, ScreenImage, Selection, View};
use crate::frozen::{Shot, pixels};
use crate::system_colors::{self, ContrastColors};

pub(super) fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect {
        origin: Point { x, y },
        width,
        height,
    }
}

/// Two monitors: 100 % at the origin, 150 % left of and above it.
fn monitors() -> [Monitor; 2] {
    [
        Monitor {
            bounds: rect(0, 0, 640, 400),
            percent: 100,
        },
        Monitor {
            bounds: rect(-600, -60, 600, 500),
            percent: 150,
        },
    ]
}

/// Blocks and a fine pattern, so that dim, copies and the magnifier can be told apart.
fn wallpaper(width: u32, height: u32) -> Vec<u8> {
    (0..height)
        .flat_map(|y| {
            (0..width).flat_map(move |x| {
                let base: u8 = if (x / 80 + y / 80) % 2 == 0 { 230 } else { 180 };
                let line = if x % 40 == 0 || y % 24 == 0 { 120 } else { 0 };
                [base - line, base - line / 2, base, 255]
            })
        })
        .collect()
}

fn canvases() -> Vec<Canvas> {
    monitors()
        .into_iter()
        .map(|monitor| {
            let b = pixels::to_window(monitor.bounds).expect("fits");
            let mut bright = Shot::new(b).expect("bitmap");
            bright
                .bgra_mut()
                .copy_from_slice(&wallpaper(monitor.bounds.width, monitor.bounds.height));
            Canvas {
                monitor,
                bright,
                back: Shot::new(b).expect("bitmap"),
            }
        })
        .collect()
}

fn studio(appearance: Appearance, contrast: Option<ContrastColors>) -> Studio {
    Studio {
        theme: Theme::new(appearance, contrast),
        fonts: Default::default(),
    }
}

fn scene_of(view: &View) -> Vec<Item> {
    scene::build(view, &monitors(), &|text, percent| {
        text.chars().count() as u32 * 7 * percent / 100
    })
}

fn full(canvases: &mut [Canvas], items: &[Item], studio: &mut Studio) {
    for index in 0..canvases.len() {
        let bounds = canvases[index].monitor.bounds;
        paint::compose(canvases, index, bounds, items, studio);
    }
}

fn pixel(shot: &Shot, x: u32, y: u32) -> Rgb {
    let start = (y * shot.bounds().width as u32 + x) as usize * 4;
    let p = &shot.bgra()[start..start + 3];
    Rgb(p[2], p[1], p[0])
}

/// The composed pixel at a place on the virtual desktop.
fn at(canvases: &[Canvas], x: i32, y: i32) -> (Rgb, Rgb) {
    let point = Point { x, y };
    let c = canvases
        .iter()
        .find(|c| c.monitor.bounds.contains(point))
        .expect("on a monitor");
    let (lx, ly) = (
        (x - c.monitor.bounds.origin.x) as u32,
        (y - c.monitor.bounds.origin.y) as u32,
    );
    (pixel(&c.back, lx, ly), pixel(&c.bright, lx, ly))
}

fn selection(rect: Rect) -> View {
    View {
        selection: Some(Selection {
            rect,
            handles: Handles::All,
        }),
        ..View::default()
    }
}

fn dimmed(Rgb(r, g, b): Rgb) -> Rgb {
    let d = |c: u8| (u32::from(c) * 136 / 256) as u8;
    Rgb(d(r), d(g), d(b))
}

#[test]
fn only_the_selection_keeps_its_pixels_on_both_monitors() {
    let area = rect(-200, 100, 400, 150);
    let (mut canvases, mut studio) = (canvases(), studio(Appearance::Light, None));
    full(&mut canvases, &scene_of(&selection(area)), &mut studio);
    for (x, y) in [(-180, 120), (-1, 180), (0, 180), (180, 230), (-150, 200)] {
        let (shown, frozen) = at(&canvases, x, y);
        assert_eq!(shown, frozen, "inside at {x}, {y}");
    }
    for (x, y) in [(-400, 300), (300, 300), (-200, 420), (100, 20)] {
        let (shown, frozen) = at(&canvases, x, y);
        assert_eq!(shown, dimmed(frozen), "outside at {x}, {y}");
    }
}

#[test]
fn the_selection_has_two_tones_outside_and_handles_sized_for_their_monitor() {
    let area = rect(-200, 100, 400, 150);
    let items = scene_of(&selection(area));
    let (mut canvases, mut studio) = (canvases(), studio(Appearance::Light, None));
    full(&mut canvases, &items, &mut studio);
    // The origin is on the 150 % monitor: 2 px lines there.
    assert_eq!(at(&canvases, -150, 99).0, Rgb(255, 255, 255));
    assert_eq!(at(&canvases, -150, 96).0, Rgb(0x11, 0x11, 0x11));
    let sides: Vec<u32> = items
        .iter()
        .filter_map(|i| match i {
            Item::Handle { rect, .. } => Some(rect.width),
            _ => None,
        })
        .collect();
    assert_eq!(sides.len(), 8);
    assert!(sides.contains(&15) && sides.contains(&10), "{sides:?}");
    assert_eq!(at(&canvases, -200, 100).0, Rgb(255, 255, 255));
}

#[test]
fn the_outline_is_the_tool_colour_then_white_inside_the_window() {
    let view = View {
        outline: Some(Outline {
            rect: rect(100, 100, 300, 200),
            label: String::new(),
        }),
        ..View::default()
    };
    let (mut canvases, mut studio) = (canvases(), studio(Appearance::Light, None));
    full(&mut canvases, &scene_of(&view), &mut studio);
    assert_eq!(at(&canvases, 101, 200).0, Rgb(0x93, 0x5C, 0x35));
    assert_eq!(at(&canvases, 104, 200).0, Rgb(255, 255, 255));
    let (inside, frozen) = at(&canvases, 110, 200);
    assert_eq!(inside, frozen);
}

#[test]
fn a_selection_of_a_whole_desktop_edge_keeps_its_lines_visible() {
    let (mut canvases, mut studio) = (canvases(), studio(Appearance::Light, None));
    let view = selection(rect(0, 0, 640, 400));
    full(&mut canvases, &scene_of(&view), &mut studio);
    assert_eq!(at(&canvases, 639, 200).0, Rgb(255, 255, 255));
}

#[test]
fn high_contrast_uses_system_colours() {
    let contrast = ContrastColors {
        window: system_colors::Rgb { r: 0, g: 0, b: 0 },
        text: system_colors::Rgb {
            r: 255,
            g: 255,
            b: 0,
        },
        highlight: system_colors::Rgb { r: 0, g: 255, b: 0 },
        highlight_text: system_colors::Rgb { r: 0, g: 0, b: 0 },
        disabled_text: system_colors::Rgb { r: 9, g: 9, b: 9 },
        button_face: system_colors::Rgb { r: 9, g: 9, b: 9 },
    };
    let mut canvases = canvases();
    let mut studio = studio(Appearance::Light, Some(contrast));
    let view = selection(rect(100, 100, 300, 200));
    full(&mut canvases, &scene_of(&view), &mut studio);
    assert_eq!(at(&canvases, 150, 99).0, Rgb(0, 255, 0));
    assert_eq!(at(&canvases, 150, 98).0, Rgb(0, 0, 0));
}

fn views() -> Vec<View> {
    let outline = Some(Outline {
        rect: rect(40, 60, 420, 260),
        label: "Window 420".into(),
    });
    vec![
        View::default(),
        View {
            outline: outline.clone(),
            magnifier: Some(Point { x: 200, y: 180 }),
            ..View::default()
        },
        View {
            outline,
            magnifier: Some(Point { x: -30, y: 200 }),
            ..selection(rect(-250, 120, 500, 160))
        },
        View {
            magnifier: Some(Point { x: -320, y: 40 }),
            ..selection(rect(-330, 10, 40, 30))
        },
        selection(rect(-600, -60, 1240, 500)),
        View::default(),
    ]
}

#[test]
fn repainting_only_what_changed_gives_the_same_pixels_as_painting_everything() {
    let (mut partial, mut whole) = (canvases(), canvases());
    let mut studio = studio(Appearance::Dark, None);
    let mut shown: Vec<Item> = Vec::new();
    full(&mut partial, &shown, &mut studio);
    for (step, view) in views().iter().enumerate() {
        let next = scene_of(view);
        for area in scene::changed(&shown, &next) {
            for index in 0..partial.len() {
                paint::compose(&mut partial, index, area, &next, &mut studio);
            }
        }
        full(&mut whole, &next, &mut studio);
        for (a, b) in partial.iter().zip(&whole) {
            assert!(a.back.bgra() == b.back.bgra(), "step {step}");
        }
        shown = next;
    }
}

#[test]
fn moving_a_large_selection_by_one_pixel_repaints_a_small_part() {
    let before = scene_of(&selection(rect(20, 20, 600, 360)));
    let after = scene_of(&selection(rect(21, 20, 600, 360)));
    let repainted: u64 = scene::changed(&before, &after)
        .iter()
        .map(|r| u64::from(r.width) * u64::from(r.height))
        .sum();
    assert!(repainted < 600 * 360 / 5, "{repainted}");
    assert!(scene::changed(&after, &after).is_empty());
}

#[test]
fn a_patch_changes_each_monitor_it_covers() {
    let mut stage = Stage::new(Appearance::Light);
    let screens = monitors()
        .into_iter()
        .map(|m| ScreenImage {
            origin: m.bounds.origin,
            dpi: 96,
            picture: Picture::new(
                m.bounds.width,
                m.bounds.height,
                wallpaper(m.bounds.width, m.bounds.height),
            )
            .expect("size"),
        })
        .collect();
    stage.build(screens).expect("hidden windows");
    let red = Picture::new(20, 10, [0, 0, 255, 255].repeat(200)).expect("size");
    let changed = stage.patch(Point { x: -10, y: 50 }, &red);
    assert_eq!(changed, [rect(0, 50, 10, 10), rect(-10, 50, 10, 10)]);
    assert!(stage.patch(Point { x: 9000, y: 0 }, &red).is_empty());
}

#[test]
fn the_announcement_says_size_and_place() {
    assert_eq!(
        announce::text(rect(-412, 214, 736, 340)),
        "Selection 736 by 340 at -412, 214"
    );
}

/// Writes both monitors as they would look, at their places, for a person to look at.
/// Magenta is on no monitor.
#[test]
fn pictures_of_the_overlay_can_be_written_for_review() {
    let Some(folder) = std::env::var_os("TT_SHOTS") else {
        return;
    };
    let contrast = system_colors::contrast_colors();
    let cases = [
        ("outline-light", Appearance::Light, None, 1),
        ("selection-across-dark", Appearance::Dark, None, 2),
        ("selection-tiny-light", Appearance::Light, None, 3),
        ("selection-contrast", Appearance::Light, Some(contrast), 2),
    ];
    for (name, appearance, contrast, view) in cases {
        let (mut canvases, mut studio) = (canvases(), studio(appearance, contrast));
        let items = scene::build(&views()[view], &monitors(), &{
            let dc = canvases[0].back.dc();
            let fonts = std::cell::RefCell::new(Fonts::default());
            move |text, percent| fonts.borrow_mut().width(dc, text, percent)
        });
        full(&mut canvases, &items, &mut studio);
        let all = rect(-600, -60, 1240, 500);
        let mut bgra = [255, 0, 255, 255].repeat((all.width * all.height) as usize);
        for c in &canvases {
            let b = c.monitor.bounds;
            for y in 0..b.height {
                let to = ((b.origin.y + 60) as u32 + y) * all.width + (b.origin.x + 600) as u32;
                let from = (y * b.width) as usize * 4;
                let to = to as usize * 4;
                let length = b.width as usize * 4;
                bgra[to..to + length].copy_from_slice(&c.back.bgra()[from..from + length]);
            }
        }
        bgra.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        let png = crate::imaging::encode_png(&crate::imaging::Pixels {
            width: all.width,
            height: all.height,
            bgra,
        })
        .expect("png");
        let path = std::path::Path::new(&folder).join(format!("{name}.png"));
        std::fs::write(path, png).expect("write");
    }
}

#[test]
fn multiple_outlines_and_masked_selection_keep_unticked_area_dimmed() {
    let left = rect(-600, 0, 600, 400);
    let right = rect(0, 0, 640, 400);
    // Multiple ticked outlines keep both monitors clear while drawing outlines on each.
    let ticked_view = View {
        outlines: vec![
            Outline {
                rect: left,
                label: "Screen 1".to_owned(),
            },
            Outline {
                rect: right,
                label: "Screen 2".to_owned(),
            },
        ],
        ..View::default()
    };
    let (mut canvases_a, mut studio_a) = (canvases(), studio(Appearance::Light, None));
    full(&mut canvases_a, &scene_of(&ticked_view), &mut studio_a);
    assert_eq!(at(&canvases_a, -300, 200).0, at(&canvases_a, -300, 200).1);
    assert_eq!(at(&canvases_a, 300, 200).0, at(&canvases_a, 300, 200).1);

    // Masked selection keeps the unticked monitor dimmed even though it lies inside selection.rect.
    let masked_view = View {
        selection: Some(Selection {
            rect: rect(-600, 0, 1240, 400),
            handles: Handles::All,
        }),
        masked: vec![right],
        ..View::default()
    };
    let (mut canvases_b, mut studio_b) = (canvases(), studio(Appearance::Light, None));
    full(&mut canvases_b, &scene_of(&masked_view), &mut studio_b);
    let (shown_left, frozen_left) = at(&canvases_b, -300, 200);
    assert_eq!(shown_left, frozen_left, "included monitor stays clear");
    let (shown_right, frozen_right) = at(&canvases_b, 300, 200);
    assert_eq!(
        shown_right,
        dimmed(frozen_right),
        "masked monitor stays dimmed"
    );
}
