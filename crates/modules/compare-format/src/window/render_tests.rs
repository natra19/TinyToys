//! Every state of the Format tab through the real software renderer, into a buffer instead of a
//! screen. `TT_SHOTS=<folder>` also writes them as PNG files.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, PhysicalSize, Rgb8Pixel};
use tt_core::Module;

use super::{Clip, Reply, TimerKind};
use crate::module::OPEN;
use crate::module::tests::Setup;
use crate::ui::{FormatData, Tokens};

const SAMPLE: &str = r#"{"id":12345678901234567890123,"price":1.50,"name":"Caf\u00e9 \"Sáng\"","tags":["a","b",{"first name":"Lan","emoji":"😀 漢字"}],"price":2e400,"empty":{},"ok":true,"none":null}"#;
const BAD: &str =
    "{\n  \"name\": \"tinytoys\",\n  \"tools\": [\n    \"awake\",\n    \"notes\",\n  ]\n}";

mod compare;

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

struct Screen {
    screen: Rc<MinimalSoftwareWindow>,
    setup: Setup,
    dark: bool,
    contrast: bool,
    /// The start of the file names.
    prefix: &'static str,
}

impl Screen {
    fn new(dark: bool) -> Self {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(screen.clone(), Cell::default())))
            .expect("a new thread");
        let mut setup = Setup::started(|_| {});
        setup.host.dark.set(dark);
        setup.module.on_action(OPEN);
        screen.set_size(PhysicalSize::new(1000, 680));
        let screen = Self {
            screen,
            setup,
            dark,
            contrast: false,
            prefix: "format",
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

    fn settle(&self) {
        let size = self.screen.size();
        let mut buffer = vec![Rgb8Pixel::default(); (size.width * size.height) as usize];
        for _ in 0..4 {
            self.frame(&mut buffer, size.width as usize);
            self.setup.desktop.run_jobs();
            let replies: Vec<Reply> = self
                .setup
                .desktop
                .replies
                .lock()
                .expect("replies")
                .drain(..)
                .collect();
            replies
                .into_iter()
                .for_each(|reply| self.setup.reply(reply));
        }
    }

    fn draw(&self, name: &str, width: u32, height: u32, scale: f32) {
        self.screen.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
        let (width, height) = (
            (width as f32 * scale) as u32,
            (height as f32 * scale) as u32,
        );
        self.screen.set_size(PhysicalSize::new(width, height));
        self.settle();
        let mut buffer = vec![Rgb8Pixel::default(); (width * height) as usize];
        for _ in 0..3 {
            self.frame(&mut buffer, width as usize);
        }
        let name = format!("{}-{name}", self.prefix);
        self.save(&name, &buffer, width, height);
    }

    fn save(&self, name: &str, buffer: &[Rgb8Pixel], width: u32, height: u32) {
        let theme = match (self.contrast, self.dark) {
            (true, _) => "hc",
            (false, true) => "dark",
            (false, false) => "light",
        };
        save(name, theme, buffer, width, height);
    }

    /// Windows' high contrast, with its stock colours.
    fn high_contrast(&mut self) {
        self.contrast = true;
        let ui = self.setup.ui();
        ui.global::<Tokens<'_>>().set_high_contrast(true);
        self.settle();
    }

    fn press(&self, id: &str) {
        self.setup.element(id).invoke_accessible_default_action();
        self.settle();
    }

    /// The default and the least size.
    fn both(&self, name: &str) {
        self.draw(name, 1000, 680, 1.0);
        self.draw(&format!("{name}-min"), 720, 480, 1.0);
    }

    fn data(&self, work: impl FnOnce(&FormatData<'_>)) {
        work(&self.setup.ui().global::<FormatData<'_>>());
        self.settle();
    }

    fn enter(&self, text: &str) {
        self.data(|d| {
            d.set_input_text(text.into());
            d.invoke_edited();
        });
        self.setup.desktop.fire(TimerKind::Validate);
        self.settle();
    }

    fn paste(&self, text: &str) {
        self.data(|d| d.invoke_paste());
        let token = self.setup.desktop.reads.borrow_mut().remove(0);
        self.setup.reply(Reply::Clipboard {
            token,
            clip: Clip::Text(text.to_owned()),
        });
        self.settle();
    }
}

fn save(name: &str, theme: &str, buffer: &[Rgb8Pixel], width: u32, height: u32) {
    let Some(folder) = std::env::var_os("TT_SHOTS") else {
        return;
    };
    let path = std::path::Path::new(&folder).join(format!("{name}-{theme}.png"));
    let file = std::fs::File::create(path).expect("file");
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = buffer.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    let mut writer = encoder.write_header().expect("header");
    writer.write_image_data(&bytes).expect("pixels");
}

fn text_states(dark: bool) {
    let screen = Screen::new(dark);
    screen.both("empty");
    screen.enter(SAMPLE);
    screen.both("result");
    screen.draw("result-150", 1000, 680, 1.5);
    screen.draw("result-200", 1000, 680, 2.0);
    screen.draw("result-min-150", 720, 480, 1.5);
    screen.draw("result-min-200", 720, 480, 2.0);
    screen.draw("result", 1000, 680, 1.0);
    screen.data(|d| d.invoke_toggle_duplicates());
    screen.both("duplicates");
    screen.data(|d| d.invoke_toggle_duplicates());
    screen.data(|d| d.invoke_mode_requested(1));
    screen.both("minified");
    screen.data(|d| d.invoke_mode_requested(0));
    screen.data(|d| d.invoke_copy_result());
    screen.setup.reply(Reply::Copied(true));
    screen.both("toast");
    screen.enter(BAD);
    screen.both("invalid");
    screen.enter("just words");
    screen.both("unknown");
    screen.enter("select a, b from t where a = 1");
    screen.both("sql");
    screen.enter("<!DOCTYPE order><order id=\"7\"><item>pen</item></order>");
    screen.both("doctype");
}

fn tree_states(dark: bool) {
    let screen = Screen::new(dark);
    screen.enter(SAMPLE);
    screen.data(|d| d.invoke_view_requested(1));
    screen.both("tree");
    screen.data(|d| d.invoke_search_edited("a".into()));
    screen.both("tree-search");
    screen.enter("<order id=\"7\"><item qty=\"2\">pen</item><item>ink</item></order>");
    screen.both("tree-xml");
}

fn held_states(dark: bool) {
    let screen = Screen::new(dark);
    let rows: Vec<String> = (0..6000)
        .map(|i| format!("{{\"id\":{i},\"name\":\"Ghi chú tiếng Việt {i}\"}}"))
        .collect();
    screen.paste(&format!("[\n{}\n]", rows.join(",\n")));
    screen.both("large");
    screen.data(|d| d.invoke_clear());
    screen.enter("[1]");
    screen.data(|d| {
        d.set_input_text("[1, 2]".into());
        d.invoke_edited();
    });
    screen.setup.desktop.fire(TimerKind::Validate);
    screen.setup.desktop.fire(TimerKind::Working);
    let mut buffer = vec![Rgb8Pixel::default(); 1000 * 680];
    screen.screen.set_size(PhysicalSize::new(1000, 680));
    for _ in 0..3 {
        screen.frame(&mut buffer, 1000);
    }
    screen.save("format-working", &buffer, 1000, 680);
    screen.data(|d| d.invoke_cancel());
    screen.both("cancelled");
}

#[test]
fn high_contrast() {
    let mut screen = Screen::new(true);
    screen.high_contrast();
    screen.both("empty");
    screen.enter(SAMPLE);
    screen.both("result");
    screen.data(|d| d.invoke_view_requested(1));
    screen.both("tree");
    screen.data(|d| d.invoke_view_requested(0));
    screen.enter(BAD);
    screen.both("invalid");
}

#[test]
fn text_light() {
    text_states(false);
}

#[test]
fn text_dark() {
    text_states(true);
}

#[test]
fn tree_light() {
    tree_states(false);
}

#[test]
fn tree_dark() {
    tree_states(true);
}

#[test]
fn held_light() {
    held_states(false);
}

#[test]
fn held_dark() {
    held_states(true);
}
