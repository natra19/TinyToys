//! Decoding of raw mouse input, and that listening is undone. No input is generated.

use windows::Win32::UI::Input::{RAWINPUT, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE};

use crate::record::video::mouse::{ClickListener, is_press, registered};

fn input(kind: u32, flags: u16) -> RAWINPUT {
    let mut input = RAWINPUT::default();
    input.header.dwType = kind;
    input.data.mouse.Anonymous.Anonymous.usButtonFlags = flags;
    input
}

#[test]
fn only_presses_of_a_mouse_button_count() {
    let mouse = RIM_TYPEMOUSE.0;
    // left, right, middle down
    for flags in [0x0001, 0x0004, 0x0010] {
        assert!(is_press(&input(mouse, flags)), "{flags:#x}");
    }
    // a move, the releases, the side buttons and the wheel
    for flags in [0, 0x0002, 0x0008, 0x0020, 0x0040, 0x0100, 0x0400] {
        assert!(!is_press(&input(mouse, flags)), "{flags:#x}");
    }
    assert!(!is_press(&input(RIM_TYPEKEYBOARD.0, 0x0001)));
}

#[test]
fn listening_registers_the_mouse_and_takes_it_back() {
    let _limit = super::time_limit(20);
    assert!(!registered());
    let listener = ClickListener::start(|_| {}).unwrap();
    assert!(registered());
    drop(listener);
    assert!(!registered());
}
