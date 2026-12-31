use slint::SharedString;
use slint::platform::{Key, WindowEvent};

use super::*;

slint::slint! {
    #[edition = "1.19"]
    export component ModifierProbe inherits Window {
        out property <bool> control;
        forward-focus: scope;
        scope := FocusScope {
            key-pressed(event) => {
                root.control = event.modifiers.control;
                accept
            }
        }
    }
}

#[test]
fn a_closed_settings_window_leaves_no_modifier_down() {
    i_slint_backend_testing::init_no_event_loop();
    let window = MainWindow::new().expect("window");
    on_close(&window, || {});
    window.show().expect("show");
    let text = SharedString::from(Key::Control);
    window
        .window()
        .dispatch_event(WindowEvent::KeyPressed { text });
    window.window().dispatch_event(WindowEvent::CloseRequested);

    let probe = ModifierProbe::new().expect("probe");
    probe.show().expect("show");
    let text = SharedString::from("a");
    probe
        .window()
        .dispatch_event(WindowEvent::KeyPressed { text });
    assert!(!probe.get_control());
}

#[test]
fn the_title_bar_and_taskbar_take_the_size_of_the_screen() {
    let sides = [96, 120, 144, 192].map(icon_sides);
    assert_eq!(sides, [(16, 32), (20, 40), (24, 48), (32, 64)]);
}

#[test]
fn the_default_size_clamps_to_the_work_area_and_relaxes_minimums_when_smaller() {
    let tall = tt_win::window_style::Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    };
    let fit = fit_window_to_work_area(tall, 1.0, (16, 40), (0, 0), PREFERRED_CLIENT, false);
    assert_eq!(fit.client, None);
    assert_eq!(fit.min_client, (720.0, 480.0));

    let low = tt_win::window_style::Rect {
        x: 0,
        y: 0,
        width: 1366,
        height: 720,
    };
    let fit = fit_window_to_work_area(low, 1.0, (16, 40), (0, 0), PREFERRED_CLIENT, false);
    assert_eq!(fit.client, Some((960.0, 680.0)));
    assert_eq!(fit.min_client, (720.0, 480.0));

    let tiny = tt_win::window_style::Rect {
        x: 0,
        y: 0,
        width: 680,
        height: 440,
    };
    let fit = fit_window_to_work_area(tiny, 1.0, (16, 40), (0, 0), PREFERRED_CLIENT, false);
    assert_eq!(fit.client, Some((664.0, 400.0)));
    assert_eq!(fit.min_client, (664.0, 400.0));
}

#[test]
fn windows_keys_dialog_keyboard_focus_and_callbacks_work() {
    use std::cell::RefCell;

    use i_slint_backend_testing::ElementQuery;
    use slint::PhysicalSize;

    i_slint_backend_testing::init_no_event_loop();
    let window = MainWindow::new().expect("window");
    window.window().set_size(PhysicalSize::new(720, 480));
    let events: Rc<RefCell<Vec<&'static str>>> = Rc::default();
    let state = window.global::<AppState>();
    {
        let log = events.clone();
        let weak = window.as_weak();
        state.on_answer_windows_keys(move |on| {
            log.borrow_mut().push(if on { "yes" } else { "no" });
            if let Some(window) = weak.upgrade() {
                window.global::<AppState>().set_ask_windows_keys(false);
            }
        });
    }
    {
        let log = events.clone();
        let weak = window.as_weak();
        state.on_dismiss_windows_keys(move || {
            log.borrow_mut().push("esc");
            if let Some(window) = weak.upgrade() {
                window.global::<AppState>().set_ask_windows_keys(false);
            }
        });
    }

    let find = |id: &'static str| {
        ElementQuery::from_root(&window)
            .match_predicate(move |el| el.accessible_id().is_some_and(|found| found == id))
            .find_first()
    };
    let press = |key: Key| {
        let text = SharedString::from(key);
        window
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text });
    };

    window.show().expect("show");
    state.set_ask_windows_keys(true);
    let title = find("ask-windows-keys-title").expect("dialog title");
    let body = find("ask-windows-keys-body").expect("dialog body");
    let no = find("ask-windows-keys-no").expect("no button");
    let yes = find("ask-windows-keys-yes").expect("yes button");
    assert_eq!(
        title.accessible_label().as_deref(),
        Some("Use TinyToys for the Windows capture keys?")
    );
    let body_text = body.accessible_label().unwrap_or_default();
    for part in [
        "Print Screen",
        "Alt+Print Screen",
        "Win+Shift+S",
        "Win+Shift+R",
        "Screen Capture settings",
    ] {
        assert!(body_text.contains(part), "body missing {part}: {body_text}");
    }
    assert_eq!(no.accessible_label().as_deref(), Some("Keep Snipping Tool"));
    assert_eq!(yes.accessible_label().as_deref(), Some("Use TinyToys"));

    // Esc dismisses without answering.
    press(Key::Escape);
    assert!(find("ask-windows-keys-title").is_none());
    assert_eq!(*events.borrow(), ["esc"]);

    // Enter acts on the initially focused safe No button and records no.
    state.set_ask_windows_keys(true);
    assert!(find("ask-windows-keys-no").is_some());
    press(Key::Return);
    assert!(find("ask-windows-keys-title").is_none());
    assert_eq!(*events.borrow(), ["esc", "no"]);

    // Tab moves focus to Yes, and Enter records yes.
    state.set_ask_windows_keys(true);
    press(Key::Tab);
    press(Key::Return);
    assert!(find("ask-windows-keys-title").is_none());
    assert_eq!(*events.borrow(), ["esc", "no", "yes"]);

    // Focus stays trapped inside the dialog: Tab twice wraps back to No.
    state.set_ask_windows_keys(true);
    press(Key::Tab);
    press(Key::Tab);
    press(Key::Return);
    assert!(find("ask-windows-keys-title").is_none());
    assert_eq!(*events.borrow(), ["esc", "no", "yes", "no"]);
}
