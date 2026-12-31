//! The page, headless, driven by accessible id.
//! `TT_SHOTS=<folder>` also writes what the software renderer draws as PNG files.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{ElementHandle, ElementQuery};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{WindowAdapter, WindowEvent};
use slint::{PhysicalSize, Rgb8Pixel};
use tt_core::ModuleId;
use tt_core::settings::{DiffView, Indent, Theme};

use super::*;
use crate::controller::tests::{Setup, setup_with};
use crate::registry::tests::Fault;
use crate::view::View;
use crate::window::shell_tests::Headless;

const PAGE: i32 = 8;

fn find(window: &MainWindow, id: &str) -> Option<ElementHandle> {
    let wanted = id.to_owned();
    ElementQuery::from_root(window)
        .match_predicate(move |e| e.accessible_id().is_some_and(|i| i == wanted.as_str()))
        .find_first()
}

fn get(window: &MainWindow, id: &str) -> ElementHandle {
    find(window, id).unwrap_or_else(|| panic!("no element with accessible-id {id}"))
}

fn open(setup: &mut Setup) -> (MainWindow, View) {
    i_slint_backend_testing::init_no_event_loop();
    let window = MainWindow::new().expect("window");
    let view = View::new(&window, &mut setup.controller);
    refresh(&window, setup.controller.settings());
    window.show().expect("show");
    window
        .window()
        .set_size(slint::LogicalSize::new(960.0, 2000.0));
    window.set_page(PAGE);
    (window, view)
}

#[test]
fn the_page_has_the_button_the_shortcut_and_the_options() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup);
    assert_eq!(
        get(&window, "open-compare-format").accessible_enabled(),
        Some(true)
    );
    assert_eq!(
        get(&window, "shortcut-open-compare-format-keys")
            .accessible_value()
            .as_deref(),
        Some("Not set")
    );
    let value = |id| get(&window, id).accessible_value();
    assert_eq!(value("default-indent").as_deref(), Some("2 spaces"));
    assert_eq!(value("default-diff-view").as_deref(), Some("Side by side"));
}

#[test]
fn switched_off_the_options_and_the_button_are_disabled() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, view) = open(&mut setup);
    setup.controller.set_enabled(ModuleId::CompareFormat, false);
    view.refresh(&window, &mut setup.controller);
    for id in ["open-compare-format", "default-indent", "default-diff-view"] {
        assert_eq!(get(&window, id).accessible_enabled(), Some(false), "{id}");
    }
}

/// The open window writes its choices to the same table; the page follows them.
#[test]
fn the_lists_follow_the_settings() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup);
    setup.controller.edit(|settings| {
        settings.compare_format.indent = Indent::Tab;
        settings.compare_format.diff_view = DiffView::Unified;
    });
    refresh(&window, setup.controller.settings());
    let value = |id| get(&window, id).accessible_value();
    assert_eq!(value("default-indent").as_deref(), Some("Tab"));
    assert_eq!(value("default-diff-view").as_deref(), Some("Unified"));
}

#[test]
fn a_choice_changes_only_its_own_setting() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup);
    let saved = Rc::new(RefCell::new(CompareFormat::default()));
    let log = saved.clone();
    wire_choices(&window, move |change| change(&mut log.borrow_mut()));
    let state = window.global::<CompareFormatState>();
    state.invoke_choose_indent(1);
    state.invoke_choose_diff_view(1);
    state.invoke_choose_indent(3);
    state.invoke_choose_diff_view(-1);
    let expected = CompareFormat {
        indent: Indent::Four,
        diff_view: DiffView::Unified,
        ..CompareFormat::default()
    };
    assert_eq!(*saved.borrow(), expected);
}

struct Shot {
    page: i32,
    size: (u32, u32),
    dark: bool,
    on: bool,
}

/// Draws one page on its own thread: a platform can be set once per thread.
fn draw(name: &'static str, shot: Shot) {
    std::thread::spawn(move || {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(screen.clone()))).expect("a new thread");
        let mut setup = setup_with(Fault::None, &[]);
        setup
            .controller
            .set_enabled(ModuleId::CompareFormat, shot.on);
        let window = MainWindow::new().expect("window");
        let _view = View::new(&window, &mut setup.controller);
        refresh(&window, setup.controller.settings());
        let theme = if shot.dark { Theme::Dark } else { Theme::Light };
        crate::window::apply(&window, theme);
        window.set_page(shot.page);
        window.show().expect("show");
        screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
        let (width, height) = shot.size;
        screen.set_size(PhysicalSize::new(width, height));
        let mut pixels = vec![Rgb8Pixel::default(); (width * height) as usize];
        for _ in 0..3 {
            slint::platform::update_timers_and_animations();
            screen.request_redraw();
            screen.draw_if_needed(|renderer| {
                renderer.render(&mut pixels, width as usize);
            });
        }
        save(name, shot.size, &pixels);
    })
    .join()
    .expect("drawn");
}

fn save(name: &str, (width, height): (u32, u32), pixels: &[Rgb8Pixel]) {
    let Some(folder) = std::env::var_os("TT_SHOTS") else {
        return;
    };
    let path = std::path::Path::new(&folder).join(format!("{name}.png"));
    let file = std::fs::File::create(path).expect("file");
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    let mut writer = encoder.write_header().expect("header");
    writer.write_image_data(&bytes).expect("pixels");
}

#[test]
fn the_page_draws() {
    let page = |dark, on, size| Shot {
        page: PAGE,
        size,
        dark,
        on,
    };
    draw("page-light", page(false, true, (960, 640)));
    draw("page-dark", page(true, true, (960, 640)));
    draw("page-off", page(false, false, (960, 640)));
    draw("page-min", page(false, true, (720, 480)));
    draw("page-min-tall", page(false, true, (720, 760)));
    let overview = |dark, size| Shot {
        page: 0,
        size,
        dark,
        on: true,
    };
    draw("page-overview-light", overview(false, (960, 640)));
    draw("page-overview-dark-min", overview(true, (720, 480)));
}
