//! The page and the About notices, headless, driven by accessible id.
//! `TT_SHOTS=<folder>` also writes what the software renderer draws as PNG files.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{ElementHandle, ElementQuery};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{WindowAdapter, WindowEvent};
use slint::{PhysicalSize, Rgb8Pixel};
use tt_core::ModuleId;
use tt_core::settings::Theme;

use super::*;
use crate::controller::tests::{Setup, setup_with};
use crate::registry::tests::Fault;
use crate::view::View;
use crate::window::shell_tests::Headless;

const PAGE: i32 = 9;
const ABOUT: i32 = crate::catalog::TOOLS.len() as i32 + 5;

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
    notices(&window);
    refresh(&window, setup.controller.settings());
    window.show().expect("show");
    window
        .window()
        .set_size(slint::LogicalSize::new(960.0, 2000.0));
    window.set_page(PAGE);
    (window, view)
}

#[test]
fn the_page_has_the_button_the_shortcut_and_the_hours() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup);
    assert_eq!(
        get(&window, "open-converter").accessible_enabled(),
        Some(true)
    );
    assert_eq!(
        get(&window, "shortcut-open-converter-keys")
            .accessible_value()
            .as_deref(),
        Some("Not set")
    );
    let value = |id| get(&window, id).accessible_value();
    assert_eq!(value("work-start").as_deref(), Some("09:00"));
    assert_eq!(value("work-end").as_deref(), Some("17:00"));
    let state = window.global::<ConverterState>();
    assert!(state.get_zone_data().contains(converter::tzdb_version()));
    assert!(state.get_city_names().contains(converter::ATTRIBUTION));
    assert!(state.get_city_names().contains(converter::data_date()));
}

#[test]
fn switched_off_the_rows_and_the_button_are_disabled() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, view) = open(&mut setup);
    setup.controller.set_enabled(ModuleId::Converter, false);
    view.refresh(&window, &mut setup.controller);
    for id in ["open-converter", "work-start", "work-end"] {
        assert_eq!(get(&window, id).accessible_enabled(), Some(false), "{id}");
    }
}

#[test]
fn the_start_stays_before_the_end() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup);
    let saved = Rc::new(RefCell::new(Vec::new()));
    let log = saved.clone();
    wire_hours(&window, move |start, end| {
        log.borrow_mut().push((start, end))
    });
    let state = window.global::<ConverterState>();
    // 17:00 to 17:00, then an end of 09:00
    state.invoke_choose_work_start(17);
    assert_eq!(state.get_hours_error(), BAD_HOURS);
    state.invoke_choose_work_end(8);
    assert_eq!(state.get_hours_error(), BAD_HOURS);
    assert!(saved.borrow().is_empty());
    assert_eq!(state.get_work_start(), 9, "the old hour is kept");
    state.invoke_choose_work_end(23);
    assert_eq!(state.get_hours_error(), "");
    state.invoke_choose_work_start(0);
    assert_eq!(*saved.borrow(), [(9, 24), (0, 17)]);
}

#[test]
fn about_shows_the_data_notices() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup);
    window.set_page(ABOUT);
    // the notices sit behind one row
    ElementQuery::from_root(&window)
        .match_predicate(|e| e.accessible_id().is_some_and(|id| id == "licences"))
        .find_first()
        .expect("the licences row")
        .invoke_accessible_default_action();
    let shows = |part: &str| {
        let part = part.to_owned();
        ElementQuery::from_root(&window)
            .match_predicate(move |e| {
                e.accessible_label()
                    .is_some_and(|label| label.contains(part.as_str()))
            })
            .find_first()
            .is_some()
    };
    assert!(shows(converter::tzdb_version()));
    assert!(shows(converter::ATTRIBUTION));
}

struct Shot {
    page: i32,
    size: (u32, u32),
    dark: bool,
    on: bool,
    refused: bool,
}

/// Draws one page on its own thread: a platform can be set once per thread.
fn draw(name: &'static str, shot: Shot) {
    std::thread::spawn(move || {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(screen.clone()))).expect("a new thread");
        let mut setup = setup_with(Fault::None, &[]);
        setup.controller.set_enabled(ModuleId::Converter, shot.on);
        let window = MainWindow::new().expect("window");
        let _view = View::new(&window, &mut setup.controller);
        notices(&window);
        refresh(&window, setup.controller.settings());
        if shot.refused {
            window
                .global::<ConverterState>()
                .set_hours_error(BAD_HOURS.into());
        }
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
    let page = |dark, on, size, refused| Shot {
        page: PAGE,
        size,
        dark,
        on,
        refused,
    };
    draw("page-light", page(false, true, (960, 640), false));
    draw("page-dark", page(true, true, (960, 640), false));
    draw("page-off", page(false, false, (960, 640), false));
    draw("page-min", page(false, true, (720, 480), false));
    draw("page-min-tall-error", page(false, true, (720, 900), true));
    let about = |dark, size| Shot {
        page: ABOUT,
        size,
        dark,
        on: true,
        refused: false,
    };
    draw("page-about-light", about(false, (960, 640)));
    draw("page-about-dark-min", about(true, (720, 480)));
}
