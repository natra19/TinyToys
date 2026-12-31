//! The test helpers themselves: typing, reading back, clicking, screenshots.

use std::path::PathBuf;
use std::time::Duration;

use tt_win::focus::Target;
use tt_win::input::{InputError, Modifiers, held_modifiers, send_chord, wait_modifiers_released};
use tt_win::test_support::{
    EditKind, HeldKeys, TestWindow, WindowOptions, chord, click, recovered_releases, screenshot,
    swallow_next_key_up, swallow_next_key_up_unseen, type_text,
};
use tt_win::window_style::{Point, window_rect};

use crate::common::{desktop, report, wait_until};

const F4: u16 = 0x73;
const F24: u16 = 0x87;

#[test]
#[ignore = "uses the real desktop"]
fn types_clicks_and_captures_its_own_window() {
    let Some(desktop) = desktop() else { return };
    let window = TestWindow::open(EditKind::Edit, WindowOptions::default()).expect("window");
    assert!(window.focus());
    let target = window.target().expect("target");
    assert!(!target.is_above_us() && !target.is_console() && target.is_valid());
    let rect = window_rect(target.id()).expect("rect");
    let middle = Point {
        x: rect.x + rect.width / 2,
        y: rect.y + rect.height / 2,
    };
    click(&desktop.session, &target, middle).expect("click");
    type_text(&desktop.session, &target, "Tiếng Việt 漢字").expect("type");
    assert!(wait_until(Duration::from_secs(3), || window.text()
        == "Tiếng Việt 漢字"));
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("test-window.png");
    screenshot(target.id(), &path).expect("screenshot");
    report("helpers: click, unicode typing, read-back and screenshot work");
}

#[test]
#[ignore = "uses the real desktop"]
fn held_and_swallowed_modifiers_never_stay_down() {
    let Some(desktop) = desktop() else { return };
    let session = &desktop.session;
    let window = TestWindow::open(EditKind::Edit, WindowOptions::default()).expect("window");
    assert!(window.focus());
    let target = window.target().expect("target");
    let mods = Modifiers {
        ctrl: true,
        shift: true,
        ..Modifiers::NONE
    };
    {
        let _held = HeldKeys::press(session, &target, mods).expect("hold");
        assert!(wait_until(Duration::from_secs(1), || held_modifiers() == mods));
        let refused = send_chord(Modifiers::CTRL, F24);
        assert!(
            matches!(refused, Err(InputError::ModifiersHeld)),
            "{refused:?}"
        );
    }
    wait_modifiers_released(Duration::from_secs(1)).expect("released by the guard");

    // SendInput reports success although the release is swallowed by a hook.
    let before = recovered_releases();
    swallow_next_key_up(0x11);
    chord(session, &target, Modifiers::CTRL, F24).expect("chord");
    assert_eq!(
        recovered_releases(),
        before + 1,
        "the lost release was not noticed"
    );
    wait_modifiers_released(Duration::from_secs(1)).expect("released the second time");
    report("helpers: held keys refused a chord; a swallowed Ctrl release was repeated");
}

/// An elevated window that comes to the front between press and release makes Windows drop
/// the release and report the key as up. Simulated, because no test can count on one.
#[test]
#[ignore = "uses the real desktop"]
fn a_lost_release_is_repaired_once_the_key_state_is_readable() {
    let Some(desktop) = desktop() else { return };
    let session = &desktop.session;
    let window = TestWindow::open(EditKind::Edit, WindowOptions::default()).expect("window");
    assert!(window.focus());
    let target = window.target().expect("target");

    let before = recovered_releases();
    swallow_next_key_up_unseen(0x11, Duration::from_millis(400));
    chord(session, &target, Modifiers::CTRL, F24).expect("chord");
    assert_eq!(
        recovered_releases(),
        before + 1,
        "the early look was believed"
    );
    wait_modifiers_released(Duration::from_secs(1)).expect("released the second time");
}

/// Alt+F4 closes the window while Alt is still down, so the release goes to whatever
/// window is next.
#[test]
#[ignore = "uses the real desktop"]
fn closing_a_window_by_keyboard_leaves_no_modifier_down() {
    let Some(desktop) = desktop() else { return };
    let alt = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    let before = recovered_releases();
    for round in 0..10 {
        let window = TestWindow::open(EditKind::Edit, WindowOptions::default()).expect("window");
        assert!(window.focus());
        let target = window.target().expect("target");
        chord(&desktop.session, &target, alt, F4).expect("chord");
        // The key state is only readable with a window like ours in front.
        assert!(
            wait_until(Duration::from_secs(3), || !target.is_valid()
                && Target::foreground()
                    .is_some_and(|t| t.pid() == std::process::id())),
            "round {round}: a window of another program got the foreground"
        );
        wait_modifiers_released(Duration::from_secs(1)).expect("Alt is up");
    }
    assert_eq!(recovered_releases(), before, "a release was lost");
}
