//! The window through the real software renderer. `TT_SHOTS=<folder>` also writes them as
//! PNG files. Synthetic files only.

use std::rc::Rc;
use std::sync::Arc;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{LogicalPosition, PhysicalSize, Rgb8Pixel};
use tt_core::capture::Rect;
use tt_core::{Appearance, Rgb};

use super::super::items::Folders;
use super::super::window::{Library, Setup};
use super::super::worker::Worker;
use super::{FakeDisk, Item, at, item};
use crate::output::pump;
use crate::shot::Place;

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

struct Stage {
    screen: Rc<MinimalSoftwareWindow>,
    library: Library,
    scale: f32,
    width: u32,
    height: u32,
    shade: &'static str,
}

fn files() -> Vec<Item> {
    let mut files = vec![
        item("Screenshot 2026-12-31 142005.png", at(12, 31, 14, 20)),
        item("Recording 2026-12-31 120301.mp4", at(12, 31, 12, 3)),
        item("tall panel.png", at(12, 31, 11, 47)),
        item("How to export.gif", at(12, 31, 10, 2)),
        item("broken.png", at(12, 31, 9, 15)),
        item("Invoice table.png", at(12, 30, 17, 41)),
        item(
            "A very long name for a capture of the settings page.png",
            at(12, 30, 9, 0),
        ),
    ];
    for i in 0..12 {
        files.push(item(
            &format!("Screenshot {i:02}.png"),
            at(12, 28, 16, 30 - i),
        ));
    }
    files
}

impl Stage {
    fn new(disk: FakeDisk, dark: bool, scale: f32, size: (u32, u32)) -> Self {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(screen.clone()))).expect("a new thread");
        let setup = Setup {
            folders: Folders {
                screenshots: Some(r"C:\fake".into()),
                recordings: None,
            },
            disk: Arc::new(disk),
            threaded: false,
        };
        let appearance = Appearance {
            dark,
            accent: Rgb(0, 95, 184),
            high_contrast: None,
        };
        let library = Library::new(setup, &appearance, |_| {}).expect("a window");
        screen.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
        let (width, height) = (
            (size.0 as f32 * scale).round() as u32,
            (size.1 as f32 * scale).round() as u32,
        );
        screen.set_size(PhysicalSize::new(width, height));
        let place = Place {
            work: Rect::default(),
            dpi: 96,
        };
        library.show(&appearance, place).expect("shown");
        screen.dispatch_event(WindowEvent::WindowActiveChanged(true));
        let stage = Self {
            screen,
            library,
            scale,
            width,
            height,
            shade: if dark { "dark" } else { "light" },
        };
        stage.draw();
        stage.library.inner().relayout();
        stage.draw();
        stage
    }

    fn settle(&self) {
        loop {
            let inner = self.library.inner();
            let worked = inner
                .worker
                .borrow()
                .as_ref()
                .is_some_and(Worker::run_waiting);
            pump();
            if !worked {
                return;
            }
        }
    }

    fn draw(&self) -> Vec<Rgb8Pixel> {
        let mut buffer = vec![Rgb8Pixel::default(); (self.width * self.height) as usize];
        for _ in 0..3 {
            self.settle();
            slint::platform::update_timers_and_animations();
            self.screen.request_redraw();
            self.screen.draw_if_needed(|renderer| {
                renderer.render(&mut buffer, self.width as usize);
            });
        }
        buffer
    }

    fn pointer(&self, x: f32, y: f32, button: Option<PointerEventButton>) {
        let position = LogicalPosition::new(x, y);
        self.screen
            .dispatch_event(WindowEvent::PointerMoved { position });
        if let Some(button) = button {
            self.screen
                .dispatch_event(WindowEvent::PointerPressed { position, button });
            self.screen
                .dispatch_event(WindowEvent::PointerReleased { position, button });
        }
    }

    fn save(&self, name: &str) {
        let buffer = self.draw();
        let Some(folder) = std::env::var_os("TT_SHOTS") else {
            return;
        };
        let percent = (self.scale * 100.0) as u32;
        let file = format!("{name}-{}-{percent}.png", self.shade);
        let file = std::fs::File::create(std::path::Path::new(&folder).join(file)).expect("file");
        let mut encoder = png::Encoder::new(file, self.width, self.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let bytes: Vec<u8> = buffer.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        let mut writer = encoder.write_header().expect("header");
        writer.write_image_data(&bytes).expect("pixels");
    }
}

const WHOLE: (u32, u32) = (980, 680);
const SMALL: (u32, u32) = (640, 440);

fn usual(dark: bool, scale: f32, size: (u32, u32)) -> Stage {
    Stage::new(FakeDisk::with(files()), dark, scale, size)
}

fn normal(dark: bool, scale: f32) {
    let stage = usual(dark, scale, WHOLE);
    stage.save("normal");
    // the second tile
    stage.pointer(300.0, 150.0, None);
    stage.save("hover");
    stage.pointer(300.0, 150.0, Some(PointerEventButton::Right));
    stage.save("menu");
}

#[test]
fn normal_hover_and_menu_light() {
    normal(false, 1.0);
}

#[test]
fn normal_hover_and_menu_dark() {
    normal(true, 1.0);
}

#[test]
fn normal_hover_and_menu_light_125() {
    normal(false, 1.25);
}

#[test]
fn normal_hover_and_menu_dark_125() {
    normal(true, 1.25);
}

fn selection(dark: bool, size: (u32, u32), name: &str, scale: f32) {
    let stage = usual(dark, scale, size);
    let inner = stage.library.inner();
    inner.check(0, false);
    inner.check(1, false);
    inner.check(2, false);
    stage.save(name);
}

#[test]
fn selection_light() {
    selection(false, WHOLE, "selection", 1.0);
}

#[test]
fn selection_dark() {
    selection(true, WHOLE, "selection", 1.0);
}

#[test]
fn smallest_selection_light_125() {
    selection(false, SMALL, "smallest-selection", 1.25);
}

fn rename(dark: bool) {
    let stage = usual(dark, 1.0, WHOLE);
    let inner = stage.library.inner();
    inner.open_menu(0, (100.0, 100.0));
    inner.picked("rename");
    inner.ui.set_menu_open(false);
    stage.draw();
    inner.rename("a:b");
    stage.save("rename");
}

#[test]
fn rename_light() {
    rename(false);
}

#[test]
fn rename_dark() {
    rename(true);
}

fn states(dark: bool, scale: f32, size: (u32, u32), name: &str) {
    let stage = Stage::new(FakeDisk::default(), dark, scale, size);
    stage.save(&format!("{name}-empty"));
}

#[test]
fn empty_light() {
    states(false, 1.0, WHOLE, "state");
}

#[test]
fn empty_dark() {
    states(true, 1.0, WHOLE, "state");
}

#[test]
fn empty_smallest_125() {
    states(false, 1.25, SMALL, "smallest");
}

fn no_result(dark: bool) {
    let stage = usual(dark, 1.0, WHOLE);
    stage.library.inner().search("nothing here");
    stage.save("no-result");
}

#[test]
fn no_result_light() {
    no_result(false);
}

#[test]
fn no_result_dark() {
    no_result(true);
}

fn question(dark: bool, scale: f32, size: (u32, u32), name: &str) {
    let stage = usual(dark, scale, size);
    let inner = stage.library.inner();
    inner.check(0, false);
    inner.check(1, false);
    inner.delete();
    stage.save(&format!("{name}-question"));
}

#[test]
fn question_light() {
    question(false, 1.0, WHOLE, "normal");
}

#[test]
fn question_smallest_dark() {
    question(true, 1.0, SMALL, "smallest");
}

#[test]
fn question_smallest_light_125() {
    question(false, 1.25, SMALL, "smallest");
}
