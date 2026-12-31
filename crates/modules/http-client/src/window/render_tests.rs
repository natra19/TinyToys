//! The states of the window through the real software renderer, into a buffer instead of a
//! screen, in both themes at the default and the least size. `TT_SHOTS=<folder>` also writes
//! them as PNG files.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, PhysicalSize, Rgb8Pixel};
use tt_core::Module;
use tt_win::http::HttpErrorKind;

use super::desktop::{Clip, Reply};
use crate::jobs::fake::Answer;
use crate::module::OPEN;
use crate::module::tests::Setup;

const JSON: &[(&str, &str)] = &[
    ("Content-Type", "application/json; charset=utf-8"),
    ("Cache-Control", "no-cache"),
    ("Server", "tinytoys-test"),
];
const BODY: &str = r#"{"id":4217,"name":"Lantern","tags":["paper","light"],"price":12.50,"stock":{"hanoi":3,"hue":0},"active":true,"note":null}"#;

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
    pub(super) screen: Rc<MinimalSoftwareWindow>,
    pub(super) setup: Setup,
    theme: &'static str,
}

impl Screen {
    pub(super) fn new(dark: bool) -> Self {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(screen.clone(), Cell::default())))
            .expect("a new thread");
        let mut setup = Setup::started();
        setup.host.dark.set(dark);
        setup.module.on_action(OPEN);
        screen.set_size(PhysicalSize::new(1100, 720));
        let screen = Self {
            screen,
            setup,
            theme: if dark { "dark" } else { "light" },
        };
        screen.settle();
        screen
    }

    /// One frame: change handlers, layout, painting.
    fn frame(&self, buffer: &mut [Rgb8Pixel], width: usize) {
        slint::platform::update_timers_and_animations();
        self.screen.request_redraw();
        self.screen.draw_if_needed(|renderer| {
            renderer.render(buffer, width);
        });
    }

    pub(super) fn settle(&self) {
        let size = self.screen.size();
        let mut buffer = vec![Rgb8Pixel::default(); (size.width * size.height) as usize];
        for _ in 0..5 {
            self.frame(&mut buffer, size.width as usize);
            self.setup.desktop.run_jobs();
            self.setup.deliver();
        }
    }

    /// Just the next frame.
    pub(super) fn one_frame(&self) -> Vec<Rgb8Pixel> {
        let size = self.screen.size();
        let mut buffer = vec![Rgb8Pixel::default(); (size.width * size.height) as usize];
        self.frame(&mut buffer, size.width as usize);
        buffer
    }

    /// The default and the least size.
    pub(super) fn draw(&self, name: &str) {
        self.at(name, 1100, 720);
        self.at(&format!("{name}-min"), 800, 520);
        self.screen.set_size(PhysicalSize::new(1100, 720));
        self.settle();
    }

    pub(super) fn at(&self, name: &str, width: u32, height: u32) {
        self.screen.set_size(PhysicalSize::new(width, height));
        self.settle();
        let mut buffer = vec![Rgb8Pixel::default(); (width * height) as usize];
        for _ in 0..3 {
            self.frame(&mut buffer, width as usize);
        }
        let first = buffer[0];
        assert!(buffer.iter().any(|p| *p != first), "{name} is blank");
        save(&format!("{name}-{}", self.theme), &buffer, width, height);
    }

    pub(super) fn act(&self, name: &str, index: i32) {
        self.setup.data(|d| d.invoke_act(name.into(), index));
        self.settle();
    }

    /// Takes the `at`th command of the row menu that is open, by key, so that the menu closes
    /// as it does for the user.
    pub(super) fn pick(&self, at: i32) {
        let ui = self.setup.ui();
        let downs = (0..at).map(|_| slint::platform::Key::DownArrow);
        for key in downs.chain([slint::platform::Key::Return]) {
            let text = slint::SharedString::from(key);
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text });
            self.settle();
        }
        assert!(!self.setup.data(|d| d.get_menu_open()), "the menu closed");
    }

    pub(super) fn edit(&self, field: &str, text: &str) {
        self.setup
            .data(|d| d.invoke_edited(field.into(), text.into()));
        self.settle();
    }

    pub(super) fn send(&self, answer: Answer) {
        self.setup.desktop.script.push(answer);
        self.act("send", 0);
        self.setup.desktop.run_requests();
        self.settle();
    }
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

fn states(dark: bool) {
    let screen = Screen::new(dark);
    screen.draw("empty");

    screen.edit("url", "https://api.example.com/v1/items?limit=20&sort=name");
    screen.edit("headers:0:name", "Accept");
    screen.edit("headers:0:value", "application/json");
    screen.edit("headers:1:name", "X-Request-Id");
    screen.edit("headers:1:value", "7f3a");
    screen.draw("ready");
    screen.act("section", 1);
    screen.act("show-auto", 0);
    screen.draw("headers");
    screen.act("method", 1);
    screen.act("section", 2);
    screen.act("body-kind", 1);
    screen.edit("body", "{\n  \"name\": \"Lantern\",\n  \"price\": 12.5\n}");
    screen.draw("body");
    screen.act("section", 3);
    screen.act("auth-kind", 3);
    screen.edit("auth-secret", "s3cret-token");
    screen.draw("auth");
    screen.act("section", 4);
    screen.draw("settings");
    screen.act("section", 0);

    screen
        .setup
        .desktop
        .script
        .push(Answer::ok(200, JSON, BODY));
    screen.act("send", 0);
    screen.act("pane", 1);
    screen.draw("sending");
    screen.setup.desktop.run_requests();
    screen.settle();
    screen.draw("json");
    screen.act("res-tab", 2);
    screen.draw("sent");
    screen.act("res-tab", 1);
    screen.draw("response-headers");
    screen.act("res-tab", 0);
    screen.act("find", 0);
    screen.edit("find", "a");
    screen.draw("find");
    screen.act("escape", 0);

    let large: String = (0..40_000)
        .map(|n| format!("{n:06} the quick brown fox jumps over the lazy dog\n"))
        .collect();
    screen.send(Answer::ok(200, &[("Content-Type", "text/plain")], large));
    screen.draw("large");

    screen.send(Answer::failing(HttpErrorKind::CannotConnect));
    screen.draw("error");

    screen.act("copy-curl", 0);
    screen.draw("copy-curl");
    screen.act("dialog-cancel", 0);
    screen.act("history", 0);
    screen.draw("history");
    screen.act("history", 0);

    screen.act("new-tab", 0);
    screen.act("paste-curl", 0);
    let token = *screen.setup.desktop.reads.borrow().last().expect("a read");
    let command = "curl -k -X POST https://api.example.com/v1/login \
                   -H 'Content-Type: application/json' --compressed -d '{\"user\":\"lan\"}' \
                   --retry 3";
    screen.setup.reply(Reply::Clipboard {
        token,
        clip: Clip::Text(command.into()),
    });
    screen.act("pane", 0);
    screen.draw("curl-paste");
}

#[test]
fn every_state_renders_in_light() {
    states(false);
}

#[test]
fn every_state_renders_in_dark() {
    states(true);
}
