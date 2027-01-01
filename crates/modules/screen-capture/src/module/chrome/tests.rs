//! The chrome through the real software renderer, into buffers instead of a screen, composed
//! over a made-up desktop. `TT_SHOTS=<folder>` also writes the pictures as PNG files.

use std::cell::RefCell;
use std::rc::Rc;

use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, PhysicalSize, Rgb8Pixel};
use tt_core::capture::document::{Colour, Style, Width};
use tt_core::capture::{Picture, Point, Rect};
use tt_core::{Appearance, Rgb};
use tt_ui::apply_theme;

use super::{set_annotate, set_popup, set_selection, set_setup, set_strip, set_text_box};
use crate::annotate::{Controls, Prefs, TextBox, Tool, action};
use crate::flow::{Action, Mode, Monitor};
use crate::toolbar::{Anchor, Strip, beside, over, place_strip};
use crate::ui::{
    AnnotatePopupWindow, AnnotateWindow, CountdownWindow, DelayWindow, DiscardWindow, PanelWindow,
    SelectionWindow, StripWindow, TextWindow, TipWindow, Tokens,
};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 800;

/// Hands out a new window for every component.
struct Headless(Rc<RefCell<Option<Rc<MinimalSoftwareWindow>>>>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        *self.0.borrow_mut() = Some(window.clone());
        Ok(window)
    }
}

/// A light page with a dimmed rest, so that both themes are seen against something.
fn page() -> Vec<Rgb8Pixel> {
    (0..WIDTH * HEIGHT)
        .map(|i| {
            let (x, y) = (i % WIDTH, i / WIDTH);
            let shade = if (x / 40 + y / 40) % 2 == 0 { 200 } else { 150 };
            Rgb8Pixel::new(shade / 2, shade / 2, shade / 2 + 10)
        })
        .collect()
}

struct Stage {
    last: Rc<RefCell<Option<Rc<MinimalSoftwareWindow>>>>,
    theme: Appearance,
    scale: f32,
    canvas: Vec<Rgb8Pixel>,
}

impl Stage {
    fn new(dark: bool, scale: f32) -> Self {
        let last = Rc::new(RefCell::new(None));
        slint::platform::set_platform(Box::new(Headless(last.clone()))).expect("a new thread");
        let canvas = page();
        Self {
            last,
            theme: Appearance {
                dark,
                accent: Rgb(0, 95, 184),
                high_contrast: None,
            },
            scale,
            canvas,
        }
    }

    /// The made-up page again.
    fn clear(&mut self) {
        self.canvas = page();
    }

    fn monitor(&self) -> Monitor {
        let bounds = Rect {
            origin: Point::default(),
            width: WIDTH,
            height: HEIGHT,
        };
        Monitor {
            bounds,
            work: bounds,
            dpi: (96.0 * self.scale) as u32,
        }
    }

    fn size_of(&self, width: f32, height: f32) -> (u32, u32) {
        (
            (width * self.scale).round() as u32,
            (height * self.scale).round() as u32,
        )
    }

    /// Draws the component last made and lays it at `at` on the canvas.
    fn lay<T: ComponentHandle>(&mut self, component: &T, at: Rect) {
        component.show().expect("shown");
        let screen = self.last.borrow().clone().expect("a window");
        screen.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: self.scale,
        });
        screen.set_size(PhysicalSize::new(at.width, at.height));
        slint::platform::update_timers_and_animations();
        let mut buffer = vec![PremultipliedRgbaColor::default(); (at.width * at.height) as usize];
        screen.request_redraw();
        screen.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, at.width as usize);
        });
        for (row, line) in buffer.chunks_exact(at.width as usize).enumerate() {
            let y = at.origin.y + row as i32;
            if y < 0 || y >= HEIGHT as i32 {
                continue;
            }
            for (col, px) in line.iter().enumerate() {
                let x = at.origin.x + col as i32;
                if x < 0 || x >= WIDTH as i32 {
                    continue;
                }
                let dst = &mut self.canvas[(y as u32 * WIDTH + x as u32) as usize];
                let inv = u16::from(255 - px.alpha);
                dst.r = px
                    .red
                    .saturating_add(((u16::from(dst.r) * inv + 127) / 255) as u8);
                dst.g = px
                    .green
                    .saturating_add(((u16::from(dst.g) * inv + 127) / 255) as u8);
                dst.b = px
                    .blue
                    .saturating_add(((u16::from(dst.b) * inv + 127) / 255) as u8);
            }
        }
        component.hide().expect("hidden");
    }

    /// A selection marked by a white frame.
    fn frame(&mut self, rect: Rect) {
        let around = rect.inflate(1);
        for y in around.top()..around.bottom() {
            for x in around.left()..around.right() {
                let inside = rect.contains(Point {
                    x: x as i32,
                    y: y as i32,
                });
                if !inside
                    && (0..i64::from(WIDTH)).contains(&x)
                    && (0..i64::from(HEIGHT)).contains(&y)
                {
                    self.canvas[(y as u32 * WIDTH + x as u32) as usize] =
                        Rgb8Pixel::new(255, 255, 255);
                }
            }
        }
    }

    fn save(&self, name: &str) {
        let Some(folder) = std::env::var_os("TT_SHOTS") else {
            return;
        };
        let theme = if self.theme.dark { "dark" } else { "light" };
        let path = std::path::Path::new(&folder).join(format!("{name}-{theme}.png"));
        let file = std::fs::File::create(path).expect("file");
        let mut encoder = png::Encoder::new(file, WIDTH, HEIGHT);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let bytes: Vec<u8> = self.canvas.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        let mut writer = encoder.write_header().expect("header");
        writer.write_image_data(&bytes).expect("pixels");
    }
}

macro_rules! themed {
    ($stage:expr, $type:ty) => {{
        let window = <$type>::new().expect("a window");
        apply_theme!(&window, &$stage.theme);
        window
    }};
}

macro_rules! natural {
    ($stage:expr, $window:expr) => {
        $stage.size_of($window.get_natural_width(), $window.get_natural_height())
    };
}

mod capture_pick;
mod gif_trim;
mod multi_screen;
mod record;
mod scroll;

fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect {
        origin: Point { x, y },
        width,
        height,
    }
}

fn controls(tool: Tool, pixelate: bool) -> Controls {
    Controls {
        prefs: Prefs {
            tool,
            style: Style {
                colour: Colour::Red,
                width: Width::Medium,
                ..Style::default()
            },
            pixelate,
            cell: 16,
            ..Prefs::default()
        },
        panel: Default::default(),
        can_undo: true,
        can_redo: false,
    }
}

fn overlay_chrome(dark: bool, scale: f32) {
    let mut stage = Stage::new(dark, scale);
    let monitor = stage.monitor();
    for (mode, has_last) in [(Mode::Region, true), (Mode::Window, false)] {
        let strip = Strip {
            mode,
            monitor,
            avoid: None,
            has_last,
            show_settings: true,
        };
        let window = themed!(stage, StripWindow);
        set_strip(&window, &strip);
        let size = natural!(stage, window);
        let mut at = place_strip(&strip, size);
        at.origin.y = if mode == Mode::Region { 14 } else { 660 };
        stage.lay(&window, at);
    }
    let anchor = |x, y, width, height| Anchor {
        rect: rect(x, y, width, height),
        monitor,
    };
    let delay = themed!(stage, DelayWindow);
    let size = natural!(stage, delay);
    stage.lay(&delay, over(&anchor(100, 100, 300, 500), size));
    let panel = themed!(stage, PanelWindow);
    panel.set_heading("This window blocks capture.".into());
    panel.set_body("It appears black in screenshots and recordings.".into());
    let size = natural!(stage, panel);
    assert!(
        f64::from(size.1) > 60.0 * f64::from(scale),
        "room for the body: {size:?}"
    );
    stage.lay(&panel, over(&anchor(500, 200, 700, 200), size));
    let dialog = themed!(stage, DiscardWindow);
    let size = natural!(stage, dialog);
    stage.lay(&dialog, over(&anchor(500, 400, 700, 200), size));
    let countdown = themed!(stage, CountdownWindow);
    crate::countdown::paint(&countdown, 3, "Click to cancel", monitor.dpi, &stage.theme);
    let size = natural!(stage, countdown);
    stage.lay(&countdown, over(&anchor(100, 500, 300, 200), size));
    let tip = themed!(stage, TipWindow);
    tip.set_text("Region  1".into());
    let size = natural!(stage, tip);
    stage.lay(&tip, rect(600, 130, size.0, size.1));
    stage.save(&format!("overlay-{}", (scale * 100.0) as u32));
}

#[test]
fn overlay_chrome_light() {
    overlay_chrome(false, 1.0);
}

#[test]
fn overlay_chrome_dark() {
    overlay_chrome(true, 1.0);
}

#[test]
fn overlay_chrome_at_150_percent() {
    overlay_chrome(false, 1.5);
}

#[test]
fn overlay_chrome_dark_at_150_percent() {
    overlay_chrome(true, 1.5);
}

/// The toolbar beside a selection near each edge of the screen.
fn toolbars(dark: bool) {
    let mut stage = Stage::new(dark, 1.0);
    let monitor = stage.monitor();
    for selection in [
        rect(10, 10, 120, 60),
        rect(1150, 20, 120, 60),
        rect(10, 720, 40, 24),
        rect(1100, 740, 170, 55),
        rect(500, 300, 320, 180),
    ] {
        let window = themed!(stage, SelectionWindow);
        set_selection(&window, true);
        let anchor = Anchor {
            rect: selection,
            monitor,
        };
        let at = beside(&anchor, natural!(stage, window));
        assert_eq!(at.intersect(monitor.work), Some(at), "on the screen");
        stage.frame(selection);
        stage.lay(&window, at);
    }
    stage.save("toolbar-edges");
}

#[test]
fn toolbar_near_each_edge_light() {
    toolbars(false);
}

#[test]
fn toolbar_near_each_edge_dark() {
    toolbars(true);
}

fn tool_options(dark: bool) {
    let mut stage = Stage::new(dark, 1.0);
    let monitor = stage.monitor();
    for (i, (tool, pixelate)) in [
        (Tool::Arrow, false),
        (Tool::Select, false),
        (Tool::Box, false),
        (Tool::Line, false),
        (Tool::Pen, false),
        (Tool::Text, false),
        (Tool::Highlight, false),
        (Tool::Number, false),
        (Tool::Hide, false),
        (Tool::Hide, true),
        (Tool::Crop, false),
    ]
    .into_iter()
    .enumerate()
    {
        let window = themed!(stage, AnnotateWindow);
        set_annotate(&window, &controls(tool, pixelate));
        let size = natural!(stage, window);
        let column = if i < 8 { 10 } else { 600 };
        if tool == Tool::Hide {
            assert!(size.0 > 550, "room for the cell size: {size:?}");
        }
        let at = rect(column, 10 + (i as i32 % 8) * 95, size.0, size.1);
        assert!(size.0 < 680 && size.1 < 90, "{size:?}");
        stage.lay(&window, at);
    }
    let anchor = Anchor {
        rect: rect(700, 420, 500, 340),
        monitor,
    };
    let window = themed!(stage, AnnotateWindow);
    set_annotate(&window, &controls(Tool::Hide, true));
    let at = beside(&anchor, natural!(stage, window));
    assert_eq!(at.intersect(monitor.work), Some(at));
    stage.frame(anchor.rect);
    stage.lay(&window, at);
    stage.save("annotate-bars");
}

#[test]
fn annotate_bar_of_each_tool_light() {
    tool_options(false);
}

#[test]
fn annotate_bar_of_each_tool_dark() {
    tool_options(true);
}

fn text_entry(dark: bool) {
    let mut stage = Stage::new(dark, 1.0);
    for (serial, (text, px, y)) in [
        (
            "\u{110}\u{1eb7}t ch\u{1ed7} tr\u{1b0}\u{1edb}c th\u{1ee9} S\u{e1}u\nd\u{f2}ng hai",
            18,
            100,
        ),
        ("", 24, 400),
    ]
    .into_iter()
    .enumerate()
    {
        let under = Picture::new(400, 140, [255, 255, 255, 255].repeat(400 * 140)).expect("white");
        let text_box = TextBox {
            serial: serial as u64,
            rect: rect(200, y, 400, 140),
            initial: text.to_owned(),
            px,
            colour: Colour::Red.rgb(),
            background: under.into(),
        };
        let window = themed!(stage, TextWindow);
        set_text_box(&window, &text_box);
        window.show().expect("shown");
        window.invoke_focus_text();
        stage.lay(&window, text_box.rect);
    }
    stage.save("text-entry");
}

#[test]
fn text_entry_light() {
    text_entry(false);
}

#[test]
fn text_entry_dark() {
    text_entry(true);
}

#[test]
fn every_control_id_is_a_command() {
    for id in [
        "region",
        "window",
        "screen",
        "delay",
        "delay-3",
        "delay-5",
        "delay-10",
        "last-region",
        "app-settings",
        "close",
        "copy",
        "save",
        "edit",
        "annotate",
        "undo",
        "redo",
        "hide-solid",
        "hide-pixelate",
        "cell-smaller",
        "cell-larger",
        "done",
        "cancel",
        "keep",
        "discard",
        "text-done",
        "colour-0",
        "colour-5",
        "width-0",
        "width-2",
        "record",
        "rec-system",
        "rec-mic",
        "rec-clicks",
        "rec-countdown",
        "rec-start",
        "rec-format-mp4",
        "rec-format-gif",
    ] {
        assert!(action(id).is_some(), "{id}");
    }
    for tool in [
        "select",
        "arrow",
        "box",
        "ellipse",
        "line",
        "pen",
        "text",
        "highlight",
        "number",
        "hide",
        "crop",
    ] {
        assert!(
            matches!(action(&format!("tool-{tool}")), Some(Action::Tool(_))),
            "{tool}"
        );
    }
    assert_eq!(action("scrolling").is_some(), crate::SCROLLING_CAPTURE);
    assert_eq!(action("colour-11"), None);
    assert_eq!(action("nothing"), None);
}

#[test]
fn scrolling_buttons_follow_the_switch() {
    use i_slint_backend_testing::ElementQuery;
    std::thread::spawn(|| {
        let stage = Stage::new(false, 1.0);
        let has = |query: ElementQuery, wanted: &str| {
            let wanted = wanted.to_owned();
            query
                .match_predicate(move |e| e.accessible_id().is_some_and(|id| id == wanted.as_str()))
                .find_first()
                .is_some()
        };
        let strip = themed!(stage, StripWindow);
        set_strip(
            &strip,
            &Strip {
                mode: Mode::Region,
                monitor: stage.monitor(),
                avoid: None,
                has_last: true,
                show_settings: true,
            },
        );
        assert_eq!(
            has(ElementQuery::from_root(&strip), "cap-mode-scrolling"),
            crate::SCROLLING_CAPTURE
        );
        assert!(has(ElementQuery::from_root(&strip), "cap-mode-region"));
        assert!(has(ElementQuery::from_root(&strip), "cap-mode-record"));

        let bar = themed!(stage, SelectionWindow);
        set_selection(&bar, true);
        assert_eq!(
            has(ElementQuery::from_root(&bar), "cap-scrolling"),
            crate::SCROLLING_CAPTURE
        );
        assert!(has(ElementQuery::from_root(&bar), "cap-annotate"));
        assert!(has(ElementQuery::from_root(&bar), "cap-pin"));
    })
    .join()
    .expect("checked");
}

#[test]
fn the_capture_bar_has_the_captures_button_and_fits_a_small_screen() {
    use i_slint_backend_testing::{AccessibleRole, ElementQuery};
    std::thread::spawn(|| {
        let stage = Stage::new(false, 1.0);
        let strip = themed!(stage, StripWindow);
        let seen = Rc::new(RefCell::new(Vec::<String>::new()));
        let sink = Rc::clone(&seen);
        strip.on_act(move |id| sink.borrow_mut().push(id.to_string()));
        let mut shown = Strip {
            mode: Mode::Region,
            monitor: stage.monitor(),
            avoid: None,
            has_last: true,
            show_settings: true,
        };
        let button = |strip: &StripWindow| {
            ElementQuery::from_root(strip)
                .match_predicate(|e| e.accessible_id().as_deref() == Some("cap-library"))
                .find_first()
        };
        set_strip(&strip, &shown);
        let found = button(&strip).expect("the button");
        assert_eq!(found.accessible_role(), Some(AccessibleRole::Button));
        found.invoke_accessible_default_action();
        assert_eq!(seen.borrow().as_slice(), ["library"]);
        shown.show_settings = false;
        set_strip(&strip, &shown);
        assert!(button(&strip).is_none());
    })
    .join()
    .expect("checked");

    for dark in [false, true] {
        std::thread::spawn(move || {
            let mut stage = Stage::new(dark, 1.25);
            let strip = Strip {
                mode: Mode::Region,
                monitor: stage.monitor(),
                avoid: None,
                has_last: true,
                show_settings: true,
            };
            let window = themed!(stage, StripWindow);
            set_strip(&window, &strip);
            let size = natural!(stage, window);
            assert!(size.0 <= 1366, "wider than the screen: {}", size.0);
            let mut at = place_strip(&strip, size);
            at.origin.y = 14;
            stage.lay(&window, at);
            stage.save("library-bar-125");
        })
        .join()
        .expect("drawn");
    }
}

#[test]
fn strip_settings_button_follows_show_settings_and_emits_app_settings() {
    use i_slint_backend_testing::{AccessibleRole, ElementQuery};
    std::thread::spawn(|| {
        let stage = Stage::new(false, 1.0);
        let strip = themed!(stage, StripWindow);
        let seen = Rc::new(RefCell::new(Vec::<String>::new()));
        let sink = Rc::clone(&seen);
        strip.on_act(move |id| sink.borrow_mut().push(id.to_string()));
        set_strip(
            &strip,
            &Strip {
                mode: Mode::Region,
                monitor: stage.monitor(),
                avoid: None,
                has_last: true,
                show_settings: true,
            },
        );
        let button = ElementQuery::from_root(&strip)
            .match_predicate(|e| e.accessible_id().as_deref() == Some("cap-app-settings"))
            .find_first()
            .expect("settings button");
        assert_eq!(button.accessible_role(), Some(AccessibleRole::Button));
        assert_eq!(
            button.accessible_label().as_deref(),
            Some("Screen Capture settings")
        );
        assert_eq!(
            button.accessible_description().as_deref(),
            Some("Screen Capture settings")
        );
        button.invoke_accessible_default_action();
        assert_eq!(seen.borrow().as_slice(), ["app-settings"]);

        set_strip(
            &strip,
            &Strip {
                mode: Mode::Region,
                monitor: stage.monitor(),
                avoid: None,
                has_last: true,
                show_settings: false,
            },
        );
        let hidden = ElementQuery::from_root(&strip)
            .match_predicate(|e| e.accessible_id().as_deref() == Some("cap-app-settings"))
            .find_first();
        assert!(hidden.is_none(), "hidden while recording or counting down");
    })
    .join()
    .expect("checked");
}

fn choosers(dark: bool) {
    use crate::annotate::Panel;
    let mut stage = Stage::new(dark, 1.0);
    let mixing = Panel::Custom {
        rgb: [0x12, 0xAB, 0xEF],
        digits: 0,
    };
    for (i, (tool, panel)) in [
        (Tool::Arrow, Panel::Styles(3)),
        (Tool::Text, Panel::Styles(0)),
        (Tool::Box, mixing),
        (Tool::Highlight, Panel::Closed),
        (Tool::Line, Panel::Sample),
        (Tool::Ellipse, Panel::Styles(1)),
    ]
    .into_iter()
    .enumerate()
    {
        let window = themed!(stage, AnnotateWindow);
        let mut state = controls(tool, false);
        state.panel = panel;
        state.prefs.recent[0] = Some([200, 90, 30]);
        set_annotate(&window, &state);
        let size = natural!(stage, window);
        let (column, row) = (10 + (i as i32 % 2) * 640, 250 + (i as i32 / 2) * 260);
        let row = row.min(690);
        stage.lay(&window, rect(column, row, size.0, size.1));
        let trigger = window.get_trigger_x() as i32;
        if panel != Panel::Closed {
            // made after the bar is drawn: the stage draws into the newest window
            let popup = themed!(stage, AnnotatePopupWindow);
            set_popup(&popup, &state);
            let above = natural!(stage, popup);
            let top = row - 6 - above.1 as i32;
            stage.lay(&popup, rect(column + trigger, top, above.0, above.1));
        }
    }
    stage.save("choosers");
}

#[test]
fn choosers_light() {
    choosers(false);
}

#[test]
fn choosers_dark() {
    choosers(true);
}
