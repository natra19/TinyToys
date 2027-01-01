//! Render tests for Part 1..5 (whole-screen frame & bar, frameless countdown over white/black/photo,
//! capture & recording cards across 100/125/150/175 %, Screen picker with 1/2/3 monitors, and
//! Window picker with 3/20 windows and very long titles) in light, dark, and high contrast.
//!
//! Writes PNG files only when `TT_SHOTS` is set.

use std::collections::HashMap;
use std::sync::Arc;

use slint::platform::software_renderer::PremultipliedRgbaColor;
use tt_core::capture::Picture;
use tt_core::{Appearance, HighContrast, Rgb};

use super::super::pickers::{fill_window_picker, set_screen_picker};
use super::*;
use crate::card::{CARD_WIDTH, Content, PICTURE_HEIGHT, picture_height};
use crate::pick::{ScreenMap, ScreenPick, WindowEntry, panel_place};
use crate::record::place;
use crate::record::session::{Face, Phase};
use crate::record::windows::{COUNTDOWN_HINT, set_face};
use crate::toolbar::{ScreenPicker, ScreenThumbs};
use crate::ui::{
    CardWindow, CountdownWindow, RecordBarWindow, RecordEdgeWindow, ScreenPickerWindow,
    WindowPickerWindow,
};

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

fn new_stage(kind: ThemeKind, scale: f32) -> Stage {
    let mut stage = Stage::new(
        matches!(kind, ThemeKind::Dark | ThemeKind::HighContrast),
        scale,
    );
    stage.theme = kind.appearance();
    stage
}

fn save_named(stage: &Stage, name: &str, kind: ThemeKind) {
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

fn settle<T: ComponentHandle>(stage: &mut Stage, component: &T) {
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

/// Synthetic photo-like gradient & landscape-style bands for testing legibility.
fn photo_pixel(x: u32, y: u32, w: u32, h: u32) -> Rgb8Pixel {
    let u = x as f32 / w.max(1) as f32;
    let v = y as f32 / h.max(1) as f32;
    if v < 0.45 {
        // Sky gradient with bright cloud band
        let cloud = (((u * 6.0).sin() * (v * 8.0).cos()) * 0.5 + 0.5).powf(2.0);
        let r = (70.0 + 130.0 * v + 95.0 * cloud).min(255.0) as u8;
        let g = (125.0 + 95.0 * v + 85.0 * cloud).min(255.0) as u8;
        let b = (195.0 + 55.0 * v + 50.0 * cloud).min(255.0) as u8;
        Rgb8Pixel::new(r, g, b)
    } else if v < 0.68 {
        // High-contrast sunlit mountain ridge
        let ridge = ((u * 14.0).sin() * 24.0 + (u * 5.0).cos() * 18.0) as i32;
        let lit = ((x as i32 + ridge) / 48) % 2 == 0;
        if lit {
            Rgb8Pixel::new(215, 190, 155)
        } else {
            Rgb8Pixel::new(42, 54, 68)
        }
    } else {
        // Foliage & water texture
        let ripple = ((x / 12 + y / 6) % 2) as u8;
        Rgb8Pixel::new(34 + ripple * 45, 92 + ripple * 55, 58 + ripple * 35)
    }
}

fn sample_desktop_picture(w: u32, h: u32, tint: [u8; 3]) -> Picture {
    let mut bgra = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let p = photo_pixel(x, y, w, h);
            let mix = |a: u8, b: u8| ((u16::from(a) * 2 + u16::from(b)) / 3) as u8;
            let (r, g, b) = (mix(p.r, tint[0]), mix(p.g, tint[1]), mix(p.b, tint[2]));
            // Fake app window in the middle of the monitor
            let win = x > w / 6 && x < w * 5 / 6 && y > h / 6 && y < h * 5 / 6;
            if win && y < h / 6 + 18 {
                bgra.extend([60, 50, 44, 255]);
            } else if win {
                bgra.extend([245, 243, 240, 255]);
            } else {
                bgra.extend([b, g, r, 255]);
            }
        }
    }
    Picture::new(w, h, bgra).expect("picture")
}

fn sample_icon(rgb: [u8; 3]) -> slint::Image {
    let side = 20u32;
    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(side, side);
    for y in 0..side {
        for x in 0..side {
            let edge = x < 2 || x >= side - 2 || y < 2 || y >= side - 2;
            let px = if edge {
                slint::Rgba8Pixel::new(0, 0, 0, 0)
            } else {
                slint::Rgba8Pixel::new(rgb[0], rgb[1], rgb[2], 255)
            };
            buf.make_mut_slice()[(y * side + x) as usize] = px;
        }
    }
    slint::Image::from_rgba8(buf)
}

fn render_whole_screen_recording(stage: &mut Stage, kind: ThemeKind, percent: u32) {
    stage.clear();
    // Simulate a whole-screen desktop (with a light wallpaper area so the inside frame & bar pop)
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            stage.canvas[(y * WIDTH + x) as usize] = photo_pixel(x, y, WIDTH, HEIGHT);
        }
    }
    let monitor = stage.monitor();
    let region = monitor.bounds;
    const SIDES: [&str; 4] = ["top", "bottom", "left", "right"];
    // All 4 edges drawn INSIDE the monitor bounds!
    let edges = place::edges(region, monitor, true);
    for (edge, side) in edges.into_iter().zip(SIDES) {
        let edge = edge.expect("inside edge");
        assert!(edge.inside);
        assert_eq!(edge.rect.intersect(monitor.bounds), Some(edge.rect));
        let win = themed!(stage, RecordEdgeWindow);
        win.set_paused(false);
        win.set_side(side.into());
        stage.lay(&win, edge.rect);
    }
    let bar_face = Face {
        phase: Phase::Recording,
        asking: false,
        time: "00:14".to_owned(),
        system: true,
        microphone: false,
        sound_label: "System sound on, microphone off".to_owned(),
        hint: String::new(),
        footer: "Stop  Win+Shift+R".to_owned(),
        pause_tip: "Pause  Alt+Shift+E".to_owned(),
        stop_tip: "Stop  Win+Shift+R".to_owned(),
        discard_tip: "Discard recording  Ctrl+Alt+Shift+D".to_owned(),
    };
    let bar = themed!(stage, RecordBarWindow);
    set_face(&bar, &bar_face);
    settle(stage, &bar);
    let size = natural!(stage, bar);
    let (at, overlaps) = place::bar(region, &[monitor], |_| size, true).expect("bar place");
    assert!(overlaps);
    assert_eq!(at.intersect(monitor.work), Some(at));
    stage.lay(&bar, at);
    save_named(stage, &format!("whole-screen-record-{percent}"), kind);
}

fn render_countdown_triplet(stage: &mut Stage, kind: ThemeKind, percent: u32) {
    // Left third: pure white; middle third: pure black; right third: photo-like picture.
    let third = WIDTH / 3;
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let px = if x < third {
                Rgb8Pixel::new(255, 255, 255)
            } else if x < 2 * third {
                Rgb8Pixel::new(0, 0, 0)
            } else {
                photo_pixel(x - 2 * third, y, WIDTH - 2 * third, HEIGHT)
            };
            stage.canvas[(y * WIDTH + x) as usize] = px;
        }
    }
    let monitor = stage.monitor();
    for (idx, (seconds, hint)) in [
        (3u32, "Click to cancel"),
        (2, COUNTDOWN_HINT),
        (1, "Click to cancel"),
    ]
    .into_iter()
    .enumerate()
    {
        let countdown = themed!(stage, CountdownWindow);
        crate::countdown::paint(&countdown, seconds, hint, monitor.dpi, &stage.theme);
        let size = natural!(stage, countdown);
        let col_x = idx as i32 * third as i32 + (third as i32 - size.0 as i32) / 2;
        let col_y = (HEIGHT as i32 - size.1 as i32) / 2;
        // Verify software-rendered buffer has valid premultiplied edges and transparent corners!
        countdown.show().expect("shown");
        let screen = stage.last.borrow().clone().expect("window");
        screen.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: stage.scale,
        });
        screen.set_size(PhysicalSize::new(size.0, size.1));
        slint::platform::update_timers_and_animations();
        let mut buf = vec![PremultipliedRgbaColor::default(); (size.0 * size.1) as usize];
        screen.request_redraw();
        screen.draw_if_needed(|renderer| {
            renderer.render(&mut buf, size.0 as usize);
        });
        assert_eq!(buf[0].alpha, 0, "top-left corner must be transparent");
        assert_eq!(
            buf[buf.len() - 1].alpha,
            0,
            "bottom-right corner must be transparent"
        );
        for px in &buf {
            assert!(
                px.red <= px.alpha && px.green <= px.alpha && px.blue <= px.alpha,
                "invalid premultiplied edge pixel: {px:?}"
            );
        }
        countdown.hide().expect("hidden");
        stage.lay(&countdown, rect(col_x, col_y, size.0, size.1));
    }
    save_named(stage, &format!("countdown-{percent}"), kind);
}

fn render_card_panel(stage: &mut Stage, kind: ThemeKind, percent: u32) {
    stage.clear();
    let monitor = stage.monitor();
    let thumb = sample_desktop_picture(254, 142, [120, 165, 220]);
    let img = super::super::bind::image(&thumb);
    let content = Content {
        headline: "Copied",
        ok: true,
        error: String::new(),
        note: String::new(),
        show_copy: false,
        save_failed: false,
    };
    // Normal card at bottom-right corner using our new corner_place math
    let card = themed!(stage, CardWindow);
    card.set_headline(content.headline.into());
    card.set_ok(content.ok);
    card.set_size_text("1920 \u{d7} 1080".into());
    card.set_thumbnail(img.clone());
    settle(stage, &card);
    let wanted_h = card.get_wanted_height();
    let fitted = picture_height(monitor.work, monitor.dpi, wanted_h, PICTURE_HEIGHT, 0);
    card.set_picture_height(fitted);
    settle(stage, &card);
    let size = stage.size_of(CARD_WIDTH, card.get_wanted_height());
    let at = crate::card::corner_place(monitor.work, monitor.dpi, size, 0);
    let card_rect = rect(at.x, at.y, size.0, size.1);
    assert_eq!(card_rect.intersect(monitor.work), Some(card_rect));
    stage.lay(&card, card_rect);

    // Second card on left showing small-work-area shrunk picture (1920x1080 @ 175% with warnings + note)
    let compact = themed!(stage, CardWindow);
    compact.set_headline("Not saved".into());
    compact.set_ok(false);
    compact.set_save_failed(true);
    compact.set_error("Not saved: the disk is full. The picture is still on the clipboard.".into());
    compact
        .set_note("Copied as PNG only. Some apps can\u{2019}t paste a picture this large.".into());
    compact.set_warnings(slint::ModelRc::new(slint::VecModel::from(vec![
        slint::SharedString::from("Matching was lost along the way."),
        slint::SharedString::from("Some images may not have loaded."),
    ])));
    compact.set_size_text("1920 \u{d7} 1080".into());
    compact.set_thumbnail(img);
    settle(stage, &compact);
    let short_work = rect(0, 0, 1920, 1010);
    let shrunk = picture_height(
        short_work,
        168,
        compact.get_wanted_height(),
        PICTURE_HEIGHT,
        240,
    );
    assert!(shrunk < PICTURE_HEIGHT);
    compact.set_picture_height(shrunk);
    settle(stage, &compact);
    let csize = stage.size_of(CARD_WIDTH, compact.get_wanted_height());
    stage.lay(&compact, rect(24, 24, csize.0, csize.1));
    save_named(stage, &format!("card-{percent}"), kind);
}

fn render_screen_pickers(stage: &mut Stage, kind: ThemeKind, percent: u32) {
    let monitor = stage.monitor();
    let layouts: [(&str, Vec<Monitor>, ScreenPick); 3] = [
        (
            "1mon",
            vec![Monitor {
                bounds: rect(0, 0, 1920, 1080),
                work: rect(0, 0, 1920, 1040),
                dpi: 96,
            }],
            ScreenPick::Monitor(0),
        ),
        (
            "2mon",
            vec![
                Monitor {
                    bounds: rect(0, 0, 1920, 1080),
                    work: rect(0, 0, 1920, 1040),
                    dpi: 96,
                },
                Monitor {
                    bounds: rect(1920, 0, 2560, 1440),
                    work: rect(1920, 0, 2560, 1400),
                    dpi: 144,
                },
            ],
            ScreenPick::Monitor(1),
        ),
        (
            "3mon",
            vec![
                Monitor {
                    bounds: rect(-1920, -240, 1920, 1080),
                    work: rect(-1920, -240, 1920, 1040),
                    dpi: 96,
                },
                Monitor {
                    bounds: rect(0, 0, 1920, 1080),
                    work: rect(0, 0, 1920, 1040),
                    dpi: 144,
                },
                Monitor {
                    bounds: rect(1920, 0, 1920, 1080),
                    work: rect(1920, 0, 1920, 1040),
                    dpi: 96,
                },
            ],
            ScreenPick::Monitor(0),
        ),
    ];
    let tints = [[120, 175, 230], [220, 160, 110], [130, 200, 155]];
    for (tag, monitors, active) in layouts {
        stage.clear();
        // Top strip stays reachable at the top edge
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

        let map = ScreenMap::layout(&monitors, 420.0, 164.0);
        let per_monitor: Vec<Option<Picture>> = map
            .tiles
            .iter()
            .enumerate()
            .map(|(i, _)| Some(sample_desktop_picture(220, 124, tints[i % tints.len()])))
            .collect();
        // Compose the `All screens` preview in the real staggered monitor arrangement (areas on
        // no monitor stay transparent).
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
            let sub = sample_desktop_picture(tw, th, tints[i % tints.len()]);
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
        let all = Picture::new(all_w, all_h, all_bgra);
        let picker = ScreenPicker {
            monitor,
            map,
            active,
            ticked: Vec::new(),
            thumbs: Arc::new(ScreenThumbs { per_monitor, all }),
        };
        let win = themed!(stage, ScreenPickerWindow);
        set_screen_picker(&win, &picker);
        settle(stage, &win);
        let size = natural!(stage, win);
        let at = panel_place(monitor, size);
        assert_eq!(at.intersect(monitor.work), Some(at));
        stage.lay(&win, at);
        save_named(stage, &format!("screen-picker-{tag}-{percent}"), kind);
    }
}

fn render_window_pickers(stage: &mut Stage, kind: ThemeKind, percent: u32) {
    let monitor = stage.monitor();
    let sample_titles = [
        "Very Long Application Window Title That Must Elide Cleanly Without Overflowing The Row — Quarter Four Architecture Specification Review Document (Read-Only)",
        "Visual Studio Code — screen-capture",
        "Firefox — TinyToys Documentation",
        "Windows Terminal — PowerShell",
        "Explorer — D:\\Development\\Project\\TinyToys",
        "Mail — Inbox (12 unread)",
        "Calendar — December 2026",
        "Notes — Release checklist",
        "Spotify — Focus playlist",
        "Calculator",
        "Settings — Display",
        "Task Manager",
        "Slack — #engineering",
        "Figma — Icon set v4",
        "Notepad — scratch.txt",
        "Paint — diagram.png",
        "Photos — DSC_0412.jpg",
        "Clock — Timer",
        "Archived Chat (minimised)",
        "Background Installer (minimised)",
    ];
    let palette = [
        [62, 122, 214],
        [204, 92, 54],
        [52, 152, 108],
        [136, 86, 184],
        [194, 142, 44],
    ];
    let make_entries = |count: usize| -> (Vec<WindowEntry>, HashMap<isize, slint::Image>) {
        let mut entries = Vec::new();
        let mut icons = HashMap::new();
        for (i, title) in sample_titles.iter().take(count).enumerate() {
            let minimized = count > 3 && i >= count - 2 || count == 3 && i == 2;
            let id = (i + 1) as isize;
            entries.push(WindowEntry {
                id,
                pid: (100 + i) as u32,
                title: (*title).to_owned(),
                subtitle: if minimized {
                    "Minimised".to_owned()
                } else {
                    format!(
                        "{} \u{d7} {}",
                        1280 + (i as u32 * 40) % 640,
                        720 + (i as u32 * 30) % 360
                    )
                },
                bounds: rect(100, 100, 1280, 720),
                minimized,
                blocked: false,
            });
            icons.insert(id, sample_icon(palette[i % palette.len()]));
        }
        (entries, icons)
    };

    for (tag, count) in [("3win", 3usize), ("20win", 20usize)] {
        stage.clear();
        let strip = Strip {
            mode: Mode::Window,
            monitor,
            avoid: None,
            has_last: true,
            show_settings: true,
        };
        let strip_win = themed!(stage, StripWindow);
        set_strip(&strip_win, &strip);
        let strip_size = natural!(stage, strip_win);
        stage.lay(&strip_win, place_strip(&strip, strip_size));

        let (entries, icons) = make_entries(count);
        let win = themed!(stage, WindowPickerWindow);
        fill_window_picker(&win, &entries, Some(0), &icons, "");
        let preview_pic = sample_desktop_picture(320, 200, [95, 145, 205]);
        win.set_preview_image(super::super::bind::image(&preview_pic));
        settle(stage, &win);
        let size = natural!(stage, win);
        let at = panel_place(monitor, size);
        assert_eq!(at.intersect(monitor.work), Some(at));
        stage.lay(&win, at);
        save_named(stage, &format!("window-picker-{tag}-{percent}"), kind);
    }
}

fn suite(kind: ThemeKind, scale: f32) {
    let percent = (scale * 100.0).round() as u32;
    let mut stage = new_stage(kind, scale);
    render_whole_screen_recording(&mut stage, kind, percent);
    render_countdown_triplet(&mut stage, kind, percent);
    render_card_panel(&mut stage, kind, percent);
    render_screen_pickers(&mut stage, kind, percent);
    render_window_pickers(&mut stage, kind, percent);
}

#[test]
fn capture_pick_light_100() {
    suite(ThemeKind::Light, 1.0);
}

#[test]
fn capture_pick_dark_100() {
    suite(ThemeKind::Dark, 1.0);
}

#[test]
fn capture_pick_hc_100() {
    suite(ThemeKind::HighContrast, 1.0);
}

#[test]
fn capture_pick_light_150() {
    suite(ThemeKind::Light, 1.5);
}

#[test]
fn capture_pick_dark_150() {
    suite(ThemeKind::Dark, 1.5);
}

#[test]
fn capture_pick_hc_150() {
    suite(ThemeKind::HighContrast, 1.5);
}

#[test]
fn capture_pick_card_125_light() {
    let mut stage = new_stage(ThemeKind::Light, 1.25);
    render_card_panel(&mut stage, ThemeKind::Light, 125);
}

#[test]
fn capture_pick_card_175_light() {
    let mut stage = new_stage(ThemeKind::Light, 1.75);
    render_card_panel(&mut stage, ThemeKind::Light, 175);
}

#[test]
fn capture_pick_card_125_dark() {
    let mut stage = new_stage(ThemeKind::Dark, 1.25);
    render_card_panel(&mut stage, ThemeKind::Dark, 125);
}

#[test]
fn capture_pick_card_175_dark() {
    let mut stage = new_stage(ThemeKind::Dark, 1.75);
    render_card_panel(&mut stage, ThemeKind::Dark, 175);
}
