//! What the desktop session of 2026-12-30 found: `Import` must stay under the pointer, and the
//! shortcut of Environments must not be one another program holds.

use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, SharedString};

use super::render_tests::Screen;
use crate::module::tests::Setup;

fn top(screen: &Screen, id: &str) -> f32 {
    let element = screen.setup.find(id).expect(id);
    element.absolute_position().y
}

#[test]
fn the_import_button_and_the_segments_stay_where_they_are() {
    let screen = Screen::new(false);
    screen.act("import", 0);
    for (width, height) in [(1100, 720), (800, 520)] {
        screen
            .screen
            .set_size(slint::PhysicalSize::new(width, height));
        screen.act("imp-kind", 0);
        screen.edit("import-curl", "");
        let segments = top(&screen, "http-import-curl");
        let button = top(&screen, "http-import-run");
        // a note of one line, then of two
        for command in [
            "curl https://a.test --retry 3",
            "curl https://a.test --retry 3 --limit-rate 1k --keepalive-time 5 \
             --retry-delay 2 --retry-max-time 9 --max-redirs 4 --speed-limit 3 --speed-time 8",
        ] {
            screen.edit("import-curl", command);
            assert_eq!(
                top(&screen, "http-import-run"),
                button,
                "{width}: {command}"
            );
            assert_eq!(top(&screen, "http-import-curl"), segments, "{command}");
        }
        for kind in 1..6 {
            screen.act("imp-kind", kind);
            assert_eq!(top(&screen, "http-import-curl"), segments, "segment {kind}");
            let below = top(&screen, "http-import-run");
            assert!(below + 28.0 < height as f32, "{kind}: {below} of {height}");
        }
        screen.act("imp-kind", 0);
        let below = top(&screen, "http-import-run");
        assert!(below + 28.0 < height as f32, "{below} of {height}");
    }
}

fn press(setup: &Setup, texts: &[SharedString]) {
    let window = setup.ui();
    for text in texts {
        let text = text.clone();
        window
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text });
    }
    for text in texts.iter().rev() {
        let text = text.clone();
        window
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text });
    }
    setup.settle();
}

#[test]
fn ctrl_shift_g_opens_and_closes_environments() {
    let setup = Setup::opened();
    let keys: [SharedString; 3] = [Key::Control.into(), Key::Shift.into(), "G".into()];
    press(&setup, &keys);
    assert!(setup.data(|d| d.get_env_view()));
    press(&setup, &keys);
    assert!(!setup.data(|d| d.get_env_view()));
}

/// Pictures for review, written when `TT_SHOTS` names a folder.
#[test]
fn the_import_dialog_draws() {
    let screen = Screen::new(false);
    screen.act("import", 0);
    screen.draw("import-curl-empty");
    screen.edit(
        "import-curl",
        "curl https://api.example.test/books --retry 3 --limit-rate 1k",
    );
    screen.draw("import-curl-note");
    screen.act("imp-kind", 1);
    screen.draw("import-postman");
}
