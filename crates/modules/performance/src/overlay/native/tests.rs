//! The panel through the software renderer, into a buffer. `TT_SHOTS=<folder>` also writes
//! the pictures as `overlay-*.png`. All values are made up. The real window is tested in
//! `tests/overlay_window.rs`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, PhysicalSize, Rgb8Pixel};
use tt_core::settings::{Overlay, OverlayLayout, OverlaySize};

use super::{Shown, State, create, draw};
use crate::overlay::{Content, Metric, OverlayEvent, State as Reading, Value, compose};
use crate::ui::OverlayPanel;

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

#[derive(Clone, Copy)]
enum Data {
    Values,
    Wide,
    Missing,
    Nothing,
}

fn content(layout: OverlayLayout, size: OverlaySize, data: Data) -> Content {
    let settings = Overlay {
        layout,
        size,
        ..Overlay::default()
    };
    let metrics = [
        (Metric::Cpu, "CPU", "34%", "100%"),
        (Metric::Gpu, "GPU", "61%", "100%"),
        (Metric::GpuTemp, "GPU temp", "67°C", "100°C"),
        (Metric::Ram, "RAM", "9.2 GB", "128.0 GB"),
        (
            Metric::Net,
            "Net",
            "↓ 12 Mbps ↑ 1 Mbps",
            "↓ 9999 Mbps ↑ 9999 Mbps",
        ),
    ];
    let states: Vec<(Metric, Reading)> = metrics
        .into_iter()
        .map(|(metric, label, usual, wide)| {
            let value = |text: &str| Value {
                label,
                text: text.to_owned(),
            };
            let state = match data {
                Data::Values => Reading::Value(value(usual)),
                Data::Wide => Reading::Value(value(wide)),
                Data::Missing => Reading::Missing(label),
                Data::Nothing => Reading::Unavailable("made up"),
            };
            (metric, state)
        })
        .collect();
    compose(&settings, &states)
}

struct Screen {
    window: Rc<MinimalSoftwareWindow>,
    ui: OverlayPanel,
    scale: f32,
}

impl Screen {
    fn new(scale: f32) -> Self {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(window.clone()))).expect("a new thread");
        let ui = OverlayPanel::new().expect("panel");
        window.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
        ui.show().expect("show");
        Self { window, ui, scale }
    }

    fn render(&self, logical: (f32, f32)) -> (Vec<Rgb8Pixel>, PhysicalSize) {
        let size = PhysicalSize::new(
            (logical.0 * self.scale).round() as u32,
            (logical.1 * self.scale).round() as u32,
        );
        self.window.set_size(size);
        let mut buffer = vec![Rgb8Pixel::default(); (size.width * size.height) as usize];
        self.window.request_redraw();
        let drawn = self.window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, size.width as usize);
        });
        assert!(drawn);
        (buffer, size)
    }

    /// Draws `content`; returns the logical size and writes the picture.
    fn shot(&self, name: &str, content: &Content) -> (f32, f32) {
        // the first drawing brings the repeated items up to date, as in the real window
        self.render(draw(&self.ui, content));
        let logical = draw(&self.ui, content);
        let (buffer, size) = self.render(logical);
        // the panel colour in the corner, and something drawn on it
        assert_eq!((buffer[0].r, buffer[0].g, buffer[0].b), (0x14, 0x16, 0x1a));
        assert!(buffer.iter().any(|p| p.g > 0xd0), "no text in {name}");
        save(name, &buffer, size);
        logical
    }
}

fn save(name: &str, buffer: &[Rgb8Pixel], size: PhysicalSize) {
    let Some(folder) = std::env::var_os("TT_SHOTS") else {
        return;
    };
    let path = std::path::Path::new(&folder).join(format!("overlay-{name}.png"));
    let file = std::fs::File::create(path).expect("file");
    let mut encoder = png::Encoder::new(file, size.width, size.height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = buffer.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    let mut writer = encoder.write_header().expect("header");
    writer.write_image_data(&bytes).expect("pixels");
}

fn every_picture(scale: f32, percent: u32) {
    let screen = Screen::new(scale);
    let sizes = [
        ("small", OverlaySize::Small),
        ("medium", OverlaySize::Medium),
        ("large", OverlaySize::Large),
    ];
    for (layout_name, layout) in [
        ("compact", OverlayLayout::Compact),
        ("expanded", OverlayLayout::Expanded),
    ] {
        for (size_name, size) in sizes {
            let name = |data: &str| format!("{layout_name}-{size_name}-{data}-{percent}");
            let usual = screen.shot(&name("values"), &content(layout, size, Data::Values));
            let wide = screen.shot(&name("wide"), &content(layout, size, Data::Wide));
            let missing = screen.shot(&name("na"), &content(layout, size, Data::Missing));
            // fields keep their width, so nothing jumps
            assert_eq!(usual, wide, "{layout_name} {size_name}");
            assert!((missing.1 - usual.1).abs() < f32::EPSILON);
            screen.shot(&name("nodata"), &content(layout, size, Data::Nothing));
        }
    }
}

#[test]
fn draws_at_100_percent_without_jumping() {
    every_picture(1.0, 100);
}

#[test]
fn draws_at_150_percent_without_jumping() {
    every_picture(1.5, 150);
}

/// A panel without a native window, as after a setup that could not finish.
#[test]
fn a_window_that_cannot_be_set_up_goes_and_says_so() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(window))).expect("a new thread");
    let events: Rc<RefCell<Vec<OverlayEvent>>> = Rc::default();
    let log = events.clone();
    let state = State {
        report: Rc::new(move |event| log.borrow_mut().push(event)),
        shown: RefCell::default(),
        at: Cell::new(None),
        opacity: Cell::new(85),
    };
    let ui = OverlayPanel::new().expect("panel");
    *state.shown.borrow_mut() = Some(Shown { style: None, ui });

    state.made();

    assert!(state.shown.borrow().is_none());
    assert_eq!(*events.borrow(), [OverlayEvent::Failed]);
    // without an event loop the setup cannot even be started
    let nothing = content(OverlayLayout::Compact, OverlaySize::Medium, Data::Nothing);
    assert!(create(0, &state, &nothing).is_err());
}
