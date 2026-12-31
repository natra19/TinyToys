use std::cell::RefCell;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{WindowAdapter, WindowEvent};
use slint::{PhysicalSize, Rgb8Pixel};
use tt_core::settings::Theme;

use i_slint_backend_testing::ElementQuery;

use super::*;
use crate::controller::tests::setup_with;
use crate::registry::tests::Fault;
use crate::view::View;
use crate::window::shell_tests::Headless;

const PAGE: i32 = 1;

#[test]
fn the_page_shows_the_settings_and_asks_for_changes() {
    i_slint_backend_testing::init_no_event_loop();
    let window = MainWindow::new().expect("window");
    let saved = Rc::new(RefCell::new(ScreenCapture::default()));
    let target = saved.clone();
    wire_choices(&window, move |change| change(&mut target.borrow_mut()));
    let state = window.global::<ScreenCaptureState>();

    state.invoke_set_show_card(false);
    state.invoke_set_auto_save(true);
    state.invoke_choose_frame_rate(1);
    state.invoke_choose_frame_rate(7);
    state.invoke_screenshots_folder_chosen(r"D:\Shots".into());
    state.invoke_recordings_folder_chosen(r"D:\Clips".into());
    let stored = saved.borrow().clone();
    assert!(!stored.show_card && stored.auto_save);
    assert_eq!(stored.frame_rate, FrameRate::Sixty);
    assert_eq!(stored.screenshots_folder, r"D:\Shots");
    assert_eq!(stored.recordings_folder, r"D:\Clips");

    let mut settings = Settings::default();
    refresh(&window, &settings);
    assert_eq!(state.get_screenshots_folder(), SCREENSHOTS);
    assert_eq!(state.get_recordings_folder(), RECORDINGS);
    settings.screen_capture = stored;
    refresh(&window, &settings);
    assert_eq!(state.get_screenshots_folder(), r"D:\Shots");
    assert_eq!(state.get_frame_rate(), 1);
    assert!(state.get_auto_save() && !state.get_show_card());
}

#[test]
fn the_capture_keys_switch_shows_the_setting_and_asks_to_change_it() {
    i_slint_backend_testing::init_no_event_loop();
    let window = MainWindow::new().expect("window");
    let saved = Rc::new(RefCell::new(ScreenCapture::default()));
    let target = saved.clone();
    wire_choices(&window, move |change| change(&mut target.borrow_mut()));
    let state = window.global::<ScreenCaptureState>();
    let mut settings = Settings::default();
    refresh(&window, &settings);
    assert!(!state.get_use_windows_keys(), "off by default");
    assert!(!saved.borrow().windows_keys_asked);

    state.invoke_set_use_windows_keys(true);
    settings.screen_capture = saved.borrow().clone();
    assert!(settings.screen_capture.use_windows_keys);
    assert!(
        settings.screen_capture.windows_keys_asked,
        "toggling the switch counts as an answer"
    );
    refresh(&window, &settings);
    assert!(state.get_use_windows_keys());

    state.invoke_set_use_windows_keys(false);
    settings.screen_capture = saved.borrow().clone();
    assert!(!settings.screen_capture.use_windows_keys);
    assert!(settings.screen_capture.windows_keys_asked);
    refresh(&window, &settings);
    assert!(!state.get_use_windows_keys());
}

#[test]
fn text_recognition_says_who_reads_vietnamese_and_its_buttons_ask_the_module() {
    i_slint_backend_testing::init_no_event_loop();
    let window = MainWindow::new().expect("window");
    let asked: Rc<RefCell<Vec<&str>>> = Rc::default();
    let target = asked.clone();
    wire_text(&window, move |action| target.borrow_mut().push(action));
    let state = window.global::<ScreenCaptureState>();
    let found = |vietnamese| TextRecognition {
        windows: vec!["English".to_owned()],
        vietnamese,
        installed: vietnamese == Vietnamese::Downloaded,
        download_mb: 16,
    };

    refresh_text(&window, &found(Vietnamese::Missing));
    assert_eq!(state.get_ocr_windows(), "English");
    assert!(state.get_ocr_missing() && !state.get_ocr_downloaded());
    assert_eq!(state.get_ocr_download_label(), "Download (16 MB)");
    assert!(state.get_ocr_vietnamese().contains("third-party"));
    refresh_text(&window, &found(Vietnamese::Downloaded));
    assert!(state.get_ocr_downloaded() && !state.get_ocr_missing());
    refresh_text(&window, &found(Vietnamese::Windows));
    assert!(!state.get_ocr_downloaded() && !state.get_ocr_missing());
    // installed before Windows got its own reader: it can still be removed
    let both = TextRecognition {
        installed: true,
        ..found(Vietnamese::Windows)
    };
    refresh_text(&window, &both);
    assert!(state.get_ocr_downloaded() && !state.get_ocr_missing());
    assert!(state.get_ocr_vietnamese().contains("also installed"));

    state.invoke_download_engine();
    state.invoke_remove_engine();
    state.invoke_open_language_settings();
    state.invoke_show_licences();
    assert_eq!(
        *asked.borrow(),
        [
            screen_capture::DOWNLOAD_TEXT_ENGINE,
            screen_capture::REMOVE_TEXT_ENGINE,
            screen_capture::OPEN_LANGUAGE_SETTINGS,
            screen_capture::SHOW_TEXT_LICENCES,
        ]
    );
}

#[test]
fn the_text_recognition_rows_draw() {
    draw("settings-text-light", false, 1.0, Vietnamese::Missing);
    draw("settings-text-dark", true, 1.0, Vietnamese::Downloaded);
    draw(
        "settings-text-light-150",
        false,
        1.5,
        Vietnamese::Downloaded,
    );
    draw("settings-text-dark-150", true, 1.5, Vietnamese::Missing);
    draw("settings-text-both-light", false, 1.0, Vietnamese::Windows);
}

/// Draws the page on its own thread: a platform can be set once per thread.
/// `TT_SHOTS=<folder>` also writes what the software renderer draws as PNG.
fn draw(name: &'static str, dark: bool, scale: f32, vietnamese: Vietnamese) {
    std::thread::spawn(move || {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(screen.clone()))).expect("a new thread");
        let mut setup = setup_with(Fault::None, &[]);
        let window = MainWindow::new().expect("window");
        let _view = View::new(&window, &mut setup.controller);
        refresh(&window, setup.controller.settings());
        let found = TextRecognition {
            windows: vec!["English (United States)".to_owned()],
            vietnamese,
            installed: vietnamese != Vietnamese::Missing,
            download_mb: 16,
        };
        refresh_text(&window, &found);
        let theme = if dark { Theme::Dark } else { Theme::Light };
        crate::window::apply(&window, theme);
        window.set_page(PAGE);
        window.show().expect("show");
        screen.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
        // tall enough for the whole page
        let (width, height) = ((960.0 * scale) as u32, (1500.0 * scale) as u32);
        screen.set_size(PhysicalSize::new(width, height));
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
        let path = Path::new(&folder).join(format!("{name}.png"));
        let file = std::fs::File::create(path).expect("file");
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        let mut writer = encoder.write_header().expect("header");
        writer.write_image_data(&bytes).expect("pixels");
    })
    .join()
    .expect("drawn");
}

#[test]
fn the_readers_are_listed_once_for_each_opening_of_the_page() {
    i_slint_backend_testing::init_no_event_loop();
    let mut setup = setup_with(Fault::None, &[]);
    let window = MainWindow::new().expect("window");
    let _view = View::new(&window, &mut setup.controller);
    let listed = Rc::new(std::cell::Cell::new(0));
    let count = listed.clone();
    wire_opened(&window, move |_| count.set(count.get() + 1));
    window.show().expect("show");
    let drawn = || {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(20));
        slint::platform::update_timers_and_animations();
    };
    let open = |page| {
        window.set_page(page);
        ElementQuery::from_root(&window)
            .match_predicate(|_| false)
            .find_all();
        drawn();
    };
    open(PAGE);
    refresh(&window, setup.controller.settings());
    drawn();
    assert_eq!(listed.get(), 1, "a redraw does not list again");
    open(0);
    open(PAGE);
    assert_eq!(listed.get(), 2);
}

#[test]
fn scrolling_capture_hints_follow_the_switch() {
    i_slint_backend_testing::init_no_event_loop();
    let mut setup = setup_with(Fault::None, &[]);
    let window = MainWindow::new().expect("window");
    let _view = View::new(&window, &mut setup.controller);
    refresh(&window, setup.controller.settings());
    let state = window.global::<ScreenCaptureState>();
    assert_eq!(
        state.get_scrolling_capture(),
        screen_capture::SCROLLING_CAPTURE
    );
    window.set_page(PAGE);
    // tall enough that the whole page including "Good to know" is in view
    window.window().set_size(PhysicalSize::new(960, 1800));
    window.show().expect("show");
    let has_text = |needle: &'static str| {
        ElementQuery::from_root(&window)
            .match_predicate(move |el| el.accessible_label().is_some_and(|l| l.contains(needle)))
            .find_first()
            .is_some()
    };
    assert!(has_text("Administrator windows"), "Good to know is queried");
    assert!(has_text("HDR screens"), "Good to know is queried");
    assert_eq!(
        has_text("Scrolling captures"),
        screen_capture::SCROLLING_CAPTURE
    );
    assert_eq!(has_text("long pages"), screen_capture::SCROLLING_CAPTURE);
}
