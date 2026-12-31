//! A picture of every settings page and drawn state, light and dark.
//! `TT_SHOTS=<folder>` writes them as PNG files; without it the pages are only drawn.

use i_slint_backend_testing::{ElementHandle, ElementQuery};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{WindowAdapter, WindowEvent};
use slint::{ComponentHandle, Model, ModelRc, PhysicalSize, Rgb8Pixel, VecModel};
use tt_core::ModuleId;
use tt_core::settings::Theme;

use super::Headless;
use crate::controller::tests::{Setup, setup_with};
use crate::modules::Shared;
use crate::registry::tests::Fault;
use crate::ui::{
    AdvancedCopyState, AlwaysOnTopState, AppState, AwakeState, ColorPickerState, HttpClientState,
    MainWindow, NoticeWindow, PerformanceOverlayState, PerformanceState, PinnedItem, RecentColor,
    Tokens, Tool,
};
use crate::view::View;

const ADVANCED_COPY: i32 = 3;
const ALWAYS_ON_TOP: i32 = 5;
const COLOR_PICKER: i32 = 2;
const AWAKE: i32 = 6;
const PERFORMANCE: i32 = 7;
const SCREEN_CAPTURE: i32 = 1;
const HTTP_CLIENT: i32 = 10;
const QUICK_SWITCH: i32 = 12;
const SHORTCUTS: i32 = 13;
const GENERAL: i32 = 14;
const ABOUT: i32 = 15;

fn element(window: &MainWindow, id: &str) -> ElementHandle {
    let wanted = id.to_owned();
    ElementQuery::from_root(window)
        .match_predicate(move |e| e.accessible_id().is_some_and(|i| i == wanted.as_str()))
        .find_first()
        .unwrap_or_else(|| panic!("no element with accessible-id {id}"))
}

fn render<T: ComponentHandle>(
    screen: &MinimalSoftwareWindow,
    window: &T,
    name: &str,
    (width, height): (u32, u32),
) {
    let _ = window;
    let mut pixels = vec![Rgb8Pixel::default(); (width * height) as usize];
    for _ in 0..3 {
        slint::platform::update_timers_and_animations();
        screen.request_redraw();
        screen.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, width as usize);
        });
    }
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

fn screen() -> std::rc::Rc<MinimalSoftwareWindow> {
    let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(screen.clone()))).expect("a new thread");
    screen
}

fn shared(setup: &Setup) -> Shared {
    let copy = advanced_copy::AdvancedCopy::new(|settings| {
        crate::catalog::bindings(ModuleId::AdvancedCopy, settings)
    });
    Shared {
        advanced_copy: copy.handle(),
        always_on_top: Default::default(),
        awake: Default::default(),
        color_picker: color_picker::Shared::load(setup.folder.path().join("colors.toml")),
        converter: Default::default(),
        compare_format: Default::default(),
        performance: Default::default(),
    }
}

type Prepare = fn(&MainWindow, &View, &mut Setup);

/// One scene in both themes, each on its own thread: a platform can be set once per thread.
fn scene(name: &str, page: i32, size: (u32, u32), prepare: Prepare) {
    for (theme, suffix) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
        let name = format!("{name}-{suffix}");
        std::thread::spawn(move || {
            let screen = screen();
            let mut setup = setup_with(Fault::None, &[]);
            let window = MainWindow::new().expect("window");
            let view = View::new(&window, &mut setup.controller);
            crate::pages::converter::notices(&window);
            crate::pages::refresh(&window, setup.controller.settings(), &shared(&setup));
            fill(&window);
            crate::window::apply(&window, theme);
            window.set_page(page);
            window.show().expect("show");
            screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
            screen.set_size(PhysicalSize::new(size.0, size.1));
            render(&screen, &window, &name, size);
            // tall while preparing: what is scrolled out of sight cannot be found
            screen.set_size(PhysicalSize::new(size.0, 2400));
            render(&screen, &window, &name, (size.0, 2400));
            prepare(&window, &view, &mut setup);
            render(&screen, &window, &name, (size.0, 2400));
            screen.set_size(PhysicalSize::new(size.0, size.1));
            render(&screen, &window, &name, size);
        })
        .join()
        .expect("drawn");
    }
}

/// Made-up content, so that lists and groups have something to show.
fn fill(window: &MainWindow) {
    let pinned = [
        ("Release checklist - Editor", "Editor"),
        ("Calculator", "Calculator"),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (title, app))| PinnedItem {
        id: index.to_string().into(),
        app: app.into(),
        title: title.into(),
    })
    .collect::<Vec<_>>();
    let pin = window.global::<AlwaysOnTopState>();
    pin.set_pinned(ModelRc::new(VecModel::from(pinned)));
    pin.set_excluded(ModelRc::new(VecModel::from(vec![
        "game.exe".into(),
        "mstsc.exe".into(),
    ])));
    let color = window.global::<ColorPickerState>();
    let recent = [
        (0x2F6FEB, "#2F6FEB"),
        (0x1F8A4C, "#1F8A4C"),
        (0xC2410C, "#C2410C"),
        (0x7C3AED, "#7C3AED"),
        (0x0F766E, "#0F766E"),
        (0x111827, "#111827"),
        (0xF59E0B, "#F59E0B"),
        (0xDB2777, "#DB2777"),
    ]
    .into_iter()
    .map(|(rgb, hex)| RecentColor {
        hex: hex.into(),
        swatch: slint::Color::from_argb_encoded(0xFF00_0000 | rgb),
    })
    .collect::<Vec<_>>();
    color.set_recent(ModelRc::new(VecModel::from(recent)));
    color.set_sample_hex("#2F6FEB".into());
    color.set_sample_rgb("rgb(47, 111, 235)".into());
    color.set_sample_hsl("hsl(220, 82%, 55%)".into());
    color.set_sample_oklch("oklch(57.3% 0.199 261.8)".into());
    window
        .global::<AwakeState>()
        .set_status("Following the power plan".into());
    window.global::<PerformanceState>().set_fps_view(1);
}

fn nothing(_: &MainWindow, _: &View, _: &mut Setup) {}

fn attention(window: &MainWindow, view: &View, setup: &mut Setup) {
    setup.controller.set_enabled(ModuleId::Awake, false);
    view.refresh(window, &mut setup.controller);
    let state = window.global::<AppState>();
    state.set_attention("Open paste menu: Alt+Shift+V is in use. Choose another.".into());
}

#[test]
fn overview_and_app_pages_draw() {
    scene("overview", 0, (960, 720), nothing);
    scene("overview-attention", 0, (960, 720), attention);
    scene("overview-compact", 0, (720, 480), attention);
    scene("quick-switch", QUICK_SWITCH, (960, 720), nothing);
    scene("quick-switch-narrow", QUICK_SWITCH, (720, 480), nothing);
    scene("shortcuts", SHORTCUTS, (960, 720), nothing);
    scene("general", GENERAL, (960, 640), nothing);
    scene("general-confirm", GENERAL, (960, 640), |window, _, _| {
        element(window, "reset-settings").invoke_accessible_default_action();
    });
    scene("general-warning", GENERAL, (960, 640), |window, _, _| {
        let state = window.global::<AppState>();
        state.set_startup_error("Windows did not accept the change.".into());
        state.set_save_error("Settings could not be saved.".into());
    });
    scene("about", ABOUT, (960, 640), nothing);
    scene("about-full", ABOUT, (960, 760), nothing);
    scene("about-credits", ABOUT, (960, 760), |window, _, _| {
        let row = i_slint_backend_testing::ElementQuery::from_root(window)
            .match_predicate(|e| e.accessible_id().is_some_and(|id| id == "licences"))
            .find_first()
            .expect("the licences row");
        row.invoke_accessible_default_action();
    });
}

#[test]
fn tool_pages_draw() {
    let pages = [
        ("advanced-copy", ADVANCED_COPY, 1100),
        ("always-on-top", ALWAYS_ON_TOP, 1080),
        ("color-picker", COLOR_PICKER, 1320),
        ("awake", AWAKE, 960),
        ("desk-notes", 4, 1000),
        ("converter", 9, 700),
        ("compare-format", 8, 700),
        ("performance", PERFORMANCE, 1500),
        ("screen-capture", SCREEN_CAPTURE, 1200),
        ("http-client", HTTP_CLIENT, 1300),
    ];
    for (name, page, full) in pages {
        scene(name, page, (960, 640), nothing);
        scene(&format!("{name}-full"), page, (960, full), nothing);
    }
    scene("awake-narrow", AWAKE, (720, 480), nothing);
    scene("screen-capture-narrow", SCREEN_CAPTURE, (720, 480), nothing);
    scene(
        "screen-capture-narrow-full",
        SCREEN_CAPTURE,
        (720, 1400),
        nothing,
    );
    scene("http-client-narrow", HTTP_CLIENT, (720, 480), nothing);
    scene("http-client-narrow-full", HTTP_CLIENT, (720, 1500), nothing);
    for (name, button) in [
        ("secrets", "set-http-forget-secrets"),
        ("allowed", "set-http-forget-allowed"),
        ("certificates", "set-http-forget-certificates"),
    ] {
        for (width, height) in [(960, 640), (720, 480)] {
            forget_dialog(
                &format!("http-client-forget-{name}-{width}"),
                button,
                (width, height),
            );
        }
    }
    scene(
        "http-client-proxy",
        HTTP_CLIENT,
        (960, 1000),
        |window, _, _| {
            let state = window.global::<HttpClientState>();
            state.set_proxy(2);
            state.set_proxy_address("proxy.test".into());
            state.set_proxy_error("This is not a valid proxy address.".into());
        },
    );
    scene(
        "tool-off-screen-capture",
        SCREEN_CAPTURE,
        (960, 960),
        |window, view, setup| {
            setup.controller.set_enabled(ModuleId::ScreenCapture, false);
            view.refresh(window, &mut setup.controller);
        },
    );
    scene("converter-narrow", 9, (720, 480), nothing);
    scene("performance-narrow-full", PERFORMANCE, (720, 1600), nothing);
}

fn forget_dialog(name: &str, button: &'static str, size: (u32, u32)) {
    let prepare: Prepare = match button {
        "set-http-forget-secrets" => |window, _, _| {
            element(window, "set-http-forget-secrets").invoke_accessible_default_action();
        },
        "set-http-forget-allowed" => |window, _, _| {
            element(window, "set-http-forget-allowed").invoke_accessible_default_action();
        },
        _ => |window, _, _| {
            element(window, "set-http-forget-certificates").invoke_accessible_default_action();
        },
    };
    scene(name, HTTP_CLIENT, size, prepare);
}

#[test]
fn drawn_states_draw() {
    scene("tool-off", AWAKE, (960, 900), |window, view, setup| {
        setup.controller.set_enabled(ModuleId::Awake, false);
        view.refresh(window, &mut setup.controller);
    });
    scene(
        "tool-off-performance",
        PERFORMANCE,
        (960, 1500),
        |window, view, setup| {
            setup.controller.set_enabled(ModuleId::Performance, false);
            view.refresh(window, &mut setup.controller);
        },
    );
    scene(
        "tool-off-color-picker",
        COLOR_PICKER,
        (960, 1320),
        |window, view, setup| {
            setup.controller.set_enabled(ModuleId::ColorPicker, false);
            view.refresh(window, &mut setup.controller);
        },
    );
    scene(
        "performance-reason",
        PERFORMANCE,
        (960, 1500),
        |window, _, _| {
            let state = window.global::<PerformanceOverlayState>();
            let metrics = state.get_metrics();
            let mut row = metrics.row_data(5).expect("a metric");
            row.reason = "no sensor on this PC".into();
            metrics.set_row_data(5, row);
            state.set_any_reason(true);
        },
    );
    scene("tool-error", ALWAYS_ON_TOP, (960, 1100), |window, _, _| {
        let tools = window.global::<AppState>().get_tools();
        let mut tool = tools.row_data(4).expect("a tool");
        tool.failed = true;
        tool.status = "Stopped after an error".into();
        tools.set_row_data(4, tool);
        window
            .global::<AlwaysOnTopState>()
            .set_pinned(ModelRc::default());
    });
    scene(
        "always-on-top-custom",
        ALWAYS_ON_TOP,
        (960, 1200),
        |window, _, _| {
            let state = window.global::<AlwaysOnTopState>();
            state.set_color(2);
            state.set_custom_color("#2F6".into());
            state.set_color_error("Enter six hex digits.".into());
            state.set_excluded_error("Enter a file name that ends in .exe.".into());
        },
    );
    scene(
        "advanced-copy-open",
        ADVANCED_COPY,
        (960, 1500),
        |window, _, _| {
            let state = window.global::<AdvancedCopyState>();
            state.set_separator(3);
            state.set_custom_separator(" | ".into());
            state.set_collected(3);
            element(window, "more-shortcuts").invoke_accessible_default_action();
        },
    );
    scene("awake-running", AWAKE, (960, 1100), |window, _, _| {
        let state = window.global::<AwakeState>();
        state.set_mode(2);
        state.set_preset(3);
        state.set_status("Keeping awake, 19 min left".into());
        state.set_custom_error("Enter a number from 1 to 1440.".into());
        state.set_time_error("Enter a time as HH:MM.".into());
    });
    for (name, size) in [
        ("fps-dialog", (960, 640)),
        ("fps-dialog-narrow", (720, 480)),
    ] {
        scene(name, PERFORMANCE, size, |window, _, _| {
            element(window, "set-perf-fps-turn-on").invoke_accessible_default_action();
        });
    }
    scene(
        "fps-dialog-remove",
        PERFORMANCE,
        (960, 640),
        |window, _, _| {
            let state = window.global::<PerformanceState>();
            state.set_fps_view(4);
            state.set_fps_added(true);
            state.set_fps_message("The capture stopped.".into());
            slint::platform::update_timers_and_animations();
            element(window, "set-perf-fps-remove").invoke_accessible_default_action();
        },
    );
}

#[test]
fn notices_draw() {
    let notices = [
        ("notice-color", Tool::Color, "Copied #2F6FEB", ""),
        ("notice-undo", Tool::Notes, "Note deleted", "Undo"),
    ];
    for (name, tool, text, action) in notices {
        for (theme, suffix) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
            std::thread::spawn(move || {
                let screen = screen();
                let window = NoticeWindow::new().expect("window");
                window.set_text(text.into());
                window.set_tool(tool);
                window.set_action_text(action.into());
                let shown = crate::theme::current(theme);
                tt_ui::apply_theme!(&window, &shown);
                window.show().expect("show");
                screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
                screen.set_size(PhysicalSize::new(380, 48));
                render(&screen, &window, &format!("{name}-{suffix}"), (380, 48));
            })
            .join()
            .expect("drawn");
        }
    }
}
