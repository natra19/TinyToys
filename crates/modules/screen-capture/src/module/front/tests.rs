use super::*;

const BEHIND: isize = 9;

fn front(class: &str, ours: bool, visible: bool) -> Option<Front<'_>> {
    Some(Front {
        window: 1,
        class,
        ours,
        visible,
    })
}

#[test]
fn a_shortcut_takes_the_window_in_front_and_a_menu_the_one_before() {
    // front window, taken by a shortcut, taken from a menu
    let cases = [
        (front("Notepad", false, true), Some(1), Some(1)),
        // our settings window by shortcut; our popup or menu owner otherwise
        (front("Settings", true, true), Some(1), Some(BEHIND)),
        (front("Tray", true, false), Some(BEHIND), Some(BEHIND)),
        (front("Progman", false, true), None, None),
        (front("WorkerW", false, true), None, None),
        (front("Shell_TrayWnd", false, true), None, Some(BEHIND)),
        (
            front("Shell_SecondaryTrayWnd", false, true),
            None,
            Some(BEHIND),
        ),
        (None, None, Some(BEHIND)),
    ];
    for (front, shortcut, menu) in cases {
        assert_eq!(pick(front, false, || Some(BEHIND)), shortcut, "{front:?}");
        assert_eq!(pick(front, true, || Some(BEHIND)), menu, "menu: {front:?}");
    }
}
