//! The panel through the software renderer, into a buffer. `TT_SHOTS=<folder>` also writes
//! the pictures as `overlay-*.png`. All values are made up. The real window is tested in
//! `tests/overlay_window.rs`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, PhysicalSize};
use tt_core::settings::{
    Overlay, OverlayAccent, OverlayBackground, OverlayGraphStyle, OverlayLabels, OverlayLayout,
    OverlaySize,
};

use super::{Shown, State, Surroundings, create, draw};
use crate::overlay::{
    Content, History, Metric, OverlayEvent, State as Reading, Value, compose_with, example_text,
};
use crate::ui::OverlayPanel;

/// The first adapter is the panel's; the text probe gets one of its own.
struct Headless(Rc<MinimalSoftwareWindow>, Cell<bool>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(if self.1.replace(true) {
            MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer)
        } else {
            self.0.clone()
        })
    }
}

fn headless() -> Rc<MinimalSoftwareWindow> {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let platform = Headless(window.clone(), Cell::new(false));
    slint::platform::set_platform(Box::new(platform)).expect("a new thread");
    window
}

#[derive(Clone, Copy, PartialEq)]
enum Data {
    Values,
    Wide,
    Missing,
    Nothing,
}

fn content(settings: &Overlay, count: usize, data: Data) -> Content {
    // the order of a new install
    let states: Vec<(Metric, Reading)> = Overlay::default()
        .order
        .iter()
        .filter_map(|id| Metric::from_id(id))
        .take(count)
        .map(|metric| {
            let value = |text: &str| Value::plain(metric.label(), text.to_owned());
            let state = match data {
                Data::Values => Reading::Value(value(example_text(metric))),
                Data::Wide => Reading::Value(value(metric.widest(false))),
                Data::Missing => Reading::Missing(metric.label()),
                Data::Nothing => Reading::Unavailable("made up"),
            };
            (metric, state)
        })
        .collect();
    compose_with(settings, &states, Some(&History::synthetic()), false)
}

/// Sky over ground: a bright or a dark road, to judge ink without a panel.
fn scene_pixel(bright: bool, y: u32, height: u32) -> [u8; 3] {
    let top = y * 2 < height;
    match (bright, top) {
        (true, true) => [0xF4, 0xF9, 0xFF],
        (true, false) => [0xC9, 0xDA, 0xE6],
        (false, true) => [0x0B, 0x12, 0x2A],
        (false, false) => [0x26, 0x2C, 0x44],
    }
}

struct Screen {
    window: Rc<MinimalSoftwareWindow>,
    ui: OverlayPanel,
    scale: f32,
}

impl Screen {
    fn new(scale: f32) -> Self {
        let window = headless();
        let ui = OverlayPanel::new().expect("panel");
        window.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
        ui.show().expect("show");
        Self { window, ui, scale }
    }

    fn render(&self, logical: (f32, f32)) -> (Vec<PremultipliedRgbaColor>, PhysicalSize) {
        let size = PhysicalSize::new(
            (logical.0 * self.scale).round() as u32,
            (logical.1 * self.scale).round() as u32,
        );
        self.window.set_size(size);
        let mut buffer =
            vec![PremultipliedRgbaColor::default(); (size.width * size.height) as usize];
        self.window.request_redraw();
        let drawn = self.window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, size.width as usize);
        });
        assert!(drawn);
        (buffer, size)
    }

    /// Draws `content` and writes it as Windows would put it over a scene. Returns the
    /// logical size and the pixels.
    fn shot(&self, name: &str, content: &Content) -> ((f32, f32), Vec<PremultipliedRgbaColor>) {
        let around = Surroundings::default();
        // the first drawing brings the repeated items up to date, as in the real window
        self.render(draw(&self.ui, content, around));
        let logical = draw(&self.ui, content, around);
        let (buffer, size) = self.render(logical);
        assert!(
            buffer.iter().any(|p| p.alpha == 255),
            "nothing drawn in {name}"
        );
        for (bright, scene) in [(false, "dark"), (true, "bright")] {
            save(&format!("{name}-{scene}"), &buffer, size, bright);
        }
        (logical, buffer)
    }
}

fn save(name: &str, buffer: &[PremultipliedRgbaColor], size: PhysicalSize, bright: bool) {
    let Some(folder) = std::env::var_os("TT_SHOTS") else {
        return;
    };
    let path = std::path::Path::new(&folder).join(format!("overlay-{name}.png"));
    let file = std::fs::File::create(path).expect("file");
    let pad = 12;
    let (width, height) = (size.width + 2 * pad, size.height + 2 * pad);
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut bytes = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        for x in 0..width {
            let under = scene_pixel(bright, y, height);
            let inside =
                (pad..pad + size.width).contains(&x) && (pad..pad + size.height).contains(&y);
            let pixel = if inside {
                let p = buffer[((y - pad) * size.width + x - pad) as usize];
                let over = |ink: u8, ground: u8| {
                    let left = u16::from(ground) * u16::from(255 - p.alpha) / 255;
                    (u16::from(ink) + left).min(255) as u8
                };
                [
                    over(p.red, under[0]),
                    over(p.green, under[1]),
                    over(p.blue, under[2]),
                ]
            } else {
                under
            };
            bytes.extend(pixel);
        }
    }
    let mut writer = encoder.write_header().expect("header");
    writer.write_image_data(&bytes).expect("pixels");
}

const LAYOUTS: [(&str, OverlayLayout); 4] = [
    ("strip", OverlayLayout::Compact),
    ("column", OverlayLayout::Expanded),
    ("traces", OverlayLayout::Traces),
    ("solo", OverlayLayout::Solo),
];

fn every_picture(scale: f32, percent: u32) {
    let screen = Screen::new(scale);
    for (layout_name, layout) in LAYOUTS {
        for (ground, background) in [
            ("panel", OverlayBackground::Panel),
            ("faint", OverlayBackground::Faint),
            ("none", OverlayBackground::None),
        ] {
            let settings = Overlay {
                layout,
                background,
                ..Overlay::default()
            };
            let name = |data: &str| format!("{layout_name}-{ground}-{data}-{percent}");
            let (usual, pixels) =
                screen.shot(&name("values"), &content(&settings, 5, Data::Values));
            let (wide, _) = screen.shot(&name("wide"), &content(&settings, 5, Data::Wide));
            let (missing, _) = screen.shot(&name("na"), &content(&settings, 5, Data::Missing));
            // fields keep their width, so nothing jumps
            assert_eq!(usual, wide, "{layout_name}");
            assert_eq!(usual, missing, "{layout_name}");
            screen.shot(&name("nodata"), &content(&settings, 5, Data::Nothing));
            // between the rounded corner and the first reading is only the ground
            let row = (usual.0 * scale).round() as usize;
            let edge = pixels[row * (usual.1 * scale / 2.0) as usize + 2];
            match background {
                OverlayBackground::Panel => assert_eq!(edge.alpha, 255, "{layout_name}"),
                OverlayBackground::Faint => {
                    assert!((80..100).contains(&edge.alpha), "{}", edge.alpha)
                }
                OverlayBackground::None => assert_eq!(edge.alpha, 0, "{layout_name}"),
            }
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

#[test]
fn draws_bars_icons_and_fourteen_readings() {
    let screen = Screen::new(1.5);
    let everything = Overlay::default().order.clone();
    for (layout_name, layout) in LAYOUTS {
        for (ground, background) in [
            ("panel", OverlayBackground::Panel),
            ("none", OverlayBackground::None),
        ] {
            let settings = Overlay {
                layout,
                background,
                metrics: everything.clone(),
                graph_style: OverlayGraphStyle::Bars,
                labels: OverlayLabels::Icons,
                accent: OverlayAccent::Load,
                ..Overlay::default()
            };
            let mut all = content(&settings, 14, Data::Values);
            all.max_logical = Some((900.0, 700.0));
            screen.shot(&format!("{layout_name}-{ground}-icons-14"), &all);
            let settings = Overlay {
                labels: OverlayLabels::Text,
                accent: OverlayAccent::Metric,
                graph_style: OverlayGraphStyle::Line,
                size: OverlaySize::Large,
                ..settings
            };
            let mut all = content(&settings, 14, Data::Values);
            all.max_logical = Some((900.0, 700.0));
            screen.shot(&format!("{layout_name}-{ground}-large-14"), &all);
        }
    }
}

/// The contour round bare ink is really drawn: white ink alone would leave no dark pixel.
#[test]
fn bare_ink_has_a_dark_contour() {
    let screen = Screen::new(2.0);
    let settings = Overlay {
        background: OverlayBackground::None,
        ..Overlay::default()
    };
    let (_, pixels) = screen.shot("contour", &content(&settings, 5, Data::Values));
    let dark = pixels
        .iter()
        .filter(|p| p.alpha == 255 && p.red < 0x20 && p.green < 0x24 && p.blue < 0x30)
        .count();
    assert!(dark > 200, "{dark}");
}

/// What one second costs: 14 readings, Large, 200 %, contour and graphs. Printed, not judged.
#[test]
fn the_cost_of_one_update() {
    let screen = Screen::new(2.0);
    let settings = Overlay {
        layout: OverlayLayout::Traces,
        background: OverlayBackground::None,
        size: OverlaySize::Large,
        metrics: Overlay::default().order.clone(),
        ..Overlay::default()
    };
    let around = Surroundings::default();
    let all = content(&settings, 14, Data::Values);
    screen.render(draw(&screen.ui, &all, around));
    let rounds = 20;
    let start = std::time::Instant::now();
    for _ in 0..rounds {
        screen.render(draw(&screen.ui, &all, around));
    }
    println!("one full update: {:?}", start.elapsed() / rounds);
}

/// A panel without a native window, as after a setup that could not finish.
#[test]
fn a_window_that_cannot_be_set_up_goes_and_says_so() {
    headless();
    let events: Rc<RefCell<Vec<OverlayEvent>>> = Rc::default();
    let log = events.clone();
    let state = State {
        report: Rc::new(move |event| log.borrow_mut().push(event)),
        shown: RefCell::default(),
        at: Cell::new(None),
        opacity: Cell::new(85),
    };
    let ui = OverlayPanel::new().expect("panel");
    let nothing = content(&Overlay::default(), 5, Data::Nothing);
    *state.shown.borrow_mut() = Some(Shown {
        style: None,
        ui,
        surroundings: Surroundings::default(),
        content: nothing.clone(),
    });

    state.made();

    assert!(state.shown.borrow().is_none());
    assert_eq!(*events.borrow(), [OverlayEvent::Failed]);
    // without an event loop the setup cannot even be started
    assert!(create(0, &state, &nothing).is_err());
}
