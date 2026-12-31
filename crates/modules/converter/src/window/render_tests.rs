//! Every state of the Units and Time tabs through the real software renderer, into a buffer
//! instead of a screen. `TT_SHOTS=<folder>` also writes them as PNG files.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, PhysicalSize, Rgb8Pixel};

use super::fake::Fake;
use crate::module::SHOW;
use crate::module::tests::Setup;
use crate::ui::{TimeData, UnitsData};
use tt_core::{AppHost, Module, Settings};

struct Headless(Rc<MinimalSoftwareWindow>, Cell<Duration>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }

    // time passes between frames, so that colour fades are over in the picture
    fn duration_since_start(&self) -> Duration {
        let next = self.1.get() + Duration::from_millis(100);
        self.1.set(next);
        next
    }
}

pub(super) struct Screen {
    screen: Rc<MinimalSoftwareWindow>,
    pub(super) setup: Setup,
    dark: bool,
}

impl Screen {
    fn new(dark: bool) -> Self {
        Self::with(dark, |_, desktop| {
            *desktop.zone.borrow_mut() = crate::zone("America/New_York").expect("a zone");
        })
    }

    pub(super) fn with(dark: bool, edit: impl FnOnce(&mut Settings, &Fake)) -> Self {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(screen.clone(), Cell::default())))
            .expect("a new thread");
        let mut setup = Setup::started(edit);
        setup.host.dark.set(dark);
        setup.module.on_action(SHOW);
        Self {
            screen,
            setup,
            dark,
        }
    }

    pub(super) fn draw(&self, name: &str, width: u32, height: u32, scale: f32) {
        self.screen.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
        let (width, height) = (
            (width as f32 * scale) as u32,
            (height as f32 * scale) as u32,
        );
        self.screen.set_size(PhysicalSize::new(width, height));
        let mut buffer = vec![Rgb8Pixel::default(); (width * height) as usize];
        // change handlers and layout settle over a few turns
        for _ in 0..3 {
            slint::platform::update_timers_and_animations();
            self.screen.request_redraw();
            self.screen.draw_if_needed(|renderer| {
                renderer.render(&mut buffer, width as usize);
            });
        }
        save(name, self.dark, &buffer, width, height);
    }

    /// The default and the least size.
    pub(super) fn both(&self, name: &str) {
        self.draw(name, 760, 540, 1.0);
        self.draw(&format!("{name}-min"), 640, 440, 1.0);
    }

    /// Both sizes, then the larger scales.
    fn scales(&self, name: &str) {
        self.both(name);
        for (scale, suffix) in [(1.5, "150"), (2.0, "200")] {
            self.draw(&format!("{name}-{suffix}"), 760, 540, scale);
            self.draw(&format!("{name}-min-{suffix}"), 640, 440, scale);
        }
        self.screen
            .dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
    }

    fn query(&self, text: &str) {
        let ui = self.setup.ui();
        let data = ui.global::<UnitsData<'_>>();
        data.set_query(text.into());
        data.invoke_query_edited(text.into());
    }

    fn key(&self, key: Key) {
        self.screen
            .dispatch_event(WindowEvent::KeyPressed { text: key.into() });
        self.screen
            .dispatch_event(WindowEvent::KeyReleased { text: key.into() });
        slint::platform::update_timers_and_animations();
    }

    fn retheme(&self) {
        self.setup
            .window(|w| w.set_appearance(&self.setup.host.appearance()));
    }

    fn time(&self, mode: i32, edit: impl FnOnce(&TimeData<'_>)) {
        let ui = self.setup.ui();
        ui.invoke_tab_requested(1, false);
        let data = ui.global::<TimeData<'_>>();
        data.invoke_mode_requested(mode, false);
        edit(&data);
        data.invoke_edited();
    }
}

fn save(name: &str, dark: bool, buffer: &[Rgb8Pixel], width: u32, height: u32) {
    let Some(folder) = std::env::var_os("TT_SHOTS") else {
        return;
    };
    if name.is_empty() {
        return;
    }
    let theme = if dark { "dark" } else { "light" };
    let path = std::path::Path::new(&folder).join(format!("{name}-{theme}.png"));
    let file = std::fs::File::create(path).expect("file");
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = buffer.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    let mut writer = encoder.write_header().expect("header");
    writer.write_image_data(&bytes).expect("pixels");
}

fn units(dark: bool) {
    let screen = Screen::new(dark);
    screen.both("units-empty");
    screen.query("5 ft 3 in");
    screen.scales("units-compound");
    screen.query("123456789012345 km");
    screen.scales("units-long");
    screen.query("0.000000123456789 mm");
    screen.both("units-longest");
    screen.query("12");
    screen.both("units-number");
    screen.query("5 ft 3 in to cm");
    screen.scales("units-target");
    screen.query("1 ton to kg");
    screen.both("units-ambiguous");
    screen.query("-500 c to f");
    screen.both("units-below-zero");
    screen.query("5 zorg");
    screen.scales("units-error");
    screen.query("2 oz to ml");
    screen.setup.window(|w| w.copied("59.14705912", true));
    screen.both("units-toast");
    screen.setup.window(|w| w.copied("1", false));
    screen.draw("units-copy-failed", 640, 440, 1.0);
    // the keyboard on the tiles, then on the rail
    screen.query("5 ft 3 in");
    screen.draw("", 760, 540, 1.0);
    for _ in 0..7 {
        screen.key(Key::Tab);
    }
    screen.key(Key::RightArrow);
    screen.both("units-focus-tiles");
    screen.query("1");
    // back from the tiles to Copy, whose tooltip shows
    for _ in 0..2 {
        screen.key(Key::Backtab);
    }
    screen.both("units-focus-copy");
}

/// The Units and Time tabs in a high contrast theme.
#[test]
fn high_contrast() {
    let screen = Screen::with(true, |_, desktop| {
        *desktop.zone.borrow_mut() = crate::zone("America/New_York").expect("a zone");
    });
    screen.setup.host.contrast.set(true);
    screen.retheme();
    screen.query("5 ft 3 in");
    screen.both("contrast-units");
    screen.time(0, |t| t.set_instant("1798761600".into()));
    screen.both("contrast-time");
}

fn time(dark: bool) {
    let screen = Screen::new(dark);
    screen.time(0, |_| {});
    screen.both("time-empty");
    screen.time(0, |t| t.set_instant("1798761600".into()));
    screen.both("time-timestamp");
    screen.time(0, |t| t.set_instant("2027-03-14 02:30".into()));
    screen.both("time-gap");
    screen.time(0, |t| t.set_instant("2027-11-07 01:30".into()));
    screen.both("time-overlap");
    screen.time(0, |t| t.set_instant("soon".into()));
    screen.both("time-error");
    screen.time(1, |_| {});
    screen.draw("time-duration-empty", 760, 540, 1.0);
    screen.time(1, |t| t.set_duration("100000".into()));
    screen.both("time-duration");
    screen.time(2, |_| {});
    screen.draw("time-difference-empty", 760, 540, 1.0);
    screen.time(2, |t| {
        t.set_diff_from("2027-03-01".into());
        t.set_diff_to("2027-01-31".into());
    });
    screen.both("time-difference");
    screen.time(3, |_| {});
    screen.draw("time-add-empty", 760, 540, 1.0);
    screen.time(3, |t| {
        t.set_add_start("2027-01-31 12:00".into());
        t.set_add_amount("1mo".into());
    });
    screen.both("time-add");
}

#[test]
fn units_light() {
    units(false);
}

#[test]
fn units_dark() {
    units(true);
}

#[test]
fn time_light() {
    time(false);
}

#[test]
fn time_dark() {
    time(true);
}
