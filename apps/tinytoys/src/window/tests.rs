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
