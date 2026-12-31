//! The card and the preview through the real software renderer, into a buffer instead of a
//! screen. `TT_SHOTS=<folder>` also writes them as PNG files.

use std::rc::Rc;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, PhysicalSize, Rgb8Pixel};
use tt_core::capture::names::Stamp;
use tt_core::capture::stitch::{Doubt, Mark, Warnings};
use tt_core::capture::{Picture, Rect};
use tt_core::{Appearance, Rgb};

use super::{Held, THUMBNAIL};
use crate::annotate::Prefs;
use crate::card::{Card, Outcome};
use crate::preview::Preview;
use crate::shot::{Place, Shot};

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

fn screen() -> Rc<MinimalSoftwareWindow> {
    let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(screen.clone()))).expect("a new thread");
    screen
}

fn draw(screen: &MinimalSoftwareWindow, scale: f32, width: u32, height: u32) -> Vec<Rgb8Pixel> {
    screen.dispatch_event(WindowEvent::ScaleFactorChanged {
        scale_factor: scale,
    });
    screen.set_size(PhysicalSize::new(width, height));
    let mut buffer = vec![Rgb8Pixel::default(); (width * height) as usize];
    // twice: what the first layout reports is painted in the second
    for _ in 0..2 {
        slint::platform::update_timers_and_animations();
        screen.request_redraw();
        screen.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, width as usize);
        });
    }
    buffer
}

fn save(name: &str, buffer: &[Rgb8Pixel], width: u32, height: u32) {
    let Some(folder) = std::env::var_os("TT_SHOTS") else {
        return;
    };
    let path = std::path::Path::new(&folder).join(format!("{name}.png"));
    let file = std::fs::File::create(path).expect("file");
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = buffer.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    let mut writer = encoder.write_header().expect("header");
    writer.write_image_data(&bytes).expect("pixels");
}

fn theme(dark: bool) -> Appearance {
    Appearance {
        dark,
        accent: Rgb(0, 95, 184),
        high_contrast: None,
    }
}

/// A page of headings, lines and coloured panels: nothing real.
fn page(width: u32, height: u32) -> Picture {
    let mut bgra = vec![255; (width * height * 4) as usize];
    let mut fill = |x: u32, y: u32, w: u32, h: u32, rgb: [u8; 3]| {
        for row in y..(y + h).min(height) {
            for column in x..(x + w).min(width) {
                let at = ((row * width + column) * 4) as usize;
                bgra[at..at + 3].copy_from_slice(&[rgb[2], rgb[1], rgb[0]]);
            }
        }
    };
    let margin = width / 16;
    let inner = width - 2 * margin;
    let panels = [[207, 224, 214], [241, 223, 194], [214, 220, 240]];
    for (block, top) in (0..height).step_by(420).enumerate() {
        fill(margin, top + 30, inner / 2, 26, [34, 38, 46]);
        for line in 0..4 {
            let short = if line == 3 { inner / 3 } else { 0 };
            fill(
                margin,
                top + 80 + line * 24,
                inner - short,
                10,
                [120, 128, 140],
            );
        }
        for i in 0..3 {
            let third = inner / 3;
            fill(
                margin + i * third,
                top + 200,
                third - 16,
                150,
                panels[(i as usize + block) % 3],
            );
        }
    }
    Picture::new(width, height, bgra).expect("size matches")
}

fn shot(picture: Picture) -> Shot {
    let stamp = Stamp {
        year: 2026,
        month: 12,
        day: 29,
        hour: 14,
        minute: 20,
        second: 5,
    };
    let place = Place {
        work: Rect::from_edges(0, 0, 1920, 1040),
        dpi: 96,
    };
    Shot::new(picture, stamp, place).expect("a picture")
}

/// Nothing but the background lies between the card's border and its 8 px margin.
fn assert_within_margins(name: &str, buffer: &[Rgb8Pixel], width: u32, height: u32) {
    let at = |x: u32, y: u32| buffer[(y * width + x) as usize];
    let background = at(3, 3);
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            let margin = x < 7 || x >= width - 7 || y < 7 || y >= height - 7;
            assert!(
                !margin || at(x, y) == background,
                "{name}: something at {x}, {y}"
            );
        }
    }
}

fn card(name: &str, dark: bool, outcome: Outcome, warned: bool) {
    let screen = screen();
    let mut shot = shot(page(720, 420));
    if warned {
        shot.warnings = Warnings {
            lost: true,
            images_missing: true,
            ..Warnings::default()
        };
        shot.marks = vec![Mark {
            top: 10,
            bottom: 40,
            doubt: Doubt::AfterLoss,
        }];
    }
    let place = shot.place;
    let mut held = Held::new(shot);
    held.outcome = outcome;
    assert_eq!(held.thumbnail_size(), THUMBNAIL);
    let card = Card::new(place, &theme(dark), |_| {}).expect("a window");
    card.update(held.face());
    card.window().show().expect("shown");
    draw(&screen, 1.0, 272, 400);
    let height = card.window().get_wanted_height().ceil() as u32;
    let drawn = draw(&screen, 1.0, 272, height);
    assert_within_margins(name, &drawn, 272, height);
    save(name, &drawn, 272, height);
}

fn both(name: &str, outcome: Outcome, warned: bool, dark: bool) {
    let shade = if dark { "dark" } else { "light" };
    card(&format!("card-{name}-{shade}"), dark, outcome, warned);
}

fn copied() -> Outcome {
    Outcome {
        copied: Some(tt_win::image_clip::Copied::PngAndBitmap),
        ..Outcome::default()
    }
}

fn saved() -> Outcome {
    Outcome {
        saved: true,
        ..Outcome::default()
    }
}

fn disk_full() -> Outcome {
    Outcome {
        save_failed: Some(super::Failure::DiskFull),
        ..copied()
    }
}

fn not_copied() -> Outcome {
    Outcome {
        copy_failed: Some(super::Failure::ClipboardBusy),
        ..Outcome::default()
    }
}

/// Nothing is on the clipboard and the file failed: Copy, Choose folder and Edit.
fn not_saved() -> Outcome {
    Outcome {
        save_failed: Some(super::Failure::Folder),
        ..Outcome::default()
    }
}

fn png_only() -> Outcome {
    Outcome {
        copied: Some(tt_win::image_clip::Copied::PngOnly),
        ..Outcome::default()
    }
}

macro_rules! cards {
    ($($test:ident: $name:literal, $outcome:expr, $warned:literal, $dark:literal;)*) => {$(
        #[test]
        fn $test() {
            both($name, $outcome, $warned, $dark);
        }
    )*};
}

cards! {
    card_normal_light: "normal", copied(), false, false;
    card_normal_dark: "normal", copied(), false, true;
    card_saved_light: "saved", saved(), false, false;
    card_saved_dark: "saved", saved(), false, true;
    card_error_light: "error", disk_full(), false, false;
    card_error_dark: "error", disk_full(), false, true;
    card_warning_light: "warning", copied(), true, false;
    card_warning_dark: "warning", copied(), true, true;
    card_captured_light: "captured", Outcome::default(), false, false;
    card_captured_dark: "captured", Outcome::default(), false, true;
    card_not_copied_light: "not-copied", not_copied(), false, false;
    card_not_copied_dark: "not-copied", not_copied(), false, true;
    card_not_saved_light: "not-saved", not_saved(), false, false;
    card_not_saved_dark: "not-saved", not_saved(), false, true;
    card_png_only_light: "png-only", png_only(), true, false;
    card_png_only_dark: "png-only", png_only(), true, true;
}

fn preview(name: &str, dark: bool, mut shot: Shot, long: bool, size: (u32, u32)) {
    let screen = screen();
    if long {
        shot.long = true;
        shot.warnings = Warnings {
            lost: true,
            ..Warnings::default()
        };
        shot.marks = [900, 9000, 21_000]
            .map(|top| Mark {
                top,
                bottom: top + 120,
                doubt: Doubt::AfterLoss,
            })
            .to_vec();
    }
    let preview = Preview::new(shot, &theme(dark), Prefs::default(), |_| {}).expect("a window");
    preview.window().show().expect("shown");
    preview.window().invoke_grab_focus();
    preview.set_status("Copied to the clipboard", false);
    draw(&screen, 1.0, size.0, size.1);
    preview.refresh();
    if long {
        preview.window().invoke_next_mark(false);
    }
    let drawn = draw(&screen, 1.0, size.0, size.1);
    assert!(preview.view().canvas.0 > 0, "the canvas has a size");
    let shade = if dark { "dark" } else { "light" };
    save(&format!("preview-{name}-{shade}"), &drawn, size.0, size.1);
}

#[test]
fn preview_short_light() {
    preview("short", false, shot(page(720, 420)), false, (900, 650));
}

#[test]
fn preview_short_dark() {
    preview("short", true, shot(page(720, 420)), false, (900, 650));
}

#[test]
fn preview_long_light() {
    preview("long", false, shot(page(1210, 30_000)), true, (900, 650));
}

#[test]
fn preview_long_dark() {
    preview("long", true, shot(page(1210, 30_000)), true, (900, 650));
}

#[test]
fn preview_narrow_light() {
    preview("narrow", false, shot(page(1210, 6000)), true, (800, 480));
}

#[test]
fn preview_narrow_dark() {
    preview("narrow", true, shot(page(1210, 6000)), true, (800, 480));
}

/// The preview at 400 % paints only what is seen, and lays nothing where the renderer cannot
/// go: the picture is 120,000 screen pixels long.
#[test]
fn a_long_capture_at_400_percent_is_drawn() {
    let screen = screen();
    let shot = shot(page(1210, 30_000));
    let preview = Preview::new(shot, &theme(false), Prefs::default(), |_| {}).expect("a window");
    preview.window().show().expect("shown");
    preview.window().invoke_grab_focus();
    draw(&screen, 1.0, 900, 650);
    preview.refresh();
    preview.window().invoke_actual();
    for _ in 0..20 {
        preview.window().invoke_zoom_step(1);
    }
    assert_eq!(preview.window().get_zoom_text(), "400%");
    preview.window().invoke_act("tool-crop".into());
    preview.window().invoke_to_end(true);
    draw(&screen, 1.0, 900, 650);
    let window = preview.window();
    assert!(window.get_picture_width() <= 900.0 && window.get_picture_height() <= 650.0);
    let frame = slint::Model::row_data(&window.get_crop_frames(), 0).expect("cropping");
    assert!(
        frame.y >= -16_000.0 && frame.height <= 32_000.0,
        "{}",
        frame.height
    );
}

/// A state of the preview while drawing or cropping.
fn editing(name: &str, dark: bool, long: bool, act: impl FnOnce(&Preview)) {
    let screen = screen();
    let picture = if long {
        page(1920, 30_000)
    } else {
        page(720, 420)
    };
    let preview =
        Preview::new(shot(picture), &theme(dark), Prefs::default(), |_| {}).expect("a window");
    preview.window().show().expect("shown");
    preview.window().invoke_grab_focus();
    draw(&screen, 1.0, 900, 650);
    preview.refresh();
    act(&preview);
    let drawn = draw(&screen, 1.0, 900, 650);
    let shade = if dark { "dark" } else { "light" };
    save(&format!("edit-{name}-{shade}"), &drawn, 900, 650);
}

fn drag(preview: &Preview, from: (f32, f32), to: (f32, f32)) {
    preview.window().invoke_pointer(0, from.0, from.1);
    preview.window().invoke_pointer(1, to.0, to.1);
    preview.window().invoke_pointer(2, to.0, to.1);
}

fn act(preview: &Preview, id: &str) {
    preview.window().invoke_act(id.into());
}

fn some_drawings(preview: &Preview) {
    act(preview, "tool-arrow");
    drag(preview, (330.0, 260.0), (180.0, 150.0));
    act(preview, "tool-box");
    drag(preview, (80.0, 180.0), (260.0, 300.0));
    act(preview, "tool-highlight");
    drag(preview, (60.0, 60.0), (300.0, 80.0));
    act(preview, "tool-hide");
    drag(preview, (350.0, 200.0), (500.0, 250.0));
    act(preview, "hide-pixelate");
    drag(preview, (350.0, 280.0), (500.0, 330.0));
    act(preview, "tool-number");
    drag(preview, (340.0, 120.0), (340.0, 120.0));
}

fn annotating(dark: bool, long: bool) {
    let name = if long {
        "annotate-long"
    } else {
        "annotate-short"
    };
    editing(name, dark, long, |preview| {
        if long {
            preview.window().invoke_page(1);
            preview.window().invoke_page(1);
        }
        some_drawings(preview);
        // a selected box shows its grips
        act(preview, "tool-select");
        drag(preview, (80.0, 240.0), (80.0, 240.0));
    });
}

fn typing(dark: bool) {
    editing("text", dark, false, |preview| {
        act(preview, "tool-text");
        drag(preview, (80.0, 150.0), (80.0, 150.0));
        preview
            .window()
            .invoke_typed("\u{110}\u{1eb7}t ch\u{1ed7} th\u{1ee9} S\u{e1}u\nd\u{f2}ng hai".into());
        act(preview, "text-done");
        // open again: the box holds what was typed
        drag(preview, (84.0, 154.0), (84.0, 154.0));
        assert_eq!(slint::Model::row_count(&preview.window().get_texts()), 1);
    });
}

fn cropping(dark: bool, long: bool) {
    let name = if long { "crop-long" } else { "crop-short" };
    editing(name, dark, long, |preview| {
        act(preview, "tool-crop");
        drag(preview, (14.0, 14.0), (110.0, 90.0));
        preview.window().invoke_key("\u{f702}".into(), true, true);
    });
}

fn asking(dark: bool) {
    editing("discard", dark, false, |preview| {
        some_drawings(preview);
        preview.window().invoke_dismiss();
        assert!(preview.window().get_confirm());
    });
}

macro_rules! edits {
    ($($test:ident: $call:expr;)*) => {$(
        #[test]
        fn $test() {
            $call;
        }
    )*};
}

edits! {
    edit_short_light: annotating(false, false);
    edit_short_dark: annotating(true, false);
    edit_long_light: annotating(false, true);
    edit_long_dark: annotating(true, true);
    edit_text_light: typing(false);
    edit_text_dark: typing(true);
    edit_crop_light: cropping(false, false);
    edit_crop_dark: cropping(true, false);
    edit_crop_long_light: cropping(false, true);
    edit_discard_light: asking(false);
    edit_discard_dark: asking(true);
}

mod edit_window;
mod extras;

fn preview_popup(name: &str, id: &str, dark: bool) {
    let screen = screen();
    let shot = shot(page(720, 420));
    let preview = Preview::new(shot, &theme(dark), Prefs::default(), |_| {}).expect("a window");
    preview.window().show().expect("shown");
    preview.window().invoke_grab_focus();
    draw(&screen, 1.0, 800, 480);
    preview.window().invoke_act(id.into());
    preview.refresh();
    let drawn = draw(&screen, 1.0, 800, 480);
    let shade = if dark { "dark" } else { "light" };
    save(&format!("preview-{name}-{shade}"), &drawn, 800, 480);
}

#[test]
fn preview_styles_popup() {
    preview_popup("styles", "styles", false);
}

#[test]
fn preview_colour_popup() {
    preview_popup("colour", "custom", true);
}
