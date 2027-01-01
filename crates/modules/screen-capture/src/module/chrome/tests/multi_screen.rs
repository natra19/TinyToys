//! Render and accessibility tests for Brief 10 (multi-screen selection on the L-shape 3-monitor
//! fixture: none, one, two ticked, all; 100 % and 150 %; light, dark, and high contrast).
//!
//! Writes 24 PNG files into `TT_SHOTS` when `TT_SHOTS` is set.

use std::sync::Arc;

use i_slint_backend_testing::{AccessibleRole, ElementQuery};
use slint::platform::software_renderer::PremultipliedRgbaColor;
use tt_core::capture::Picture;
use tt_core::{Appearance, HighContrast, Rgb};

use super::super::pickers::set_screen_picker;
use super::*;
use crate::pick::{ScreenMap, ScreenPick, panel_place};
use crate::toolbar::{ScreenPicker, ScreenThumbs};
use crate::ui::ScreenPickerWindow;

#[derive(Clone, Copy)]
enum ThemeKind {
    Light,
    Dark,
    HighContrast,
}

impl ThemeKind {
    fn tag(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::HighContrast => "hc",
        }
    }

    fn appearance(self) -> Appearance {
        match self {
            Self::Light => Appearance {
                dark: false,
                accent: Rgb(0, 95, 184),
                high_contrast: None,
            },
            Self::Dark => Appearance {
                dark: true,
                accent: Rgb(0, 95, 184),
                high_contrast: None,
            },
            Self::HighContrast => Appearance {
                dark: true,
                accent: Rgb(0, 95, 184),
                high_contrast: Some(HighContrast {
                    background: Rgb(0, 0, 0),
                    text: Rgb(255, 255, 255),
                    highlight: Rgb(142, 227, 240),
                    highlight_text: Rgb(38, 59, 80),
                    disabled: Rgb(166, 166, 166),
                }),
            },
        }
    }
}

/// User's L-shape three-monitor fixture (A left-top, B right-top, C primary bottom-right at 125 %).
fn l_shape_monitors() -> Vec<Monitor> {
    vec![
        Monitor {
            bounds: rect(-1920, -1080, 1920, 1080),
            work: rect(-1920, -1080, 1920, 1040),
            dpi: 96,
        },
        Monitor {
            bounds: rect(0, -1080, 1920, 1080),
            work: rect(0, -1080, 1920, 1040),
            dpi: 96,
        },
        Monitor {
            bounds: rect(0, 0, 1920, 1080),
            work: rect(0, 0, 1920, 1020),
            dpi: 120,
        },
    ]
}

fn sample_desktop(w: u32, h: u32, tint: [u8; 3]) -> Picture {
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            let bar = y > h.saturating_sub(h / 9);
            let card = x > w / 8 && x < w * 7 / 8 && y > h / 6 && y < h * 3 / 4;
            let [r, g, b] = if bar {
                [38, 42, 50]
            } else if card {
                [245, 247, 250]
            } else {
                let fade = (y * 35 / h.max(1)) as u8;
                [
                    tint[0].saturating_sub(fade),
                    tint[1].saturating_sub(fade / 2),
                    tint[2],
                ]
            };
            bgra[idx] = b;
            bgra[idx + 1] = g;
            bgra[idx + 2] = r;
            bgra[idx + 3] = 255;
        }
    }
    Picture::new(w, h, bgra).expect("picture")
}

fn settle(stage: &mut Stage, component: &ScreenPickerWindow) {
    component.show().expect("shown");
    let screen = stage.last.borrow().clone().expect("a window");
    let scale_factor = stage.scale;
    screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor });
    screen.set_size(PhysicalSize::new(WIDTH, HEIGHT));
    slint::platform::update_timers_and_animations();
    let mut scratch = vec![PremultipliedRgbaColor::default(); (WIDTH * HEIGHT) as usize];
    screen.request_redraw();
    screen.draw_if_needed(|renderer| {
        renderer.render(&mut scratch, WIDTH as usize);
    });
    component.hide().expect("hidden");
}

fn save_shot(stage: &Stage, name: &str, kind: ThemeKind) {
    let Some(folder) = std::env::var_os("TT_SHOTS") else {
        return;
    };
    std::fs::create_dir_all(&folder).expect("shots folder");
    let path = std::path::Path::new(&folder).join(format!("{name}-{}.png", kind.tag()));
    let file = std::fs::File::create(path).expect("file");
    let mut encoder = png::Encoder::new(file, WIDTH, HEIGHT);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = stage.canvas.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    let mut writer = encoder.write_header().expect("header");
    writer.write_image_data(&bytes).expect("pixels");
}

fn run_multi_screen(kind: ThemeKind, scale: f32) {
    let percent = (scale * 100.0).round() as u32;
    let mut stage = Stage::new(
        matches!(kind, ThemeKind::Dark | ThemeKind::HighContrast),
        scale,
    );
    stage.theme = kind.appearance();
    let monitor = stage.monitor();
    let monitors = l_shape_monitors();
    let map = ScreenMap::layout(&monitors, 420.0, 164.0);
    let tints = [[120, 175, 230], [220, 160, 110], [130, 200, 155]];
    let per_monitor: Vec<Option<Picture>> = map
        .tiles
        .iter()
        .enumerate()
        .map(|(i, _)| Some(sample_desktop(220, 124, tints[i % tints.len()])))
        .collect();
    let (all_w, all_h) = (260u32, 110u32);
    let scale_all =
        (all_w as f32 / map.desktop.width as f32).min(all_h as f32 / map.desktop.height as f32);
    let mut all_bgra = vec![0u8; (all_w * all_h * 4) as usize];
    let ox = ((all_w as f32 - map.desktop.width as f32 * scale_all) / 2.0).max(0.0);
    let oy = ((all_h as f32 - map.desktop.height as f32 * scale_all) / 2.0).max(0.0);
    for (i, tile) in map.tiles.iter().enumerate() {
        let b = tile.bounds();
        let tx = (ox + (b.origin.x - map.desktop.origin.x) as f32 * scale_all).round() as u32;
        let ty = (oy + (b.origin.y - map.desktop.origin.y) as f32 * scale_all).round() as u32;
        let tw = (b.width as f32 * scale_all).round().max(1.0) as u32;
        let th = (b.height as f32 * scale_all).round().max(1.0) as u32;
        let sub = sample_desktop(tw, th, tints[i % tints.len()]);
        for row in 0..th {
            let dy = ty + row;
            if dy >= all_h {
                break;
            }
            for col in 0..tw {
                let dx = tx + col;
                if dx >= all_w {
                    break;
                }
                let src = ((row * tw + col) * 4) as usize;
                let dst = ((dy * all_w + dx) * 4) as usize;
                all_bgra[dst..dst + 4].copy_from_slice(&sub.bgra()[src..src + 4]);
            }
        }
    }
    let thumbs = Arc::new(ScreenThumbs {
        per_monitor,
        all: Picture::new(all_w, all_h, all_bgra),
    });

    let cases: [(&str, Vec<usize>, ScreenPick, Option<&str>); 4] = [
        ("none", vec![], ScreenPick::Monitor(2), None),
        ("one", vec![0], ScreenPick::Monitor(0), Some("Take screen")),
        (
            "two",
            vec![0, 2],
            ScreenPick::Monitor(2),
            Some("Take 2 screens"),
        ),
        (
            "all",
            vec![0, 1, 2],
            ScreenPick::Monitor(1),
            Some("Take 3 screens"),
        ),
    ];

    let mut heights = Vec::new();
    for (tag, ticked, active, expected_take) in cases {
        stage.clear();
        let strip = Strip {
            mode: Mode::Screen,
            monitor,
            avoid: None,
            has_last: true,
            show_settings: true,
        };
        let strip_win = themed!(stage, StripWindow);
        set_strip(&strip_win, &strip);
        let strip_size = natural!(stage, strip_win);
        stage.lay(&strip_win, place_strip(&strip, strip_size));

        let picker = ScreenPicker {
            monitor,
            map: map.clone(),
            active,
            ticked: ticked.clone(),
            thumbs: Arc::clone(&thumbs),
        };
        let win = themed!(stage, ScreenPickerWindow);
        set_screen_picker(&win, &picker);
        settle(&mut stage, &win);
        let size = natural!(stage, win);
        heights.push(size.1);

        // Verify accessible checkbox role and checked state for every tile.
        for idx in 0..3 {
            let wanted_id = format!("cap-pick-tick-{}", idx + 1);
            let tick = ElementQuery::from_root(&win)
                .match_predicate(move |e| e.accessible_id().as_deref() == Some(wanted_id.as_str()))
                .find_first()
                .expect("tile checkbox");
            assert_eq!(tick.accessible_role(), Some(AccessibleRole::Checkbox));
            assert_eq!(tick.accessible_checked(), Some(ticked.contains(&idx)));
        }
        let take = ElementQuery::from_root(&win)
            .match_predicate(|e| e.accessible_id().as_deref() == Some("cap-pick-take"))
            .find_first();
        match expected_take {
            Some(label) => {
                let button = take.expect("Take button visible when screens are ticked");
                assert_eq!(button.accessible_label().as_deref(), Some(label));
            }
            None => assert!(take.is_none(), "Take button hidden when 0 ticked"),
        }

        let at = panel_place(monitor, size);
        assert_eq!(at.intersect(monitor.work), Some(at));
        stage.lay(&win, at);
        save_shot(&stage, &format!("multi-screen-{tag}-{percent}"), kind);
    }

    assert!(
        heights.windows(2).all(|w| w[0] == w[1]),
        "panel height must not jump when ticking/unticking: {heights:?}"
    );
}

#[test]
fn multi_screen_light_100() {
    run_multi_screen(ThemeKind::Light, 1.0);
}

#[test]
fn multi_screen_light_150() {
    run_multi_screen(ThemeKind::Light, 1.5);
}

#[test]
fn multi_screen_dark_100() {
    run_multi_screen(ThemeKind::Dark, 1.0);
}

#[test]
fn multi_screen_dark_150() {
    run_multi_screen(ThemeKind::Dark, 1.5);
}

#[test]
fn multi_screen_hc_100() {
    run_multi_screen(ThemeKind::HighContrast, 1.0);
}

#[test]
fn multi_screen_hc_150() {
    run_multi_screen(ThemeKind::HighContrast, 1.5);
}
