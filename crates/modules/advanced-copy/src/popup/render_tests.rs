//! Every state of the popup through the real software renderer, into a buffer instead of a
//! screen, in both themes. `TT_SHOTS=<folder>` also writes them as PNG files.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Key, Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, PhysicalSize, Rgb8Pixel, SharedString};

use super::ui::Tokens;
use super::*;

#[path = "../../../../tt-ui/tests/common/glass.rs"]
mod glass;

// the desktop tests include this file a second time, through `popup.rs`
#[allow(dead_code, clippy::duplicate_mod)]
#[path = "../../tests/popup_desktop/demo.rs"]
mod demo;

const SIZE: (u32, u32) = (400, 440);

/// The window and a clock that only moves when the test says so, so that animations end.
struct Headless {
    screen: Rc<MinimalSoftwareWindow>,
    now: Rc<std::cell::Cell<Duration>>,
}

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.screen.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.now.get()
    }
}

#[derive(Clone, Copy)]
enum Step {
    Press(Key),
    Type(&'static str),
    Remove(&'static str),
}

struct Drawn {
    screen: Rc<MinimalSoftwareWindow>,
    now: Rc<std::cell::Cell<Duration>>,
    popup: Rc<RefCell<Option<Popup>>>,
}

impl Drawn {
    fn open(state: &'static str, dark: bool) -> Self {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        let now = Rc::new(std::cell::Cell::new(Duration::ZERO));
        let platform = Headless {
            screen: screen.clone(),
            now: now.clone(),
        };
        slint::platform::set_platform(Box::new(platform)).expect("a new thread");
        let popup = Rc::new(RefCell::new(None::<Popup>));
        let slot = Rc::downgrade(&popup);
        let built = Popup::build(
            demo::current(state),
            &demo::appearance(dark),
            move |event| {
                if let Some(slot) = slot.upgrade()
                    && let Some(popup) = slot.borrow().as_ref()
                {
                    demo::answer(popup, state, &event);
                }
            },
        )
        .expect("popup");
        built.shared.window().show().expect("show");
        screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
        screen.set_size(PhysicalSize::new(SIZE.0, SIZE.1));
        built.shared.grab_focus();
        built.shared.focused();
        *popup.borrow_mut() = Some(built);
        let drawn = Self { screen, now, popup };
        drawn.draw();
        drawn
    }

    /// Lets timers, `changed` handlers and animations run, then draws.
    fn draw(&self) -> Vec<Rgb8Pixel> {
        let mut buffer = vec![Rgb8Pixel::default(); (SIZE.0 * SIZE.1) as usize];
        for _ in 0..6 {
            self.now.set(self.now.get() + Duration::from_millis(100));
            slint::platform::update_timers_and_animations();
            self.screen.request_redraw();
            self.screen.draw_if_needed(|renderer| {
                renderer.render(&mut buffer, SIZE.0 as usize);
            });
        }
        buffer
    }

    fn press(&self, text: impl Into<SharedString>) {
        let text = text.into();
        self.screen
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        self.screen
            .dispatch_event(WindowEvent::KeyReleased { text });
        self.draw();
    }

    fn run(&self, step: Step) {
        match step {
            Step::Press(key) => self.press(key),
            Step::Type(text) => text.chars().for_each(|c| self.press(c.to_string())),
            Step::Remove(id) => {
                if let Some(popup) = self.popup.borrow().as_ref() {
                    popup.item_removed(id);
                }
                self.draw();
            }
        }
    }

    fn save(&self, name: &str) {
        let pixels = self.draw();
        let Some(folder) = std::env::var_os("TT_SHOTS") else {
            return;
        };
        let path = std::path::Path::new(&folder).join(format!("paste-{name}.png"));
        let file = std::fs::File::create(path).expect("file");
        let mut encoder = png::Encoder::new(file, SIZE.0, SIZE.1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        let mut writer = encoder.write_header().expect("header");
        writer.write_image_data(&bytes).expect("pixels");
    }
}

impl Drawn {
    fn save_glass(&self, name: &str) {
        if let Some(popup) = self.popup.borrow().as_ref() {
            let ui = popup.shared.component();
            ui.global::<Tokens<'_>>().set_glass(true);
        }
        let mut frame = vec![PremultipliedRgbaColor::default(); (SIZE.0 * SIZE.1) as usize];
        for _ in 0..3 {
            slint::platform::update_timers_and_animations();
            self.screen.request_redraw();
            self.screen.draw_if_needed(|renderer| {
                renderer.render(&mut frame, SIZE.0 as usize);
            });
        }
        glass::check_and_save(&format!("paste-{name}"), &frame, SIZE, (2, SIZE.1 - 3));
    }
}

/// Picture name, demo state and what to do before the picture.
fn scenarios() -> Vec<(&'static str, &'static str, Vec<Step>)> {
    use Step::{Press, Remove, Type};
    let tab = || Press(Key::Tab);
    let down = || Press(Key::DownArrow);
    let right = || Press(Key::RightArrow);
    vec![
        ("current", "current", vec![tab()]),
        ("warning", "warning", vec![tab()]),
        ("private", "private", vec![]),
        ("empty-clipboard", "empty", vec![tab()]),
        ("history", "history", vec![]),
        ("scrolled", "history", (0..11).map(|_| down()).collect()),
        ("filtered", "history", vec![Type("da nang")]),
        ("no-match", "history", vec![Type("zzz")]),
        ("removed", "history", vec![Remove("1")]),
        ("expanded", "history", vec![right()]),
        ("formats", "history", vec![right(), right()]),
        ("expanded-image", "history", vec![down(), right()]),
        ("loading", "loading", vec![]),
        ("off", "history-off", vec![tab()]),
        ("unreadable", "history-unreadable", vec![tab()]),
        ("empty", "history-empty", vec![tab()]),
    ]
}

fn shots(dark: bool) {
    let theme = if dark { "dark" } else { "light" };
    for (name, state, steps) in scenarios() {
        // a platform can be set once per thread
        std::thread::spawn(move || {
            let drawn = Drawn::open(state, dark);
            steps.into_iter().for_each(|step| drawn.run(step));
            drawn.save(&format!("{name}-{theme}"));
        })
        .join()
        .unwrap_or_else(|_| panic!("{name} {theme}"));
    }
}

#[test]
fn every_state_draws_with_glass() {
    for (dark, theme) in [(false, "light"), (true, "dark")] {
        for (name, state, steps) in scenarios() {
            std::thread::spawn(move || {
                let drawn = Drawn::open(state, dark);
                steps.into_iter().for_each(|step| drawn.run(step));
                drawn.save_glass(&format!("{name}-{theme}"));
            })
            .join()
            .unwrap_or_else(|_| panic!("{name} {theme}"));
        }
    }
}

#[test]
fn every_state_draws_light() {
    shots(false);
}

#[test]
fn every_state_draws_dark() {
    shots(true);
}
