//! The restore of the default layout; the page, its sidebar entry and the Quick Access group of
//! the Shortcuts page, headless. `TT_SHOTS=<folder>` also writes what the software renderer
//! draws as PNG files.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use i_slint_backend_testing::{ElementHandle, ElementQuery};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{WindowAdapter, WindowEvent};
use slint::{Model, PhysicalSize, Rgb8Pixel};
use tt_core::settings::Theme;

use super::*;
use crate::controller::tests::{Setup, setup_with};
use crate::pages::Page;
use crate::registry::tests::Fault;
use crate::ui::AppState;
use crate::view::View;
use crate::window::shell_tests::Headless;

fn page_quick_access() -> i32 {
    Page::QuickAccess.index()
}
fn page_quick_switch() -> i32 {
    Page::QuickSwitch.index()
}
fn page_shortcuts() -> i32 {
    Page::Shortcuts.index()
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

#[test]
fn restore_puts_the_file_aside_and_never_over_an_earlier_one() {
    let folder = tempfile::TempDir::new().expect("temp dir");
    let file = folder.path().join(LAYOUT_FILE);
    let restore = |time| restore_default_layout(folder.path(), at(time)).expect("restored");
    assert_eq!(restore(7), None, "no file is the default already");

    std::fs::write(&file, "one").expect("written");
    let first = restore(7).expect("renamed");
    assert_eq!(first, folder.path().join("quick-access.toml.bak-7"));
    assert!(!file.exists());

    std::fs::write(&file, "two").expect("written");
    let second = restore(7).expect("renamed");
    assert_eq!(second, folder.path().join("quick-access.toml.bak-7-1"));
    let read = |path| std::fs::read_to_string(path).expect("read");
    assert_eq!((read(first), read(second)), ("one".into(), "two".into()));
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

fn open(setup: &mut Setup, page: i32) -> (MainWindow, View) {
    i_slint_backend_testing::init_no_event_loop();
    let window = MainWindow::new().expect("window");
    let view = View::new(&window, &mut setup.controller);
    refresh(&window, setup.controller.settings());
    crate::pages::quick_switch::refresh(&window, setup.controller.settings());
    window.show().expect("show");
    window
        .window()
        .set_size(slint::LogicalSize::new(960.0, 2000.0));
    window.set_page(page);
    (window, view)
}

#[test]
fn quick_access_and_quick_switch_have_their_own_pages_and_shortcuts() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup, page_quick_access());
    let rows = window.global::<AppState>().get_shell_rows();
    let shown: Vec<(String, String)> = rows
        .iter()
        .map(|row| {
            let keys: Vec<String> = row.keys.iter().map(String::from).collect();
            (row.action.into(), keys.join("+"))
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("open-quick-access".to_owned(), "Alt+Space".to_owned()),
            ("open-window-switcher".to_owned(), "Alt+`".to_owned()),
            ("open-tinytoys".to_owned(), "Alt+Shift+Space".to_owned()),
        ]
    );
    assert_eq!(
        get(&window, "shortcut-open-quick-access-keys")
            .accessible_value()
            .as_deref(),
        Some("Set")
    );
    assert_eq!(
        get(&window, "quick-access-enabled").accessible_checked(),
        Some(true)
    );
    assert!(find(&window, "switcher-enabled").is_none());
    let nav_qa = get(&window, "nav-quick-access");
    let nav_qs = get(&window, "nav-quick-switch");
    assert_eq!(nav_qa.accessible_item_selected(), Some(true));
    assert!(nav_qa.absolute_position().y < nav_qs.absolute_position().y);
    let below = get(&window, "nav-shortcuts").absolute_position().y;
    assert!(nav_qs.absolute_position().y < below);

    window.set_page(page_quick_switch());
    assert_eq!(nav_qs.accessible_item_selected(), Some(true));
    assert_eq!(
        get(&window, "switcher-enabled").accessible_checked(),
        Some(true)
    );
    assert_eq!(
        get(&window, "shortcut-open-window-switcher-keys")
            .accessible_value()
            .as_deref(),
        Some("Set")
    );
    get(&window, "open-quick-switch-page");
}

#[test]
fn switched_off_only_the_own_shortcut_is_disabled() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, view) = open(&mut setup, page_quick_switch());
    setup
        .controller
        .set_shell_enabled(ShellAction::WindowSwitcher, false);
    view.refresh(&window, &mut setup.controller);
    refresh(&window, setup.controller.settings());
    crate::pages::quick_switch::refresh(&window, setup.controller.settings());
    let enabled = |id| get(&window, id).accessible_enabled();
    assert_eq!(
        get(&window, "switcher-enabled").accessible_checked(),
        Some(false)
    );
    assert_eq!(enabled("shortcut-open-window-switcher-keys"), Some(false));
    assert_eq!(enabled("open-quick-switch-page"), Some(false));

    window.set_page(page_quick_access());
    assert_eq!(enabled("shortcut-open-quick-access-keys"), Some(true));
    assert_eq!(enabled("quick-access-restore"), Some(true));
}

#[test]
fn the_switches_and_restore_ask_rust() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup, page_quick_access());
    let state = window.global::<QuickAccessState>();
    let switch_state = window.global::<crate::ui::QuickSwitchState>();
    let log = Rc::new(RefCell::new(Vec::new()));
    let seen = log.clone();
    state.on_set_enabled(move |on| seen.borrow_mut().push(format!("popup {on}")));
    let seen = log.clone();
    switch_state.on_set_enabled(move |on| seen.borrow_mut().push(format!("switcher {on}")));
    let seen = log.clone();
    switch_state.on_open(move || seen.borrow_mut().push("open-switcher".to_owned()));
    let seen = log.clone();
    state.on_restore_layout(move || seen.borrow_mut().push("restore".to_owned()));
    let press = |id| get(&window, id).invoke_accessible_default_action();

    press("quick-access-enabled");
    press("quick-access-restore");
    press("quick-access-restore-cancel");
    assert!(find(&window, "quick-access-restore-confirm").is_none());
    press("quick-access-restore");
    press("quick-access-restore-confirm");
    assert!(find(&window, "quick-access-restore-confirm").is_none());

    window.set_page(page_quick_switch());
    press("switcher-enabled");
    press("open-quick-switch-page");
    assert_eq!(
        *log.borrow(),
        ["popup false", "restore", "switcher false", "open-switcher"]
    );
}

#[test]
fn the_shortcuts_page_lists_quick_access_and_quick_switch_in_separate_groups() {
    let mut setup = setup_with(Fault::None, &["Alt+Space"]);
    let (window, view) = open(&mut setup, page_shortcuts());
    let top = |id| get(&window, id).absolute_position().y;
    assert!(top("shortcut-open-quick-access-keys") < top("shortcut-open-window-switcher-keys"));
    assert!(top("shortcut-open-window-switcher-keys") < top("shortcut-paste-popup-keys"));
    assert!(window.global::<AppState>().get_shell_any_shown());

    setup.controller.set_attention_only(true);
    view.refresh(&window, &mut setup.controller);
    assert!(find(&window, "shortcut-open-quick-access-status").is_some());
    assert!(find(&window, "shortcut-open-window-switcher-status").is_none());
    assert!(!window.global::<AppState>().get_nothing_found());

    setup.controller.set_attention_only(false);
    setup.controller.set_search("quick switch");
    view.refresh(&window, &mut setup.controller);
    assert!(find(&window, "shortcut-open-window-switcher-status").is_some());
    assert!(find(&window, "shortcut-open-quick-access-status").is_none());
}

#[test]
fn the_overview_fix_of_a_shell_hotkey_opens_the_page() {
    let mut setup = setup_with(Fault::None, &["Alt+Space"]);
    let (window, _view) = open(&mut setup, 0);
    get(&window, "fix-shortcut").invoke_accessible_default_action();
    assert_eq!(window.get_page(), page_quick_access());
}

#[test]
fn the_overview_fix_of_quick_switch_opens_its_page() {
    let mut setup = setup_with(Fault::None, &["Alt+`"]);
    let (window, _view) = open(&mut setup, 0);
    get(&window, "fix-shortcut").invoke_accessible_default_action();
    assert_eq!(window.get_page(), page_quick_switch());
}

#[derive(Clone, Copy)]
struct Shot {
    page: i32,
    size: (u32, u32),
    dark: bool,
    on: bool,
    dialog: bool,
}

/// Draws one page on its own thread: a platform can be set once per thread.
fn draw(name: String, shot: Shot) {
    std::thread::spawn(move || {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(screen.clone()))).expect("a new thread");
        // a taken default shows the message and the fallback
        let taken: &[&str] = if shot.on { &[] } else { &["Alt+Space"] };
        let mut setup = setup_with(Fault::None, taken);
        if !shot.on {
            setup
                .controller
                .set_shell_enabled(ShellAction::WindowSwitcher, false);
        }
        if name.starts_with("page-off") {
            setup
                .controller
                .set_shell_enabled(ShellAction::QuickAccess, false);
        }
        let window = MainWindow::new().expect("window");
        let _view = View::new(&window, &mut setup.controller);
        refresh(&window, setup.controller.settings());
        crate::pages::quick_switch::refresh(&window, setup.controller.settings());
        let theme = if shot.dark { Theme::Dark } else { Theme::Light };
        crate::window::apply(&window, theme);
        window.set_page(shot.page);
        window.show().expect("show");
        screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
        let (width, height) = shot.size;
        screen.set_size(PhysicalSize::new(width, height));
        let mut pixels = vec![Rgb8Pixel::default(); (width * height) as usize];
        let mut render = || {
            for _ in 0..3 {
                slint::platform::update_timers_and_animations();
                screen.request_redraw();
                screen.draw_if_needed(|renderer| {
                    renderer.render(&mut pixels, width as usize);
                });
            }
        };
        render();
        if shot.dialog {
            get(&window, "quick-access-restore").invoke_accessible_default_action();
            render();
        }
        save(&name, shot.size, &pixels);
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
fn the_pages_draw() {
    for dark in [false, true] {
        let theme = if dark { "dark" } else { "light" };
        for size in [(960, 640), (720, 480)] {
            let shot = Shot {
                page: page_quick_access(),
                size,
                dark,
                on: true,
                dialog: false,
            };
            let named = |what: &str| format!("{what}-{}x{}-{theme}", size.0, size.1);
            draw(named("page"), shot);
            draw(named("page-off"), shot);
            draw(named("page-taken-switcher-off"), Shot { on: false, ..shot });
            draw(
                named("restore-dialog"),
                Shot {
                    dialog: true,
                    ..shot
                },
            );
            let shortcuts = Shot {
                page: page_shortcuts(),
                on: false,
                ..shot
            };
            draw(named("shortcuts"), shortcuts);
        }
        // the whole page, past the bottom of the smallest window
        let tall = Shot {
            page: page_quick_access(),
            size: (720, 900),
            dark,
            on: true,
            dialog: false,
        };
        draw(format!("page-full-720-{theme}"), tall);
    }
}

/// The two states drawn for the Shortcuts page: a taken hotkey and a recording one.
#[test]
fn the_shortcut_states_draw() {
    for dark in [false, true] {
        let theme = if dark { "dark" } else { "light" };
        for size in [(960, 640), (720, 480)] {
            for recording in [false, true] {
                std::thread::spawn(move || draw_shortcuts(size, dark, recording, theme))
                    .join()
                    .expect("drawn");
            }
        }
    }
}

fn draw_shortcuts(size: (u32, u32), dark: bool, recording: bool, theme: &str) {
    let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(screen.clone()))).expect("a new thread");
    let taken: &[&str] = if recording {
        &[]
    } else {
        &["Alt+Shift+V", "Ctrl+Alt+V"]
    };
    let mut setup = setup_with(Fault::None, taken);
    setup
        .controller
        .set_enabled(tt_core::ModuleId::Awake, false);
    if recording {
        let index = crate::catalog::index_of("paste-popup").expect("action");
        setup.controller.start_recording(index);
        let held = tt_core::Modifiers::CTRL | tt_core::Modifiers::ALT;
        setup.controller.key_input(held, None);
    }
    let window = MainWindow::new().expect("window");
    let _view = View::new(&window, &mut setup.controller);
    let scheme = if dark { Theme::Dark } else { Theme::Light };
    crate::window::apply(&window, scheme);
    window.set_page(page_shortcuts());
    window.show().expect("show");
    screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
    screen.set_size(PhysicalSize::new(size.0, size.1));
    let mut pixels = vec![Rgb8Pixel::default(); (size.0 * size.1) as usize];
    for _ in 0..3 {
        slint::platform::update_timers_and_animations();
        screen.request_redraw();
        screen.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, size.0 as usize);
        });
    }
    let state = if recording { "recording" } else { "conflict" };
    let name = format!("shortcuts-{state}-{}x{}-{theme}", size.0, size.1);
    save(&name, size, &pixels);
}
