use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, MF_CHECKED, MF_SEPARATOR, MF_STRING,
};

use super::*;

fn paint(name: &str, size: u32, _: [u8; 3]) -> Option<Vec<u8>> {
    ["Pick a color", "Keep awake", "A & B"]
        .contains(&name)
        .then(|| vec![255; (size * size * 4) as usize])
}

fn has_picture(menu: HMENU, position: u32) -> bool {
    let mut info = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_BITMAP,
        ..Default::default()
    };
    // SAFETY: `info` says its size.
    unsafe { GetMenuItemInfoW(menu, position, true, &mut info) }.expect("an entry");
    !info.hbmpItem.is_invalid()
}

/// A menu that is never shown.
#[test]
fn entries_get_their_picture_by_name_and_a_checked_one_keeps_its_mark() {
    // SAFETY: the menu is created, filled and destroyed here.
    let menu = unsafe { CreatePopupMenu() }.expect("a menu");
    let add = |flags, text: &str| {
        // SAFETY: the text is copied by the call.
        unsafe { AppendMenuW(menu, flags, 1, &HSTRING::from(text)) }.expect("appended");
    };
    add(MF_STRING, "Pick a color\tWin+Shift+X");
    add(MF_SEPARATOR, "");
    add(MF_STRING | MF_CHECKED, "Keep awake");
    add(MF_STRING, "A && B");
    add(MF_STRING, "Unknown");
    add_pictures(menu, paint, 20);
    let found: Vec<bool> = (0..5).map(|at| has_picture(menu, at)).collect();
    assert_eq!(found, [true, false, false, true, false]);
    // SAFETY: created above.
    unsafe { DestroyMenu(menu) }.expect("destroyed");
}

#[test]
fn a_thread_without_the_window_is_left_alone() {
    assert!(!decorate("tt-no-such-window-class", paint));
}
