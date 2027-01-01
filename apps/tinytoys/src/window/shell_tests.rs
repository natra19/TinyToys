//! Overview and sidebar with five to ten tools, drawn by the software renderer into a
//! buffer instead of a screen. `TT_SHOTS=<folder>` also writes them as PNG files.

use std::rc::Rc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementQuery};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, Model, ModelRc, PhysicalSize, Rgb8Pixel, VecModel};
use tt_core::settings::{Settings, Theme};

use crate::ui::{AppState, MainWindow, ShellFeatureState, Tokens, Tool, ToolState};

mod settings_pages;

/// The first component of the thread draws into the given window; later ones, such as the
/// overlay's text probe, get windows of their own.
pub(crate) struct Headless(pub(crate) Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        thread_local! {
            static TAKEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        }
        Ok(if TAKEN.replace(true) {
            MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer)
        } else {
            self.0.clone()
        })
    }
}

/// Slug, name, hue, status and default shortcut keys of up to ten tools.
const TOOLS: [(&str, &str, Tool, &str, &[&str]); 10] = [
    (
        "screen-capture",
        "Screen Capture",
        Tool::Capture,
        "Ready",
        &["Win", "Shift", "Z"],
    ),
    (
        "color-picker",
        "Color Picker",
        Tool::Color,
        "Last color #2F6FEB",
        &["Win", "Shift", "X"],
    ),
    (
        "advanced-copy",
        "Advanced Copy",
        Tool::Copy,
        "Ready",
        &["Alt", "Shift", "V"],
    ),
    (
        "desk-notes",
        "Desk Notes",
        Tool::Notes,
        "2 notes open",
        &["Alt", "Shift", "N"],
    ),
    (
        "always-on-top",
        "Always On Top",
        Tool::Pin,
        "No pinned windows",
        &["Alt", "Shift", "T"],
    ),
    (
        "awake",
        "Awake",
        Tool::Awake,
        "Following the power plan",
        &[],
    ),
    (
        "performance",
        "Performance",
        Tool::Performance,
        "Ready",
        &["Alt", "Shift", "M"],
    ),
    (
        "compare-format",
        "Compare & Format",
        Tool::Compare,
        "Ready",
        &[],
    ),
    (
        "converter",
        "Converter",
        Tool::Converter,
        "Units, time and time zones",
        &[],
    ),
    ("http-client", "HTTP Client", Tool::Http, "Ready", &[]),
];

fn heading(slug: &str) -> (&'static str, &'static str, i32) {
    let module = crate::catalog::TOOLS
        .into_iter()
        .find(|module| crate::catalog::slug(*module) == slug)
        .expect("a tool");
    let (start_label, count) = crate::view::sidebar_heading(module);
    (start_label, crate::catalog::group(module), count)
}

#[derive(Clone, Copy)]
enum Look {
    Light,
    Dark,
    HighContrast,
}

impl Look {
    fn tag(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::HighContrast => "contrast",
        }
    }
}

struct Shell {
    screen: Rc<MinimalSoftwareWindow>,
    window: MainWindow,
    physical: (u32, u32),
}

impl Shell {
    fn open(count: usize, size: (u32, u32), dark: bool) -> Self {
        let look = if dark { Look::Dark } else { Look::Light };
        Self::open_with(count, size, look, 1.0)
    }

    fn open_with(count: usize, size: (u32, u32), look: Look, scale: f32) -> Self {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(screen.clone()))).expect("a new thread");
        let window = MainWindow::new().expect("window");
        let tools: Vec<ToolState> = TOOLS[..count]
            .iter()
            .map(|(slug, name, hue, status, keys)| {
                let (group, group_name, headings) = heading(slug);
                ToolState {
                    group: group.into(),
                    group_name: group_name.into(),
                    headings,
                    slug: (*slug).into(),
                    name: (*name).into(),
                    hue: *hue,
                    on: true,
                    status: (*status).into(),
                    main_keys: ModelRc::new(VecModel::from(
                        keys.iter().map(|key| (*key).into()).collect::<Vec<_>>(),
                    )),
                    main_note: "Not set".into(),
                    shortcut: keys.join("+").into(),
                    ..ToolState::default()
                }
            })
            .collect();
        let shell_features = vec![
            ShellFeatureState {
                slug: "quick-access".into(),
                name: "Quick Access".into(),
                on: true,
                status: "Ready".into(),
                main_keys: ModelRc::new(VecModel::from(vec!["Alt".into(), "Space".into()])),
                main_note: "Not set".into(),
                shortcut: "Alt+Space".into(),
            },
            ShellFeatureState {
                slug: "quick-switch".into(),
                name: "Quick Switch".into(),
                on: true,
                status: "Ready".into(),
                main_keys: ModelRc::new(VecModel::from(vec!["Alt".into(), "`".into()])),
                main_note: "Not set".into(),
                shortcut: "Alt+`".into(),
            },
        ];
        let state = window.global::<AppState>();
        state.set_tools(ModelRc::new(VecModel::from(tools)));
        state.set_shell_features(ModelRc::new(VecModel::from(shell_features)));
        state.set_open_hotkey_keys(ModelRc::new(VecModel::from(vec![
            "Alt".into(),
            "Shift".into(),
            "Space".into(),
        ])));
        state.set_open_hotkey_note("".into());
        state.set_groups(ModelRc::new(VecModel::from(crate::view::tool_groups(
            &crate::catalog::TOOLS[..count],
        ))));
        let theme = match look {
            Look::Dark => Theme::Dark,
            Look::Light | Look::HighContrast => Theme::Light,
        };
        super::apply(&window, theme);
        if matches!(look, Look::HighContrast) {
            window.global::<Tokens<'_>>().set_high_contrast(true);
        }
        window.set_scale_factor(scale);
        window.set_min_client_width(320.0);
        window.set_min_client_height(320.0);
        window.show().expect("show");
        let physical = (
            (size.0 as f32 * scale).round() as u32,
            (size.1 as f32 * scale).round() as u32,
        );
        screen.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
        screen.set_size(PhysicalSize::new(physical.0, physical.1));
        let shell = Self {
            screen,
            window,
            physical,
        };
        shell.draw();
        shell
    }

    /// Runs `changed` handlers and draws the window.
    fn draw(&self) -> Vec<Rgb8Pixel> {
        let (width, height) = self.physical;
        let mut buffer = vec![Rgb8Pixel::default(); (width * height) as usize];
        // a second pass for what the first layout changed
        for _ in 0..2 {
            slint::platform::update_timers_and_animations();
            self.screen.request_redraw();
            self.screen.draw_if_needed(|renderer| {
                renderer.render(&mut buffer, width as usize);
            });
        }
        buffer
    }

    fn save(&self, name: &str) {
        let Some(folder) = std::env::var_os("TT_SHOTS") else {
            return;
        };
        let dir = std::path::Path::new(&folder);
        let _ = std::fs::create_dir_all(dir);
        let path = dir.join(format!("{name}.png"));
        let file = std::fs::File::create(path).expect("file");
        let mut encoder = png::Encoder::new(file, self.physical.0, self.physical.1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let bytes: Vec<u8> = self.draw().iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        let mut writer = encoder.write_header().expect("header");
        writer.write_image_data(&bytes).expect("pixels");
    }

    /// `None` when there is no such element, or it is scrolled out of sight.
    fn seen(&self, id: &str) -> Option<ElementHandle> {
        let wanted = id.to_owned();
        ElementQuery::from_root(&self.window)
            .match_predicate(move |e| e.accessible_id().is_some_and(|i| i == wanted.as_str()))
            .find_first()
    }

    fn find(&self, id: &str) -> ElementHandle {
        self.seen(id)
            .unwrap_or_else(|| panic!("no element with accessible-id {id}"))
    }

    fn group_box(&self, label: &str) -> ElementHandle {
        let wanted = label.to_owned();
        ElementQuery::from_root(&self.window)
            .match_predicate(move |e| {
                e.accessible_role() == Some(AccessibleRole::Groupbox)
                    && e.accessible_label().as_deref() == Some(wanted.as_str())
            })
            .find_first()
            .unwrap_or_else(|| panic!("no groupbox labelled {label}"))
    }

    /// Top and bottom of an element.
    fn span(&self, id: &str) -> (f32, f32) {
        let element = self.find(id);
        let top = element.absolute_position().y;
        (top, top + element.size().height)
    }
}

const COUNTS: [usize; 5] = [5, 6, 7, 8, 10];
const SIZES: [(u32, u32); 2] = [(960, 720), (720, 480)];

fn shots(dark: bool) {
    let theme = if dark { "dark" } else { "light" };
    for count in COUNTS {
        for size in SIZES {
            // a platform can be set once per thread
            std::thread::spawn(move || {
                let shell = Shell::open(count, size, dark);
                shell.save(&format!("overview-{count}-{}x{}-{theme}", size.0, size.1));
            })
            .join()
            .expect("drawn");
        }
    }
}

#[test]
fn overview_fixture_shortcuts_match_present_defaults() {
    let settings = Settings::default();
    for (index, module) in crate::catalog::TOOLS.into_iter().enumerate() {
        let expected: Vec<&str> = crate::catalog::bindings(module, &settings)
            .first()
            .and_then(|binding| binding.preferred)
            .map(tt_core::Hotkey::labels)
            .unwrap_or_default();
        assert_eq!(TOOLS[index].4, expected.as_slice(), "{module:?}");
    }
}

#[test]
fn overview_draws_light() {
    shots(false);
}

#[test]
fn overview_draws_dark() {
    shots(true);
}

#[test]
fn overview_groups_render_all_sizes_and_themes() {
    let cases = [
        ((960, 720), Look::Light, 1.0, "overview-960x720-light"),
        ((960, 720), Look::Dark, 1.0, "overview-960x720-dark"),
        (
            (960, 720),
            Look::HighContrast,
            1.0,
            "overview-960x720-contrast",
        ),
        ((960, 720), Look::Light, 1.5, "overview-960x720-light-150"),
        ((720, 480), Look::Light, 1.0, "overview-720x480-light"),
        ((720, 480), Look::Dark, 1.0, "overview-720x480-dark"),
        (
            (720, 480),
            Look::HighContrast,
            1.0,
            "overview-720x480-contrast",
        ),
        ((720, 480), Look::Light, 1.5, "overview-720x480-light-150"),
        ((1400, 900), Look::Light, 1.0, "overview-1400x900-light"),
        ((1400, 900), Look::Dark, 1.0, "overview-1400x900-dark"),
        (
            (1400, 900),
            Look::HighContrast,
            1.0,
            "overview-1400x900-contrast",
        ),
        ((1400, 900), Look::Light, 1.5, "overview-1400x900-light-150"),
    ];
    for (size, look, scale, name) in cases {
        std::thread::spawn(move || {
            let shell = Shell::open_with(10, size, look, scale);
            shell.save(name);
            assert!(
                shell.seen("open-compare-format").is_some() || size.1 < 720,
                "{name} ({})",
                look.tag()
            );
        })
        .join()
        .expect("rendered");
    }
    // Attention message, a disabled tool, and a four-key shortcut alongside `Not set`.
    for (size, name) in [
        ((960, 720), "overview-960x720-warning-4key"),
        ((820, 720), "overview-820x720-medium-no-shortcuts"),
        ((720, 480), "overview-720x480-4key"),
        ((720, 620), "overview-720x620-lower-groups"),
        ((460, 720), "overview-460x720-single-col"),
    ] {
        std::thread::spawn(move || {
            let shell = Shell::open_with(10, size, Look::Light, 1.0);
            let state = shell.window.global::<AppState>();
            let tools = state.get_tools();
            let four_keys = || {
                ModelRc::new(VecModel::from(vec![
                    "Ctrl".into(),
                    "Alt".into(),
                    "Shift".into(),
                    "D".into(),
                ]))
            };
            let mut notes = tools.row_data(3).expect("desk notes");
            notes.main_keys = four_keys();
            notes.shortcut = "Ctrl+Alt+Shift+D".into();
            tools.set_row_data(3, notes);
            let mut perf = tools.row_data(6).expect("performance");
            perf.main_keys = four_keys();
            perf.shortcut = "Ctrl+Alt+Shift+D".into();
            tools.set_row_data(6, perf);
            let mut awake = tools.row_data(5).expect("awake");
            awake.on = false;
            awake.status = "Off. Shortcuts released.".into();
            awake.shortcut = "".into();
            tools.set_row_data(5, awake);
            let mut copy = tools.row_data(2).expect("advanced copy");
            copy.on = false;
            copy.status = "Off. Shortcuts released.".into();
            copy.shortcut = "".into();
            tools.set_row_data(2, copy);
            if size == (960, 720) {
                state.set_attention("Capture: Win+Shift+Z is in use. Choose another.".into());
            }
            // Let card and switch fade animations finish before capturing.
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(300));
            shell.draw();
            shell.save(name);
        })
        .join()
        .expect("rendered");
    }
    // Quick Switch, Quick Access, and Shortcuts pages in light, dark, contrast, and 150%.
    let page_cases = [
        (
            12,
            (960, 720),
            Look::Light,
            1.0,
            "quick-switch-960x720-light",
        ),
        (12, (960, 720), Look::Dark, 1.0, "quick-switch-960x720-dark"),
        (
            12,
            (960, 720),
            Look::HighContrast,
            1.0,
            "quick-switch-960x720-contrast",
        ),
        (
            12,
            (960, 720),
            Look::Light,
            1.5,
            "quick-switch-960x720-light-150",
        ),
        (
            12,
            (720, 480),
            Look::Light,
            1.0,
            "quick-switch-720x480-light",
        ),
        (
            11,
            (960, 720),
            Look::Light,
            1.0,
            "quick-access-960x720-light",
        ),
        (13, (960, 720), Look::Light, 1.0, "shortcuts-960x720-light"),
        (13, (960, 720), Look::Dark, 1.0, "shortcuts-960x720-dark"),
    ];
    for (page, size, look, scale, name) in page_cases {
        std::thread::spawn(move || {
            let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            slint::platform::set_platform(Box::new(Headless(screen.clone())))
                .expect("a new thread");
            let mut setup =
                crate::controller::tests::setup_with(crate::registry::tests::Fault::None, &[]);
            let window = MainWindow::new().expect("window");
            let _view = crate::view::View::new(&window, &mut setup.controller);
            crate::pages::quick_switch::refresh(&window, setup.controller.settings());
            window
                .global::<crate::ui::QuickAccessState>()
                .set_enabled(true);
            window
                .global::<crate::ui::QuickAccessState>()
                .set_show_tools(true);
            let theme = match look {
                Look::Dark => Theme::Dark,
                Look::Light | Look::HighContrast => Theme::Light,
            };
            super::apply(&window, theme);
            if matches!(look, Look::HighContrast) {
                window.global::<Tokens<'_>>().set_high_contrast(true);
            }
            window.set_page(page);
            window.show().expect("show");
            let physical = (
                (size.0 as f32 * scale).round() as u32,
                (size.1 as f32 * scale).round() as u32,
            );
            screen.dispatch_event(WindowEvent::ScaleFactorChanged {
                scale_factor: scale,
            });
            screen.set_size(PhysicalSize::new(physical.0, physical.1));
            let shell = Shell {
                screen,
                window,
                physical,
            };
            shell.draw();
            shell.save(name);
        })
        .join()
        .expect("page rendered");
    }
}

#[test]
fn eight_tools_fit_the_default_window_without_scrolling() {
    let shell = Shell::open(8, (960, 720), false);
    let (_, bottom) = shell.span("status-compare-format");
    assert!(bottom < 720.0 - 12.0, "{bottom}");
    let (_, nav) = shell.span("nav-compare-format");
    let (app, _) = shell.span("nav-shortcuts");
    assert!(nav < app, "the tool list does not reach the App group");
}

#[test]
fn eight_tools_and_a_warning_still_fit() {
    let shell = Shell::open(8, (960, 720), false);
    let state = shell.window.global::<AppState>();
    state.set_attention("Paste as plain text: Alt+Shift+V is in use. Choose another.".into());
    shell.draw();
    let (_, bottom) = shell.span("status-compare-format");
    assert!(bottom < 720.0 - 12.0, "{bottom}");
    shell.save("overview-8-960x720-light-warning");
}

#[test]
fn ten_tools_fit_the_default_window_with_and_without_a_warning() {
    let shell = Shell::open(10, (960, 720), false);
    let mut above = 0.0;
    for label in [
        "Open & switch",
        "Capture",
        "Clipboard & notes",
        "Desktop",
        "Developer",
    ] {
        let group = shell.group_box(label);
        let top = group.absolute_position().y;
        assert!(top >= above, "{label}: {top} < {above}");
        above = top + group.size().height;
    }
    let (_, bottom) = shell.span("status-http-client");
    assert!(bottom < 720.0 - 12.0, "{bottom}");
    let (_, nav) = shell.span("nav-http-client");
    let (app, _) = shell.span("nav-shortcuts");
    assert!(nav < app, "the tool list does not reach the App group");
    let state = shell.window.global::<AppState>();
    state.set_attention("Capture: Win+Shift+Z is in use. Choose another.".into());
    shell.draw();
    assert!(shell.seen("fix-shortcut").is_some());
    shell.save("overview-10-960x720-light-warning");
}

#[test]
fn groups_show_two_or_three_cards_in_a_row_at_default_width() {
    let shell = Shell::open(10, (960, 720), false);
    let y = |slug| shell.find(&format!("switch-{slug}")).absolute_position().y;
    let x = |slug| shell.find(&format!("switch-{slug}")).absolute_position().x;
    // Groups of two share one row; groups of three share one row.
    assert!((y("quick-access") - y("quick-switch")).abs() < 1.0);
    assert!((y("screen-capture") - y("color-picker")).abs() < 1.0);
    assert!((y("advanced-copy") - y("desk-notes")).abs() < 1.0);
    assert!((y("always-on-top") - y("awake")).abs() < 1.0);
    assert!((y("always-on-top") - y("performance")).abs() < 1.0);
    assert!((y("compare-format") - y("converter")).abs() < 1.0);
    assert!((y("compare-format") - y("http-client")).abs() < 1.0);
    // Strict left-to-right ordering inside a three-card row.
    assert!(x("quick-access") < x("quick-switch"));
    assert!(x("always-on-top") < x("awake") && x("awake") < x("performance"));
    assert!(x("compare-format") < x("converter") && x("converter") < x("http-client"));
    // Each group sits strictly below the previous one.
    assert!(y("quick-access") < y("screen-capture"));
    assert!(y("screen-capture") < y("advanced-copy"));
    assert!(y("advanced-copy") < y("always-on-top"));
    assert!(y("always-on-top") < y("compare-format"));
}

#[test]
fn overview_drops_to_two_then_one_column_and_caps_wide_cards() {
    // Narrow 720x480: two columns (third card of a three-tool group wraps to a second row).
    std::thread::spawn(|| {
        let shell = Shell::open(10, (720, 900), false);
        let pos = |slug| shell.find(&format!("switch-{slug}")).absolute_position();
        assert!((pos("always-on-top").y - pos("awake").y).abs() < 1.0);
        assert!(pos("performance").y > pos("always-on-top").y + 40.0);
        assert!((pos("performance").x - pos("always-on-top").x).abs() < 1.0);
        assert!(
            shell.find("open-compare-format").absolute_position().x
                < shell.find("switch-compare-format").absolute_position().x
        );
    })
    .join()
    .expect("two columns");

    // Very narrow: one column (every card stacks in the left column).
    std::thread::spawn(|| {
        let shell = Shell::open(10, (460, 1400), false);
        let pos = |slug| shell.find(&format!("switch-{slug}")).absolute_position();
        assert!(pos("color-picker").y > pos("screen-capture").y + 40.0);
        assert!((pos("color-picker").x - pos("screen-capture").x).abs() < 1.0);
    })
    .join()
    .expect("one column");

    // Wide 1400x900: cards stop growing past a sensible width.
    std::thread::spawn(|| {
        let shell = Shell::open(10, (1400, 900), false);
        let right = shell.find("switch-color-picker");
        let right_edge = right.absolute_position().x + right.size().width;
        assert!(
            right_edge < 1200.0,
            "wide cards should be capped: right edge {right_edge}"
        );
    })
    .join()
    .expect("wide cap");
}

/// Every sidebar entry from top to bottom.
const NAV: [&str; 16] = [
    "nav-overview",
    "nav-quick-access",
    "nav-quick-switch",
    "nav-screen-capture",
    "nav-color-picker",
    "nav-advanced-copy",
    "nav-desk-notes",
    "nav-always-on-top",
    "nav-awake",
    "nav-performance",
    "nav-compare-format",
    "nav-converter",
    "nav-http-client",
    "nav-shortcuts",
    "nav-general",
    "nav-about",
];

#[test]
fn the_sidebar_shows_every_entry_in_order_at_the_default_height() {
    for width in [960, 720] {
        std::thread::spawn(move || {
            let shell = Shell::open(10, (width, 720), false);
            let mut above = 0.0;
            for id in NAV {
                let (top, bottom) = shell.span(id);
                assert!(top >= above && bottom <= 720.0, "{id}: {top} {bottom}");
                above = bottom;
            }
            shell.save(&format!("sidebar-{width}x720-light"));
        })
        .join()
        .expect("checked");
    }
}

#[test]
fn the_sidebar_draws_dark_and_compact() {
    for width in [960, 720] {
        std::thread::spawn(move || {
            Shell::open(10, (width, 720), true).save(&format!("sidebar-{width}x720-dark"));
        })
        .join()
        .expect("drawn");
    }
}

#[test]
fn app_pages_follow_the_number_of_tools() {
    for count in COUNTS {
        std::thread::spawn(move || {
            let shell = Shell::open(count, (960, 720), false);
            for (offset, id) in [
                "nav-quick-access",
                "nav-quick-switch",
                "nav-shortcuts",
                "nav-general",
                "nav-about",
            ]
            .iter()
            .enumerate()
            {
                shell.find(id).invoke_accessible_default_action();
                shell.draw();
                assert_eq!(shell.window.get_page(), (count + 1 + offset) as i32, "{id}");
                assert_eq!(
                    shell.find(id).accessible_item_selected(),
                    Some(true),
                    "{id}"
                );
            }
        })
        .join()
        .expect("checked");
    }
}

#[test]
fn a_small_window_fits_all_entries_at_480_and_scrolls_cleanly_in_overflow() {
    // At 720x480 minimum client, all 16 destinations fit without scrolling (no clipped rows).
    std::thread::spawn(|| {
        let shell = Shell::open(10, (720, 480), false);
        let mut above = 0.0;
        for id in NAV {
            let (top, bottom) = shell.span(id);
            assert!(
                top >= above - 0.5 && bottom <= 480.5,
                "720x480 {id}: {top}..{bottom} (above {above})"
            );
            above = bottom;
        }
        // Sidebar keeps 192 px named rows at 720 wide (no 52 px icon rail).
        let row_w = shell.find("nav-overview").size().width;
        assert!(row_w >= 170.0, "expected named sidebar at 720, got {row_w}");
        // Accessible description includes group and binding even when shortcuts are hidden at 720.
        let desc = shell
            .find("nav-screen-capture")
            .accessible_description()
            .unwrap_or_default();
        assert!(
            desc.contains("Capture") && desc.contains("Win+Shift+Z"),
            "{desc}"
        );
        shell.save("sidebar-10-720x480-all-fit");
    })
    .join()
    .expect("480 fits");

    // In the 420 px overflow stress case, all rows scroll together and selecting HTTP Client
    // or About brings it into view with a 4 px reveal margin.
    std::thread::spawn(|| {
        let shell = Shell::open(10, (960, 420), false);
        shell.window.set_page(10); // HTTP Client
        shell.draw();
        let (top, bottom) = shell.span("nav-http-client");
        assert!(
            top >= 0.0 && bottom <= 420.0 - 3.5,
            "http client {top}..{bottom}"
        );
        shell.window.set_page(15); // About
        shell.draw();
        let (top, bottom) = shell.span("nav-about");
        assert!(top >= 0.0 && bottom <= 420.0, "about {top}..{bottom}");
        shell.save("sidebar-10-960x420-overflow");
    })
    .join()
    .expect("420 overflow");
}

#[test]
fn sidebar_handles_large_wrapped_text_exceptional_rail_and_keyboard_reveal() {
    // Exceptional work area < 664 wide uses the 52 px icon rail with 6 px insets (x = 6, w = 40).
    std::thread::spawn(|| {
        let shell = Shell::open(10, (600, 480), false);
        let item = shell.find("nav-overview");
        assert!(
            (item.absolute_position().x - 6.0).abs() <= 1.0,
            "expected rail item at x=6, got {}",
            item.absolute_position().x
        );
        assert!(
            (item.size().width - 40.0).abs() <= 1.0,
            "expected 40 px rail target, got {}",
            item.size().width
        );
    })
    .join()
    .expect("rail");

    // Long wrapped names grow their rows and trigger scrolling without cutting names.
    std::thread::spawn(|| {
        let shell = Shell::open(10, (720, 480), false);
        let tools = shell.window.global::<AppState>().get_tools();
        for idx in 0..tools.row_count() {
            let mut row = tools.row_data(idx).expect("tool");
            row.name = format!("Very Long Localized Name For {}", row.name).into();
            tools.set_row_data(idx, row);
        }
        shell.draw();
        let h = shell.find("nav-compare-format").size().height;
        assert!(
            h > 32.0,
            "wrapped row should grow taller than single line, got {h}"
        );
        shell.window.set_page(10); // HTTP Client
        shell.draw();
        let (top, bottom) = shell.span("nav-http-client");
        assert!(
            top >= 0.0 && bottom <= 480.0,
            "selected wrapped item in view: {top}..{bottom}"
        );
    })
    .join()
    .expect("wrapped text");

    // Resizing from 720 down to 420 with HTTP Client selected keeps it in view;
    // keyboard Down/Up/Home/End/Return/Escape navigate cleanly in the 420 stress case.
    std::thread::spawn(|| {
        let shell = Shell::open(10, (960, 720), false);
        shell.window.set_page(10);
        shell.draw();
        shell.screen.set_size(PhysicalSize::new(960, 420));
        shell.draw();
        let (top, bottom) = shell.span("nav-http-client");
        assert!(
            top >= 0.0 && bottom <= 420.0 - 3.5,
            "after resize {top}..{bottom}"
        );

        // Tab focuses the sidebar roving list at selection (HTTP Client = slot 12),
        // then Home -> Overview, Return activates page 0, End -> About, Return activates page 15.
        let send = |text: slint::SharedString| {
            shell
                .screen
                .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            shell
                .screen
                .dispatch_event(WindowEvent::KeyReleased { text });
            shell.draw();
        };
        send(slint::platform::Key::Tab.into());
        send(slint::platform::Key::Home.into());
        send(slint::platform::Key::Return.into());
        assert_eq!(shell.window.get_page(), 0);
        send(slint::platform::Key::End.into());
        send(slint::platform::Key::Return.into());
        assert_eq!(shell.window.get_page(), 15);
        let (top, bottom) = shell.span("nav-about");
        assert!(
            top >= 0.0 && bottom <= 420.0,
            "keyboard End reveal {top}..{bottom}"
        );
        send(slint::platform::Key::Escape.into());
    })
    .join()
    .expect("keyboard reveal");
}

#[test]
fn sidebar_small_audit_matrix_renders() {
    let Some(dir) = std::env::var_os("TT_SIDEBAR_SHOTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let _ = std::fs::create_dir_all(&dir);

    let cases = [
        ("1366-100-window-http", (960, 680), 1.0, Look::Light, 10),
        ("1366-100-window-overview", (960, 680), 1.0, Look::Light, 0),
        ("1366-100-max-http", (1366, 688), 1.0, Look::Light, 10),
        ("1366-100-max-overview", (1366, 688), 1.0, Look::Light, 0),
        ("1366-125-window-http", (960, 526), 1.25, Look::Light, 10),
        ("1366-125-window-overview", (960, 526), 1.25, Look::Light, 0),
        ("1366-125-max-http", (1092, 534), 1.25, Look::Light, 10),
        ("1366-125-max-overview", (1092, 534), 1.25, Look::Light, 0),
        ("1920-125-window-http", (960, 720), 1.25, Look::Light, 10),
        ("1920-125-window-overview", (960, 720), 1.25, Look::Light, 0),
        ("1920-125-max-http", (1536, 784), 1.25, Look::Light, 10),
        ("1920-125-max-overview", (1536, 784), 1.25, Look::Light, 0),
        ("1920-150-window-http", (960, 632), 1.5, Look::Light, 10),
        ("1920-150-window-overview", (960, 632), 1.5, Look::Light, 0),
        ("1920-150-max-http", (1280, 640), 1.5, Look::Light, 10),
        ("1920-150-max-overview", (1280, 640), 1.5, Look::Light, 0),
        ("1920-175-window-http", (960, 529), 1.75, Look::Light, 10),
        ("1920-175-window-overview", (960, 529), 1.75, Look::Light, 0),
        ("1920-175-max-http", (1097, 537), 1.75, Look::Light, 10),
        ("1920-175-max-overview", (1097, 537), 1.75, Look::Light, 0),
        ("minimum-window-http", (720, 480), 1.0, Look::Light, 10),
        ("minimum-window-overview", (720, 480), 1.0, Look::Light, 0),
        ("overflow-window-http", (960, 420), 1.0, Look::Light, 10),
        ("rail-600x480-http", (600, 480), 1.0, Look::Light, 10),
        ("dark-1366-125-http", (960, 526), 1.25, Look::Dark, 10),
        (
            "contrast-1366-125-http",
            (960, 526),
            1.25,
            Look::HighContrast,
            10,
        ),
        (
            "contrast-minimum-overview",
            (720, 480),
            1.0,
            Look::HighContrast,
            0,
        ),
    ];

    for (name, size, scale, look, page) in cases {
        let dir = dir.clone();
        std::thread::spawn(move || {
            let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            slint::platform::set_platform(Box::new(Headless(screen.clone())))
                .expect("a new thread");
            let mut setup =
                crate::controller::tests::setup_with(crate::registry::tests::Fault::None, &[]);
            setup
                .controller
                .set_enabled(tt_core::ModuleId::Awake, false);
            let window = MainWindow::new().expect("window");
            let _view = crate::view::View::new(&window, &mut setup.controller);
            crate::pages::http_client::refresh(&window, setup.controller.settings());
            let theme = match look {
                Look::Dark => Theme::Dark,
                Look::Light | Look::HighContrast => Theme::Light,
            };
            super::apply(&window, theme);
            if matches!(look, Look::HighContrast) {
                window.global::<Tokens<'_>>().set_high_contrast(true);
            }
            window.set_scale_factor(scale);
            window.set_min_client_width(320.0);
            window.set_min_client_height(320.0);
            window.set_page(page);
            window.show().expect("show");
            let physical = (
                (size.0 as f32 * scale).round() as u32,
                (size.1 as f32 * scale).round() as u32,
            );
            screen.dispatch_event(WindowEvent::ScaleFactorChanged {
                scale_factor: scale,
            });
            screen.set_size(PhysicalSize::new(physical.0, physical.1));
            let shell = Shell {
                screen,
                window,
                physical,
            };
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(300));
            let pixels = shell.draw();
            let path = dir.join(format!("{name}.png"));
            let file = std::fs::File::create(path).expect("file");
            let mut encoder = png::Encoder::new(file, physical.0, physical.1);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
            let mut writer = encoder.write_header().expect("header");
            writer.write_image_data(&bytes).expect("pixels");
        })
        .join()
        .expect("rendered audit case");
    }
}

#[test]
fn quick_switch_layout_page_renders_and_radio_selects() {
    // Verify radio buttons exist, report checked state, and update layout on activation.
    std::thread::spawn(|| {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(screen.clone()))).expect("a new thread");
        let mut setup =
            crate::controller::tests::setup_with(crate::registry::tests::Fault::None, &[]);
        let window = MainWindow::new().expect("window");
        let _view = crate::view::View::new(&window, &mut setup.controller);
        crate::pages::quick_switch::refresh(&window, setup.controller.settings());
        let chosen = Rc::new(std::cell::Cell::new(-1));
        let sink = chosen.clone();
        window
            .global::<crate::ui::QuickSwitchState>()
            .on_set_layout(move |idx| sink.set(idx));
        let show_tabs_seen = Rc::new(std::cell::Cell::new(true));
        let tabs_sink = show_tabs_seen.clone();
        window
            .global::<crate::ui::QuickSwitchState>()
            .on_set_show_tabs(move |on| tabs_sink.set(on));
        window.set_page(12);
        window.show().expect("show");
        screen.set_size(PhysicalSize::new(960, 720));
        let shell = Shell {
            screen,
            window,
            physical: (960, 720),
        };
        shell.draw();
        assert_eq!(
            shell.find("switcher-layout-list").accessible_checked(),
            Some(true)
        );
        assert_eq!(
            shell.find("switcher-show-tabs").accessible_checked(),
            Some(true)
        );
        shell
            .find("switcher-show-tabs")
            .invoke_accessible_default_action();
        assert!(!show_tabs_seen.get());
        shell
            .find("switcher-layout-thumbnails")
            .invoke_accessible_default_action();
        assert_eq!(chosen.get(), 1);
        shell
            .find("switcher-layout-compact")
            .invoke_accessible_default_action();
        assert_eq!(chosen.get(), 2);
        shell
            .find("switcher-layout-columns")
            .invoke_accessible_default_action();
        assert_eq!(chosen.get(), 3);
    })
    .join()
    .expect("radio check");

    let Some(dir) = std::env::var_os("TT_LAYOUT_SHOTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let _ = std::fs::create_dir_all(&dir);
    let cases = [
        (
            "settings-quick-switch-960x720-light",
            (960, 720),
            Look::Light,
            1.0,
        ),
        (
            "settings-quick-switch-960x720-dark",
            (960, 720),
            Look::Dark,
            1.0,
        ),
        (
            "settings-quick-switch-960x720-contrast",
            (960, 720),
            Look::HighContrast,
            1.0,
        ),
        (
            "settings-quick-switch-720x480-light",
            (720, 480),
            Look::Light,
            1.0,
        ),
        (
            "settings-quick-switch-720x480-dark",
            (720, 480),
            Look::Dark,
            1.0,
        ),
        (
            "settings-quick-switch-720x480-contrast",
            (720, 480),
            Look::HighContrast,
            1.0,
        ),
    ];
    for (name, size, look, scale) in cases {
        let dir = dir.clone();
        std::thread::spawn(move || {
            let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            slint::platform::set_platform(Box::new(Headless(screen.clone())))
                .expect("a new thread");
            let mut setup =
                crate::controller::tests::setup_with(crate::registry::tests::Fault::None, &[]);
            let window = MainWindow::new().expect("window");
            let _view = crate::view::View::new(&window, &mut setup.controller);
            crate::pages::quick_switch::refresh(&window, setup.controller.settings());
            let theme = match look {
                Look::Dark => Theme::Dark,
                Look::Light | Look::HighContrast => Theme::Light,
            };
            super::apply(&window, theme);
            if matches!(look, Look::HighContrast) {
                window.global::<Tokens<'_>>().set_high_contrast(true);
            }
            window.set_scale_factor(scale);
            window.set_page(12);
            window.show().expect("show");
            let physical = (
                (size.0 as f32 * scale).round() as u32,
                (size.1 as f32 * scale).round() as u32,
            );
            screen.dispatch_event(WindowEvent::ScaleFactorChanged {
                scale_factor: scale,
            });
            screen.set_size(PhysicalSize::new(physical.0, physical.1));
            let shell = Shell {
                screen,
                window,
                physical,
            };
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(300));
            let pixels = shell.draw();
            let path = dir.join(format!("{name}.png"));
            let file = std::fs::File::create(path).expect("file");
            let mut encoder = png::Encoder::new(file, physical.0, physical.1);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
            let mut writer = encoder.write_header().expect("header");
            writer.write_image_data(&bytes).expect("pixels");
        })
        .join()
        .expect("settings rendered");
    }
}

#[test]
fn open_hotkey_overview_and_shortcuts_render() {
    // Verify title-row shortcut button stays right-aligned, inside the title row, and never
    // pushes cards down or overlaps at 960x720, 720x480, 150%, and 200%.
    for (size, scale) in [
        ((960, 720), 1.0),
        ((960, 720), 1.5),
        ((720, 480), 1.0),
        ((720, 480), 1.5),
        ((720, 480), 2.0),
    ] {
        std::thread::spawn(move || {
            let shell = Shell::open_with(10, size, Look::Light, scale);
            let btn = shell.find("open-tinytoys-shortcut");
            let bpos = btn.absolute_position();
            let bsize = btn.size();
            let group = shell.group_box("Open & switch");
            let gtop = group.absolute_position().y;
            assert!(
                bpos.y + bsize.height <= gtop + 0.5,
                "{size:?}@{scale}: button bottom {} > group top {gtop}",
                bpos.y + bsize.height
            );
            assert!(
                bpos.x + bsize.width <= size.0 as f32 + 0.5,
                "{size:?}@{scale}: button right {} > width {}",
                bpos.x + bsize.width,
                size.0
            );
            assert!(
                gtop <= 60.0,
                "{size:?}@{scale}: Open & switch moved down to y={gtop}"
            );
        })
        .join()
        .expect("geometry checked");
    }

    let Some(dir) = std::env::var_os("TT_OPEN_HOTKEY_SHOTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let _ = std::fs::create_dir_all(&dir);

    let save_pixels = |path: std::path::PathBuf, physical: (u32, u32), pixels: Vec<Rgb8Pixel>| {
        let file = std::fs::File::create(path).expect("file");
        let mut encoder = png::Encoder::new(file, physical.0, physical.1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        let mut writer = encoder.write_header().expect("header");
        writer.write_image_data(&bytes).expect("pixels");
    };

    #[derive(Clone, Copy)]
    enum Mode {
        Default,
        NotSet,
        InUse,
        Shortcuts,
    }

    let cases = [
        (
            "overview-960x720-light",
            (960, 720),
            Look::Light,
            1.0,
            Mode::Default,
        ),
        (
            "overview-960x720-dark",
            (960, 720),
            Look::Dark,
            1.0,
            Mode::Default,
        ),
        (
            "overview-960x720-contrast",
            (960, 720),
            Look::HighContrast,
            1.0,
            Mode::Default,
        ),
        (
            "overview-960x720-light-150",
            (960, 720),
            Look::Light,
            1.5,
            Mode::Default,
        ),
        (
            "overview-720x480-light",
            (720, 480),
            Look::Light,
            1.0,
            Mode::Default,
        ),
        (
            "overview-720x480-light-150",
            (720, 480),
            Look::Light,
            1.5,
            Mode::Default,
        ),
        (
            "overview-720x480-light-200",
            (720, 480),
            Look::Light,
            2.0,
            Mode::Default,
        ),
        (
            "overview-960x720-not-set",
            (960, 720),
            Look::Light,
            1.0,
            Mode::NotSet,
        ),
        (
            "overview-960x720-in-use",
            (960, 720),
            Look::Light,
            1.0,
            Mode::InUse,
        ),
        (
            "shortcuts-960x720-light",
            (960, 720),
            Look::Light,
            1.0,
            Mode::Shortcuts,
        ),
        (
            "shortcuts-960x720-dark",
            (960, 720),
            Look::Dark,
            1.0,
            Mode::Shortcuts,
        ),
    ];

    for (name, size, look, scale, mode) in cases {
        let dir = dir.clone();
        std::thread::spawn(move || {
            let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            slint::platform::set_platform(Box::new(Headless(screen.clone())))
                .expect("a new thread");
            let taken: &[&str] = match mode {
                Mode::InUse => &["Alt+Shift+Space", "Ctrl+Alt+Shift+Space"],
                _ => &[],
            };
            let mut setup =
                crate::controller::tests::setup_with(crate::registry::tests::Fault::None, taken);
            if matches!(mode, Mode::NotSet) {
                let idx = crate::catalog::index_of("open-tinytoys").expect("action");
                setup.controller.clear_hotkey(idx);
            }
            let window = MainWindow::new().expect("window");
            let _view = crate::view::View::new(&window, &mut setup.controller);
            let theme = match look {
                Look::Dark => Theme::Dark,
                Look::Light | Look::HighContrast => Theme::Light,
            };
            super::apply(&window, theme);
            if matches!(look, Look::HighContrast) {
                window.global::<Tokens<'_>>().set_high_contrast(true);
            }
            window.set_scale_factor(scale);
            window.set_page(if matches!(mode, Mode::Shortcuts) {
                13
            } else {
                0
            });
            window.show().expect("show");
            let physical = (
                (size.0 as f32 * scale).round() as u32,
                (size.1 as f32 * scale).round() as u32,
            );
            screen.dispatch_event(WindowEvent::ScaleFactorChanged {
                scale_factor: scale,
            });
            screen.set_size(PhysicalSize::new(physical.0, physical.1));
            let shell = Shell {
                screen,
                window,
                physical,
            };
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(300));
            let pixels = shell.draw();
            save_pixels(dir.join(format!("{name}.png")), physical, pixels);
        })
        .join()
        .expect("open-hotkey shot rendered");
    }
}

#[test]
fn ask_windows_keys_dialog_fits_and_renders_light_dark_100_and_150() {
    let cases = [
        ("ask-keys-720x480-light-100", (720, 480), Look::Light, 1.0),
        ("ask-keys-720x480-dark-100", (720, 480), Look::Dark, 1.0),
        ("ask-keys-720x480-light-150", (720, 480), Look::Light, 1.5),
        ("ask-keys-720x480-dark-150", (720, 480), Look::Dark, 1.5),
        ("ask-keys-960x720-light-100", (960, 720), Look::Light, 1.0),
        ("ask-keys-960x720-dark-100", (960, 720), Look::Dark, 1.0),
        ("ask-keys-960x720-light-150", (960, 720), Look::Light, 1.5),
        ("ask-keys-960x720-dark-150", (960, 720), Look::Dark, 1.5),
    ];

    for (name, size, look, scale) in cases {
        std::thread::spawn(move || {
            let shell = Shell::open_with(10, size, look, scale);
            shell.window.global::<AppState>().set_ask_windows_keys(true);
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(300));
            shell.draw();

            let dlg = shell.group_box("Use TinyToys for the Windows capture keys?");
            let pos = dlg.absolute_position();
            let dim = dlg.size();
            assert!(
                pos.x >= 0.0
                    && pos.y >= 0.0
                    && pos.x + dim.width <= size.0 as f32 + 0.5
                    && pos.y + dim.height <= size.1 as f32 + 0.5,
                "{name}: dialog {pos:?} {dim:?} overflows {size:?}"
            );
            let no = shell.find("ask-windows-keys-no");
            let yes = shell.find("ask-windows-keys-yes");
            assert!(
                no.absolute_position().x + no.size().width <= yes.absolute_position().x,
                "{name}: buttons overlap"
            );
            assert!(
                yes.absolute_position().y + yes.size().height <= pos.y + dim.height,
                "{name}: buttons clip outside dialog"
            );
            // Underlying Overview switch remains readable in the accessibility tree (e2e SH-10).
            assert!(shell.seen("switch-advanced-copy").is_some(), "{name}");
            shell.save(name);
        })
        .join()
        .expect("ask-keys dialog rendered");
    }
}
