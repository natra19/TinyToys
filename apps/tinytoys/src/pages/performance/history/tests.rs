//! The History group, headless, driven by accessible id.
//! `TT_SHOTS=<folder>` also writes what the software renderer draws as PNG files.

use std::cell::RefCell;
use std::rc::Rc;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{WindowAdapter, WindowEvent};
use slint::{ComponentHandle, PhysicalSize, Rgb8Pixel};
use tt_core::ModuleId;
use tt_core::settings::{Performance, Theme};

use super::*;
use crate::controller::tests::setup_with;
use crate::registry::tests::Fault;
use crate::view::View;
use crate::window::shell_tests::Headless;

use super::super::tests::{PAGE, find, get, open, save};

#[test]
fn the_group_shows_the_settings_and_sizes() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup);
    refresh(&window, true, HistoryDays::Thirty, true);
    assert_eq!(
        get(&window, "set-record-history").accessible_checked(),
        Some(true)
    );
    assert_eq!(
        get(&window, "set-history-days-30").accessible_item_selected(),
        Some(true)
    );
    assert_eq!(size_text(12 * 1024 * 1024), "Using 12 MB on this PC");
    window
        .global::<PerformanceState>()
        .set_history_size(size_text(0).into());
    assert_eq!(
        get(&window, "set-history-size")
            .accessible_label()
            .as_deref(),
        Some("Using 0 KB on this PC")
    );
}

#[test]
fn clear_asks_first_and_cancel_keeps_the_history() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup);
    let cleared = Rc::new(RefCell::new(0));
    let count = cleared.clone();
    window
        .global::<PerformanceState>()
        .on_clear_history(move || *count.borrow_mut() += 1);
    get(&window, "set-history-clear").invoke_accessible_default_action();
    get(&window, "dlg-cancel").invoke_accessible_default_action();
    assert!(find(&window, "dlg-cancel").is_none());
    assert_eq!(*cleared.borrow(), 0);
    get(&window, "set-history-clear").invoke_accessible_default_action();
    get(&window, "dlg-confirm").invoke_accessible_default_action();
    assert_eq!(*cleared.borrow(), 1);
}

#[test]
fn clear_works_with_the_tool_switched_off() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, view) = open(&mut setup);
    setup.controller.set_enabled(ModuleId::Performance, false);
    view.refresh(&window, &mut setup.controller);
    assert_eq!(
        get(&window, "set-record-history").accessible_enabled(),
        Some(false)
    );
    assert_eq!(
        get(&window, "set-history-clear").accessible_enabled(),
        Some(true)
    );
}

#[test]
fn the_choices_change_their_settings() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup);
    let saved = Rc::new(RefCell::new(Performance::default()));
    let log = saved.clone();
    wire_choices(&window, move |change| change(&mut log.borrow_mut()));
    let state = window.global::<PerformanceState>();
    state.invoke_set_record_history(true);
    state.invoke_choose_history_days(2);
    state.invoke_choose_history_days(3);
    let expected = Performance {
        record_history: true,
        history_days: HistoryDays::Thirty,
        ..Performance::default()
    };
    assert_eq!(*saved.borrow(), expected);
}

const HEIGHT: u32 = 2000;

/// The group on its page, drawn tall so that it is whole.
fn draw(name: &'static str, width: u32, dark: bool, failed: bool) {
    std::thread::spawn(move || {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(screen.clone()))).expect("a new thread");
        let mut setup = setup_with(Fault::None, &[]);
        let window = MainWindow::new().expect("window");
        let _view = View::new(&window, &mut setup.controller);
        super::super::refresh(
            &window,
            setup.controller.settings(),
            &performance::Shared::default(),
        );
        refresh(&window, true, HistoryDays::Seven, failed);
        window
            .global::<PerformanceState>()
            .set_history_size(size_text(12 * 1024 * 1024).into());
        let theme = if dark { Theme::Dark } else { Theme::Light };
        crate::window::apply(&window, theme);
        window.set_page(PAGE);
        window.show().expect("show");
        screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
        screen.set_size(PhysicalSize::new(width, HEIGHT));
        let mut pixels = vec![Rgb8Pixel::default(); (width * HEIGHT) as usize];
        for _ in 0..3 {
            slint::platform::update_timers_and_animations();
            screen.request_redraw();
            screen.draw_if_needed(|renderer| {
                renderer.render(&mut pixels, width as usize);
            });
        }
        save(name, (width, HEIGHT), &pixels);
    })
    .join()
    .expect("drawn");
}

#[test]
fn the_group_draws() {
    for (name, dark, failed) in [
        ("set-history-light", false, false),
        ("set-history-dark", true, false),
        ("set-history-fail-light", false, true),
        ("set-history-fail-dark", true, true),
    ] {
        draw(name, 960, dark, failed);
    }
    draw("set-history-min-light", 720, false, false);
    draw("set-history-min-dark", 720, true, false);
}
