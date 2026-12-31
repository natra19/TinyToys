//! The Overlay group, headless.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{ElementHandle, ElementQuery};
use tt_core::ModuleId;
use tt_core::settings::Performance;
use tt_win::window_style::{Monitor, Rect};

use super::*;
use crate::catalog::index_of;
use crate::controller::tests::setup_with;
use crate::hotkeys::tests::hotkey;
use crate::registry::tests::Fault;
use crate::view::View;

fn display(id: &str, primary: bool) -> Display {
    let bounds = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    Display {
        id: id.to_owned(),
        monitor: Monitor {
            work: bounds,
            bounds,
            dpi: 96,
        },
        primary,
    }
}

fn find(window: &MainWindow, id: &str) -> Option<ElementHandle> {
    let wanted = id.to_owned();
    ElementQuery::from_root(window)
        .match_predicate(move |e| e.accessible_id().is_some_and(|i| i == wanted.as_str()))
        .find_first()
}

fn get(window: &MainWindow, id: &str) -> ElementHandle {
    find(window, id).unwrap_or_else(|| panic!("no element with accessible-id {id}"))
}

fn open() -> (MainWindow, View) {
    i_slint_backend_testing::init_no_event_loop();
    let mut setup = setup_with(Fault::None, &[]);
    let window = MainWindow::new().expect("window");
    let view = View::new(&window, &mut setup.controller);
    refresh(
        &window,
        &setup.controller.settings().performance.overlay,
        &Shared::default(),
    );
    window.show().expect("show");
    window
        .window()
        .set_size(slint::LogicalSize::new(960.0, 2000.0));
    window.set_page(7);
    (window, view)
}

#[test]
fn the_group_shows_the_stored_choices() {
    let (window, _view) = open();
    assert_eq!(
        get(&window, "set-perf-overlay-show").accessible_checked(),
        Some(false)
    );
    for id in [
        "set-perf-overlay-layout-compact",
        "set-perf-overlay-size-medium",
        "set-perf-overlay-when-always",
    ] {
        assert_eq!(
            get(&window, id).accessible_item_selected(),
            Some(true),
            "{id}"
        );
    }
    assert_eq!(
        get(&window, "set-perf-overlay-corner")
            .accessible_value()
            .as_deref(),
        Some("Top left")
    );
    assert_eq!(
        get(&window, "set-perf-overlay-opacity")
            .accessible_value()
            .as_deref(),
        Some("85")
    );
    assert_eq!(
        get(&window, "set-perf-overlay-metric-cpu").accessible_checked(),
        Some(true)
    );
    assert_eq!(
        get(&window, "set-perf-overlay-metric-fps").accessible_checked(),
        Some(true)
    );
    assert!(find(&window, "shortcut-toggle-overlay-keys").is_some());
    assert_eq!(
        get(&window, "set-perf-overlay-preview")
            .accessible_label()
            .as_deref(),
        Some("Preview: FPS 144, CPU 34%, GPU 61%, GPU temp 67°C, RAM 9.2 GB")
    );
}

#[test]
fn a_metric_this_pc_cannot_give_is_disabled_with_the_reason() {
    let (window, _view) = open();
    let settings = Overlay::default();
    show_metrics(&window, &settings, |metric| {
        (metric == Metric::Gpu).then_some("this PC has no GPU counters")
    });
    let gpu = get(&window, "set-perf-overlay-metric-gpu");
    assert_eq!(gpu.accessible_enabled(), Some(false));
    assert_eq!(gpu.accessible_checked(), Some(false));
    assert_eq!(
        gpu.accessible_label().as_deref(),
        Some("GPU, Not available: this PC has no GPU counters")
    );
    assert_eq!(
        get(&window, "set-perf-overlay-metric-cpu").accessible_enabled(),
        Some(true)
    );
    assert_eq!(
        get(&window, "set-perf-overlay-preview")
            .accessible_label()
            .as_deref(),
        Some("Preview: FPS 144, CPU 34%, GPU temp 67°C, RAM 9.2 GB")
    );
}

#[test]
fn a_stored_monitor_that_is_missing_is_still_listed() {
    let displays = [display("a", true), display("b", false)];
    let (names, values, current) = monitor_choices(&OverlayMonitor::Active, &displays);
    assert_eq!(
        names,
        [
            "Monitor of the active window",
            "Monitor 1: 1920 × 1080, primary",
            "Monitor 2: 1920 × 1080"
        ]
    );
    assert_eq!((values.len(), current), (3, 0));
    let stored = OverlayMonitor::Device("b".to_owned());
    assert_eq!(monitor_choices(&stored, &displays).2, 2);
    let gone = OverlayMonitor::Device("c".to_owned());
    let (names, values, current) = monitor_choices(&gone, &displays);
    assert_eq!(names[3], "Missing monitor (the primary is used)");
    assert_eq!((values[3].as_str(), current), ("c", 3));
}

#[test]
fn choices_change_only_their_own_setting() {
    let (window, _view) = open();
    let saved = Rc::new(RefCell::new(Performance::default()));
    let log = saved.clone();
    wire_choices(&window, move |change| change(&mut log.borrow_mut()));
    let displays = [display("a", true)];
    show_monitors(&window, &OverlayMonitor::Active, &displays);
    let state = window.global::<PerformanceOverlayState>();
    state.invoke_choose_layout(1);
    state.invoke_choose_corner(3);
    state.invoke_choose_monitor(1);
    state.invoke_set_opacity(70);
    state.invoke_choose_size(2);
    state.invoke_choose_show(1);
    state.invoke_set_metric("cpu".into(), false);
    state.invoke_set_metric("net".into(), true);
    // out of range: nothing
    state.invoke_choose_corner(4);
    state.invoke_choose_monitor(9);
    state.invoke_set_opacity(69);
    let mut expected = Performance::default();
    expected.overlay = Overlay {
        layout: OverlayLayout::Expanded,
        corner: OverlayCorner::BottomRight,
        monitor: OverlayMonitor::Device("a".to_owned()),
        opacity: 70,
        size: OverlaySize::Large,
        show: OverlayShow::Fullscreen,
        metrics: ["fps", "gpu", "gpu_temp", "ram", "net"]
            .map(str::to_owned)
            .to_vec(),
        ..expected.overlay
    };
    assert_eq!(*saved.borrow(), expected);
}

#[test]
fn the_overlay_shortcut_has_a_fallback_and_refuses_conflicts() {
    let toggle = index_of("toggle-overlay").expect("known action");
    let taken = setup_with(Fault::None, &["Alt+Shift+O"]);
    assert_eq!(
        taken.controller.row(toggle).error,
        "Alt+Shift+O is in use. Using Ctrl+Alt+O for now."
    );
    let mut setup = setup_with(Fault::None, &[]);
    assert_eq!(
        setup
            .controller
            .set_hotkey(toggle, Some(hotkey("Alt+Shift+M"))),
        Err("Alt+Shift+M is used by Performance: Open Performance. Choose another.".to_owned())
    );
    let pick = index_of("pick-color").expect("known action");
    assert_eq!(
        setup
            .controller
            .set_hotkey(pick, Some(hotkey("Alt+Shift+O"))),
        Err("Alt+Shift+O is used by Performance: Show or hide overlay. Choose another.".to_owned())
    );
    setup.controller.set_enabled(ModuleId::Performance, false);
    assert_eq!(setup.controller.row(toggle).status, "Tool off");
}

#[test]
fn the_fps_metrics_come_first_and_are_disabled_without_access() {
    let (window, _view) = open();
    show_metrics(&window, &Overlay::default(), |metric| {
        matches!(metric, Metric::Fps | Metric::FrameTime | Metric::Low1).then_some("FPS is off")
    });
    let rows = window.global::<PerformanceOverlayState>().get_metrics();
    let first: Vec<String> = (0..3)
        .filter_map(|at| rows.row_data(at))
        .map(|row| row.id.into())
        .collect();
    assert_eq!(first, ["fps", "frametime", "low1"]);
    let fps = get(&window, "set-perf-overlay-metric-fps");
    assert_eq!(fps.accessible_enabled(), Some(false));
    assert_eq!(
        fps.accessible_label().as_deref(),
        Some("FPS, Not available: FPS is off")
    );
}
