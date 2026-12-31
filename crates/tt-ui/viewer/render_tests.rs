//! The component through the real software renderer, into a buffer instead of a screen.
//! `TT_SHOTS=<folder>` also writes the pictures as PNG files.

mod content;

use std::cell::Cell as Counter;
use std::rc::Rc;
use std::time::Duration;

use i_slint_backend_testing::{AccessibleRole, ElementQuery};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize, Rgb8Pixel, SharedString};

use super::*;
use crate::ui::{Tokens, ViewerHarness};
use content::{Sample, sample};

struct Headless(Rc<MinimalSoftwareWindow>, Counter<Duration>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }

    fn duration_since_start(&self) -> Duration {
        let next = self.1.get() + Duration::from_millis(100);
        self.1.set(next);
        next
    }
}

const BACKGROUND_SELECTED: Rgb8Pixel = Rgb8Pixel::new(0xDC, 0xE1, 0xC4);

struct Screen {
    window: Rc<MinimalSoftwareWindow>,
    _ui: ViewerHarness,
    viewer: Viewer,
    copied: Rc<std::cell::RefCell<String>>,
    dark: bool,
}

struct Picture {
    pixels: Vec<Rgb8Pixel>,
    width: usize,
}

impl Screen {
    fn new(dark: bool, name: &str) -> Self {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(window.clone(), Counter::default())))
            .expect("a new thread");
        let ui = ViewerHarness::new().expect("window");
        ui.global::<Tokens<'_>>().set_dark(dark);
        let viewer = Viewer::new(name);
        let weak = ui.as_weak();
        viewer.on_change(move |view| {
            if let Some(ui) = weak.upgrade() {
                ui.set_view(view);
            }
        });
        let copied = Rc::new(std::cell::RefCell::new(String::new()));
        let sink = copied.clone();
        viewer.on_copy(move |text| *sink.borrow_mut() = text);
        let events = viewer.clone();
        ui.on_event(move |event| events.event(event));
        ui.show().expect("show");
        Self {
            window,
            _ui: ui,
            viewer,
            copied,
            dark,
        }
    }

    fn draw(&self, name: &str, width: u32, height: u32, scale: f32) -> Picture {
        self.window.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
        let (width, height) = (
            (width as f32 * scale) as u32,
            (height as f32 * scale) as u32,
        );
        self.window.set_size(PhysicalSize::new(width, height));
        let mut pixels = vec![Rgb8Pixel::default(); (width * height) as usize];
        // change handlers, layout and the list settle over a few turns
        for _ in 0..5 {
            slint::platform::update_timers_and_animations();
            self.window.request_redraw();
            self.window.draw_if_needed(|renderer| {
                renderer.render(&mut pixels, width as usize);
            });
        }
        save(name, self.dark, &pixels, width, height);
        Picture {
            pixels,
            width: width as usize,
        }
    }

    fn click(&self, x: f32, y: f32, shift: bool) {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        let held = SharedString::from(Key::Shift);
        if shift {
            self.window
                .dispatch_event(WindowEvent::KeyPressed { text: held.clone() });
        }
        self.window
            .dispatch_event(WindowEvent::PointerMoved { position });
        self.window
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        self.window
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        if shift {
            self.window
                .dispatch_event(WindowEvent::KeyReleased { text: held });
        }
    }

    fn drag(&self, from: (f32, f32), to: (f32, f32)) {
        let button = PointerEventButton::Left;
        let start = LogicalPosition::new(from.0, from.1);
        let end = LogicalPosition::new(to.0, to.1);
        self.window
            .dispatch_event(WindowEvent::PointerMoved { position: start });
        self.window.dispatch_event(WindowEvent::PointerPressed {
            position: start,
            button,
        });
        self.window
            .dispatch_event(WindowEvent::PointerMoved { position: end });
        self.window.dispatch_event(WindowEvent::PointerReleased {
            position: end,
            button,
        });
    }

    fn type_key(&self, key: impl Into<SharedString>, ctrl: bool) {
        let text = key.into();
        let held = SharedString::from(Key::Control);
        if ctrl {
            self.window
                .dispatch_event(WindowEvent::KeyPressed { text: held.clone() });
        }
        self.window
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        self.window
            .dispatch_event(WindowEvent::KeyReleased { text });
        if ctrl {
            self.window
                .dispatch_event(WindowEvent::KeyReleased { text: held });
        }
    }

    fn settle(&self) {
        self.draw("", 800, 400, 1.0);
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
    let path = std::path::Path::new(&folder).join(format!("viewer-{name}-{theme}.png"));
    let file = std::fs::File::create(path).expect("file");
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = buffer.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    let mut writer = encoder.write_header().expect("header");
    writer.write_image_data(&bytes).expect("pixels");
}

/// First and last pixel of `color` in the pixel row `y`.
fn extent(picture: &Picture, y: usize, color: Rgb8Pixel) -> Option<(usize, usize)> {
    let row = &picture.pixels[y * picture.width..(y + 1) * picture.width];
    let first = row.iter().position(|&p| p == color)?;
    let last = row.iter().rposition(|&p| p == color)?;
    Some((first, last))
}

/// Where a plain view with fewer than 1,000 lines starts its text, and its cell width.
fn text_start(screen: &Screen) -> (f32, f32) {
    let view = screen.viewer.view();
    let cell = (view.gutter - 12.0) / 3.0;
    (view.text_x, cell)
}

/// A click lands on the grapheme under it, also after CJK and emoji: the selection that shift
/// and a click make is drawn exactly over the columns it covers, and copies those characters.
#[test]
fn clicks_and_highlights_stay_on_the_column_grid() {
    let line = "ab漢字かな😀✅한글 end";
    let screen = Screen::new(false, "Result");
    screen.viewer.set_content(Some(sample(Sample::Text(line))));
    screen.settle();
    let (text_x, _) = text_start(&screen);
    // the exact advance, not the one rounded into the gutter
    let cell = 7.62;
    let columns = [0, 1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 19];
    let chars: Vec<char> = line.chars().collect();
    for from in 0..6 {
        for to in from + 1..chars.len().min(11) {
            let x = |i: usize| text_x + columns[i] as f32 * cell + 1.0;
            screen.click(x(from), 10.0, false);
            screen.click(x(to), 10.0, true);
            screen.type_key("c", true);
            let expected: String = chars[from..to].iter().collect();
            assert_eq!(*screen.copied.borrow(), expected, "{from}..{to}");
            let picture = screen.draw("", 800, 400, 1.0);
            let (first, last) = extent(&picture, 3, BACKGROUND_SELECTED).expect("highlight");
            let want = |i: usize| text_x + columns[i] as f32 * cell;
            assert!(
                (first as f32 - want(from)).abs() <= 1.0,
                "start {from}..{to}"
            );
            assert!(
                (last as f32 + 1.0 - want(to)).abs() <= 1.0,
                "end {from}..{to}"
            );
        }
    }
}

#[test]
fn wrapped_text_never_passes_the_right_edge() {
    let screen = Screen::new(false, "Result");
    screen.viewer.set_content(Some(sample(Sample::Text(
        &"漢字かな😀 mixed words 👨\u{200d}👩\u{200d}👧 and more of them; ".repeat(12),
    ))));
    screen.settle();
    screen.type_key("a", true);
    screen.click(100.0, 10.0, false);
    screen.viewer.event(crate::ui::ViewerEvent {
        kind: crate::ui::ViewerEventKind::Key,
        text: "a".into(),
        ctrl: true,
        ..Default::default()
    });
    for scale in [1.0, 1.5] {
        let picture = screen.draw("", 500, 400, scale);
        let mut rows = 0;
        for y in (3..400).step_by(20) {
            let y = (y as f32 * scale) as usize;
            if let Some((_, last)) = extent(&picture, y, BACKGROUND_SELECTED) {
                assert!(last as f32 <= (500.0 - 10.0) * scale, "row at {y}: {last}");
                rows += 1;
            }
        }
        assert!(rows > 5);
    }
}

#[test]
fn keys_and_the_wheel_move_the_list() {
    let screen = Screen::new(false, "Result");
    screen.viewer.set_content(Some(sample(Sample::Lines(5000))));
    screen.settle();
    screen.click(100.0, 10.0, false);
    screen.type_key(Key::End, true);
    screen.settle();
    assert_eq!(screen.viewer.view().scroll, 5000.0 * 20.0 - 400.0);
    screen.window.dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(100.0, 100.0),
        delta_x: 0.0,
        delta_y: 100.0,
    });
    screen.settle();
    // the list moved by itself and told the viewer: a click now lands 5 rows higher
    screen.click(text_start(&screen).0 + 1.0, 10.0, false);
    assert_eq!(screen.viewer.selected_row(), 5000 - 20 - 5);
    screen.drag((100.0, 10.0), (100.0, 110.0));
    screen.type_key("c", true);
    assert_eq!(screen.copied.borrow().lines().count(), 6);
}

#[test]
fn go_to_line_takes_typing_and_enter() {
    let screen = Screen::new(false, "Result");
    screen.viewer.set_content(Some(sample(Sample::Lines(900))));
    screen.settle();
    screen.click(100.0, 10.0, false);
    screen.type_key("g", true);
    screen.settle();
    for digit in ["4", "5", "6"] {
        screen.type_key(digit, false);
    }
    screen.draw("go-to-line", 500, 240, 1.0);
    screen.type_key(Key::Return, false);
    screen.settle();
    assert!(!screen.viewer.view().go_to_line);
    assert_eq!(screen.viewer.selected_row(), 455);
    // the keyboard is back on the viewer
    screen.type_key(Key::DownArrow, false);
    assert_eq!(screen.viewer.selected_row(), 456);
}

#[test]
fn realised_rows_are_named_list_items() {
    i_slint_backend_testing::init_no_event_loop();
    let ui = ViewerHarness::new().expect("window");
    let viewer = Viewer::new("Differences");
    let weak = ui.as_weak();
    viewer.on_change(move |view| {
        if let Some(ui) = weak.upgrade() {
            ui.set_view(view);
        }
    });
    let events = viewer.clone();
    ui.on_event(move |event| events.event(event));
    viewer.set_content(Some(sample(Sample::Lines(100_000))));
    ui.window().set_size(slint::LogicalSize::new(600.0, 200.0));
    ui.show().expect("show");
    viewer.event(crate::ui::ViewerEvent {
        x: 600.0,
        y: 200.0,
        cell: 7.62,
        ..Default::default()
    });
    // the query reports an element once for each component it is built from
    let labels = |role| -> Vec<String> {
        let mut labels: Vec<String> = ElementQuery::from_root(&ui)
            .match_descendants()
            .match_accessible_role(role)
            .find_all()
            .iter()
            .filter_map(|e| e.accessible_label().map(|l| l.to_string()))
            .collect();
        let mut seen = std::collections::HashSet::new();
        labels.retain(|l| seen.insert(l.clone()));
        labels
    };
    assert_eq!(labels(AccessibleRole::List), ["Differences"]);
    let items = labels(AccessibleRole::ListItem);
    assert_eq!(items.first().map(String::as_str), Some("Line 1: line 1"));
    assert!(items.len() <= 24, "only realised rows: {}", items.len());
}

fn shots(dark: bool) {
    let screen = Screen::new(dark, "Result");
    for (name, shown, width, height) in content::pictures() {
        screen.viewer.set_content(Some(sample(shown)));
        screen.settle();
        if name == "capped" {
            screen.draw("", width, height, 1.0);
            screen.click(100.0, 10.0, false);
            screen.type_key(Key::End, true);
            screen.draw("", width, height, 1.0);
            // the note is one row past the last line
            screen.window.dispatch_event(WindowEvent::PointerScrolled {
                position: LogicalPosition::new(100.0, 40.0),
                delta_x: 0.0,
                delta_y: -200.0,
            });
        }
        screen.draw(name, width, height, 1.0);
        screen.draw(&format!("{name}-150"), width, height, 1.5);
    }
    // a selection over wrapped rows, with the focus ring
    screen.viewer.set_content(Some(sample(Sample::Json)));
    screen.settle();
    screen.drag((90.0, 30.0), (260.0, 110.0));
    screen.draw("selection", 560, 260, 1.0);
    screen.draw("selection-150", 560, 260, 1.5);
}

#[test]
fn pictures_light() {
    shots(false);
}

#[test]
fn pictures_dark() {
    shots(true);
}
