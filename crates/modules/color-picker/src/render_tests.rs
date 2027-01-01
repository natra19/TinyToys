//! The magnifier and Color details through the real software renderer, into a buffer
//! instead of a screen. `TT_SHOTS=<folder>` also writes them as PNG files.

use std::rc::Rc;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, PhysicalSize, Rgb8Pixel};
use tt_core::color::loupe::{Pixels, SIDE};
use tt_core::settings::ColorFormat;
use tt_core::{Appearance, Rgb};
use tt_win::window_style::{Monitor, Point, Rect};

use crate::details::Details;
use crate::loupe::{Frame, Loupe};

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
    slint::platform::update_timers_and_animations();
    let mut buffer = vec![Rgb8Pixel::default(); (width * height) as usize];
    screen.request_redraw();
    screen.draw_if_needed(|renderer| {
        renderer.render(&mut buffer, width as usize);
    });
    buffer
}

fn save(name: &str, buffer: &[Rgb8Pixel], width: u32, height: u32) {
    let Some(folder) = std::env::var_os("TT_SHOTS") else {
        return;
    };
    let path = std::path::Path::new(&folder).join(format!("color-picker-{name}.png"));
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

/// A different colour for every screen pixel, with two cells off screen.
fn pattern() -> Pixels {
    let mut cells = [None; SIDE * SIDE];
    for (at, cell) in cells.iter_mut().enumerate().skip(2) {
        let (column, row) = (at % SIDE, at / SIDE);
        *cell = Some(Rgb((column * 17) as u8, (row * 17) as u8, 160));
    }
    cells[SIDE * SIDE / 2] = Some(Rgb(47, 111, 235));
    Pixels::new(cells)
}

fn loupe(name: &str, dark: bool, scale: f32, cells: usize, code: ColorFormat) {
    let screen = screen();
    let loupe = Loupe::new(&theme(dark)).expect("a window");
    let bounds = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    let frame = Frame {
        at: Point { x: 10, y: 10 },
        monitor: Monitor {
            work: bounds,
            bounds,
            dpi: (96.0 * scale) as u32,
        },
        pixels: pattern(),
    };
    loupe.show(&frame, cells, code).expect("shown");
    let (width, height) = ((208.0 * scale) as u32, (236.0 * scale) as u32);
    let drawn = draw(&screen, scale, width, height);
    save(name, &drawn, width, height);

    // the picture reaches the screen pixel for pixel
    let picture = loupe.window().get_picture().to_rgb8().expect("pixels");
    let side = picture.width() as usize;
    let corner = (8.0 * scale) as usize;
    for row in 0..side {
        let start = (row + corner) * width as usize + corner;
        assert_eq!(
            &drawn[start..start + side],
            &picture.as_slice()[row * side..(row + 1) * side],
            "row {row} at {scale}"
        );
    }
}

#[test]
fn loupe_light() {
    loupe("loupe-light", false, 1.0, 9, ColorFormat::Hex);
}

#[test]
fn loupe_dark_at_125_percent_with_the_longest_code() {
    loupe("loupe-dark-125", true, 1.25, 15, ColorFormat::Oklch);
}

#[test]
fn loupe_at_150_percent() {
    loupe("loupe-light-150", false, 1.5, 5, ColorFormat::Rgb);
}

fn details(name: &str, dark: bool, color: Rgb) {
    let screen = screen();
    let details = Details::new(color, &theme(dark), |_| {}).expect("a window");
    details.window().show().expect("shown");
    details.window().invoke_grab_focus();
    let drawn = draw(&screen, 1.0, 340, 256);
    save(name, &drawn, 340, 256);
}

#[test]
fn details_light() {
    details("details-light", false, Rgb(47, 111, 235));
}

#[test]
fn details_dark() {
    details("details-dark", true, Rgb(47, 111, 235));
}

#[test]
fn details_longest_text_light() {
    details("details-longest-light", false, Rgb(254, 100, 255));
}

#[test]
fn details_longest_text_dark() {
    details("details-longest-dark", true, Rgb(254, 100, 255));
}
