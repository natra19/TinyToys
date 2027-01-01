//! The Overlay group, headless.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{ElementHandle, ElementQuery};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{PhysicalSize, Rgb8Pixel};
use tt_core::ModuleId;
use tt_core::settings::Performance;
use tt_win::window_style::{Monitor, Rect};

use super::*;
use crate::catalog::index_of;
use crate::controller::tests::setup_with;
use crate::hotkeys::tests::hotkey;
use crate::registry::tests::Fault;
use crate::ui::{OverlayItem, Tokens};
use crate::view::View;
use crate::window::shell_tests::Headless;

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
        .set_size(slint::LogicalSize::new(960.0, 3600.0));
    window.set_page(7);
    (window, view)
}

const HEADER: &str = "set-perf-overlay-metrics";

fn expand(window: &MainWindow) {
    wire_metrics(window, |_| {});
    get(window, HEADER).invoke_accessible_default_action();
}

fn ids(window: &MainWindow) -> Vec<String> {
    let rows = window.global::<PerformanceOverlayState>().get_metrics();
    rows.iter().map(|row| row.id.into()).collect()
}

#[test]
fn the_group_shows_the_stored_choices() {
    let (window, _view) = open();
    expand(&window);
    assert_eq!(
        get(&window, "set-perf-overlay-show").accessible_checked(),
        Some(false)
    );
    assert_eq!(
        get(&window, "set-perf-overlay-layout-compact").accessible_checked(),
        Some(true)
    );
    for id in [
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
        Some("Preview: FPS 144, CPU 34%, CPU temp 58°C, GPU 61%, GPU temp 67°C, RAM 9.2 GB")
    );
}

#[test]
fn a_metric_this_pc_cannot_give_is_disabled_with_the_reason() {
    let (window, _view) = open();
    expand(&window);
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
        Some("Preview: FPS 144, CPU 34%, CPU temp 58°C, GPU temp 67°C, RAM 9.2 GB")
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
    state.invoke_choose_corner(7);
    state.invoke_choose_monitor(1);
    state.invoke_set_opacity(70);
    state.invoke_choose_size(2);
    state.invoke_choose_show(1);
    state.invoke_set_metric("cpu".into(), false);
    state.invoke_set_metric("net".into(), true);
    state.invoke_choose_background(2);
    state.invoke_choose_accent(2);
    state.invoke_choose_labels(1);
    state.invoke_choose_graph_style(1);
    state.invoke_choose_history(2);
    state.invoke_set_offset_x(-24);
    state.invoke_set_offset_y(40);
    state.invoke_set_graph("cpu".into(), false);
    state.invoke_move_metric("cpu".into(), "fps".into());
    // unknown and out of range
    state.invoke_move_metric("cpu".into(), "later".into());
    state.invoke_set_offset_x(4001);
    // out of range: nothing
    state.invoke_choose_corner(8);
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
        metrics: ["fps", "cpu_temp", "gpu", "gpu_temp", "ram", "net"]
            .map(str::to_owned)
            .to_vec(),
        background: OverlayBackground::None,
        accent: OverlayAccent::Load,
        labels: OverlayLabels::Icons,
        graph_style: OverlayGraphStyle::Bars,
        history_seconds: OverlayHistorySeconds::Sixty,
        offset_x: -24,
        offset_y: 40,
        graphs: Overlay::default()
            .graphs
            .into_iter()
            .filter(|id| id != "cpu")
            .collect(),
        order: {
            let mut order = Overlay::default().order;
            order.swap(0, 1);
            order
        },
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
fn a_metric_this_pc_cannot_give_is_disabled_and_says_why() {
    let (window, _view) = open();
    expand(&window);
    show_metrics(&window, &Overlay::default(), |metric| {
        matches!(metric, Metric::Fps | Metric::FrameTime | Metric::Low1).then_some("FPS is off")
    });
    // what cannot be had goes last, what is on stays first
    let ids = ids(&window);
    assert_eq!(ids[..2], ["cpu", "cpu_temp"]);
    assert_eq!(ids[11..], ["fps", "frametime", "low1"]);
    let fps = get(&window, "set-perf-overlay-metric-fps");
    assert_eq!(fps.accessible_enabled(), Some(false));
    assert_eq!(
        fps.accessible_label().as_deref(),
        Some("FPS, Not available: FPS is off")
    );
}

/// Every option the page stores changes what the preview draws.
#[test]
fn every_option_changes_the_preview() {
    let (window, _view) = open();
    let drawn = |settings: &Overlay| {
        show_metrics(&window, settings, |_| None);
        let state = window.global::<PerformanceOverlayState>();
        let items: Vec<OverlayItem> = state.get_preview_items().iter().collect();
        (state.get_preview(), items)
    };
    let traces = Overlay {
        layout: OverlayLayout::Traces,
        ..Overlay::default()
    };
    let usual = drawn(&traces);
    let changes: [fn(&mut Overlay); 9] = [
        |o| o.layout = OverlayLayout::Solo,
        |o| o.background = OverlayBackground::None,
        |o| o.size = OverlaySize::Large,
        |o| o.accent = OverlayAccent::Single,
        |o| o.labels = OverlayLabels::Icons,
        |o| o.graph_style = OverlayGraphStyle::Bars,
        |o| o.history_seconds = OverlayHistorySeconds::Fifteen,
        |o| o.graphs.clear(),
        |o| o.metrics = vec!["ram".to_owned()],
    ];
    for (at, change) in changes.into_iter().enumerate() {
        let mut settings = traces.clone();
        change(&mut settings);
        // plots are new pictures each time: compare what is not one
        assert_ne!(
            format!("{:?}", drawn(&settings)),
            format!("{usual:?}"),
            "change {at}"
        );
    }
}

#[test]
fn the_four_cards_are_choices_and_the_chosen_one_says_so() {
    let (window, _view) = open();
    for (id, checked) in [
        ("set-perf-overlay-layout-compact", true),
        ("set-perf-overlay-layout-expanded", false),
        ("set-perf-overlay-layout-traces", false),
        ("set-perf-overlay-layout-solo", false),
    ] {
        assert_eq!(get(&window, id).accessible_checked(), Some(checked), "{id}");
    }
}

#[test]
fn the_metrics_are_one_line_until_opened_and_the_summary_follows() {
    let (window, _view) = open();
    let settings = Overlay::default();
    wire_metrics(&window, |_| {});
    let header = get(&window, HEADER);
    assert_eq!(header.accessible_expanded(), Some(false));
    assert!(find(&window, "set-perf-overlay-metric-cpu").is_none());
    assert_eq!(
        header.accessible_label().as_deref(),
        Some("Metrics: FPS, CPU, CPU temp, GPU, GPU temp, RAM, 6 of 14")
    );

    // by pointer, then by both keys on the line that now has the focus
    let at = header.absolute_position();
    let size = header.size();
    let centre = slint::LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    let dispatch = |event| window.window().dispatch_event(event);
    let button = PointerEventButton::Left;
    dispatch(WindowEvent::PointerPressed {
        position: centre,
        button,
    });
    dispatch(WindowEvent::PointerReleased {
        position: centre,
        button,
    });
    let expanded = || get(&window, HEADER).accessible_expanded();
    assert_eq!(expanded(), Some(true));
    assert!(find(&window, "set-perf-overlay-metric-cpu").is_some());
    let press = |text: &str| {
        let text: slint::SharedString = text.into();
        dispatch(WindowEvent::KeyPressed { text: text.clone() });
        dispatch(WindowEvent::KeyReleased { text });
        slint::platform::update_timers_and_animations();
    };
    for (key, open) in [("\n", false), (" ", true)] {
        press(key);
        assert_eq!(expanded(), Some(open), "{key:?}");
    }

    let fewer = Overlay {
        metrics: vec!["ram".to_owned(), "cpu".to_owned()],
        ..settings.clone()
    };
    show_metrics(&window, &fewer, |_| None);
    let label = get(&window, HEADER).accessible_label();
    assert_eq!(label.as_deref(), Some("Metrics: CPU, RAM, 2 of 14"));
    let none = Overlay {
        metrics: Vec::new(),
        ..settings
    };
    show_metrics(&window, &none, |_| None);
    let label = get(&window, HEADER).accessible_label();
    assert_eq!(label.as_deref(), Some("Metrics: None chosen, 0 of 14"));
}

#[test]
fn a_checked_box_keeps_its_row_until_the_list_is_opened_again() {
    let (window, _view) = open();
    expand(&window);
    let opened = ids(&window);
    let settings = Overlay {
        metrics: vec!["vram".to_owned()],
        ..Overlay::default()
    };
    show_metrics(&window, &settings, |_| None);
    assert_eq!(ids(&window), opened);
    get(&window, HEADER).invoke_accessible_default_action();
    get(&window, HEADER).invoke_accessible_default_action();
    assert_eq!(ids(&window)[0], "vram");
}

/// The keyboard stays on the moved row, so that one can keep moving it.
#[test]
fn a_moved_row_keeps_the_keyboard() {
    let (window, _view) = open();
    let saved = Rc::new(RefCell::new(Performance::default()));
    let log = saved.clone();
    let weak = window.as_weak();
    wire_choices(&window, move |change| {
        change(&mut log.borrow_mut());
        if let Some(window) = weak.upgrade() {
            show_metrics(&window, &log.borrow().overlay, |_| None);
        }
    });
    get(&window, HEADER).invoke_accessible_default_action();
    get(&window, "set-perf-overlay-down-cpu").invoke_accessible_default_action();
    slint::platform::update_timers_and_animations();
    let space: slint::SharedString = " ".into();
    let dispatch = |event| window.window().dispatch_event(event);
    dispatch(WindowEvent::KeyPressed {
        text: space.clone(),
    });
    dispatch(WindowEvent::KeyReleased { text: space });
    let order = &saved.borrow().overlay.order;
    let cpu = order.iter().position(|id| id == "cpu");
    assert_eq!(cpu, Some(3), "{order:?}");
}

/// The page at the smallest main window and at the usual size, in both themes and in high
/// contrast; `TT_SHOTS=<folder>` writes `settings-overlay-*.png`.
#[test]
fn draws_the_page() {
    for theme in ["light", "dark", "contrast"] {
        for (width, height, scale, layout) in [
            (960.0, 2300.0, 1.0, OverlayLayout::Traces),
            (720.0, 2400.0, 1.0, OverlayLayout::Compact),
            (720.0, 2500.0, 1.5, OverlayLayout::Traces),
        ] {
            for open in [false, true] {
                std::thread::spawn(move || page_shot(theme, (width, height), scale, layout, open))
                    .join()
                    .expect("scene");
            }
        }
    }
}

fn page_shot(
    theme: &str,
    (width, height): (f32, f32),
    scale: f32,
    layout: OverlayLayout,
    open: bool,
) {
    let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(screen.clone()))).expect("a new thread");
    let mut setup = setup_with(Fault::None, &[]);
    let window = MainWindow::new().expect("window");
    let _view = View::new(&window, &mut setup.controller);
    let tokens = window.global::<Tokens>();
    tokens.set_dark(theme != "light");
    tokens.set_high_contrast(theme == "contrast");
    screen.dispatch_event(WindowEvent::ScaleFactorChanged {
        scale_factor: scale,
    });
    let size = PhysicalSize::new((width * scale) as u32, (height * scale) as u32);
    window.show().expect("show");
    screen.set_size(size);
    window.set_page(7);
    let settings = Overlay {
        layout,
        ..Overlay::default()
    };
    refresh(&window, &settings, &Shared::default());
    if open {
        expand(&window);
    }
    let mut pixels = vec![Rgb8Pixel::default(); (size.width * size.height) as usize];
    for _ in 0..4 {
        slint::platform::update_timers_and_animations();
        screen.request_redraw();
        screen.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, size.width as usize);
        });
    }
    let Some(folder) = std::env::var_os("TT_SHOTS") else {
        return;
    };
    let state = if open { "open" } else { "closed" };
    let percent = (scale * 100.0) as u32;
    let name = format!("settings-overlay-{width}-{percent}-{theme}-{state}.png");
    let file = std::fs::File::create(std::path::Path::new(&folder).join(name)).expect("file");
    let mut encoder = png::Encoder::new(file, size.width, size.height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    let mut writer = encoder.write_header().expect("header");
    writer.write_image_data(&bytes).expect("pixels");
}
