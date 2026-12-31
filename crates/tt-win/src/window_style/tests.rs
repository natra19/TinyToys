use super::*;
use crate::system_window::SystemWindow;

const AREA: Rect = Rect {
    x: -1920,
    y: 0,
    width: 1920,
    height: 1040,
};

#[test]
fn keeps_a_rect_that_already_fits() {
    let rect = Rect {
        x: -1000,
        y: 100,
        width: 300,
        height: 200,
    };
    assert_eq!(rect.clamped_to(AREA), rect);
}

#[test]
fn moves_and_shrinks_into_the_area() {
    let rect = Rect {
        x: 500,
        y: -50,
        width: 3000,
        height: 200,
    };
    assert_eq!(
        rect.clamped_to(AREA),
        Rect {
            x: -1920,
            y: 0,
            width: 1920,
            height: 200
        }
    );
}

#[test]
fn styles_and_moves_a_hidden_window() {
    let window = crate::system_window::SystemWindow::new("tt-test-style", |_| {}).expect("window");
    let id = window.id();
    set_tool_window(id).expect("tool window");
    set_no_activate(id).expect("no activate");
    set_topmost(id, true).expect("topmost");
    let rect = Rect {
        x: 10,
        y: 20,
        width: 300,
        height: 200,
    };
    move_window(id, rect).expect("move");
    assert_eq!(window_rect(id).expect("rect"), rect);
    let monitor = monitor_at(cursor_position().expect("cursor")).expect("monitor");
    assert!(monitor.dpi >= 96 && monitor.work.width > 0);
}

#[test]
fn a_tool_window_stays_one_when_its_style_is_rewritten() {
    let window = SystemWindow::new("tt-test-keep-tool", |_| {}).expect("window");
    let id = window.id();
    set_tool_window(id).expect("tool window");
    // what winit does on a change of the window level: the whole style, from its own flags
    // SAFETY: a window of this test.
    unsafe { SetWindowLongPtrW(hwnd(id), GWL_EXSTYLE, WS_EX_APPWINDOW.0 as isize) };
    // SAFETY: as above.
    let style = unsafe { GetWindowLongPtrW(hwnd(id), GWL_EXSTYLE) } as u32;
    assert_eq!(
        style & (WS_EX_TOOLWINDOW.0 | WS_EX_APPWINDOW.0),
        WS_EX_TOOLWINDOW.0
    );
}

#[test]
fn topmost_holds_while_other_windows_change_their_order() {
    let missed: usize = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|thread| {
                scope.spawn(move || {
                    let missed = |n: &usize| {
                        let name = format!("tt-test-topmost-{thread}-{n}");
                        let window = SystemWindow::new(&name, |_| {}).expect("window");
                        set_topmost(window.id(), true).expect("topmost");
                        !is_topmost(window.id())
                    };
                    (0..60).filter(missed).count()
                })
            })
            .collect();
        threads.into_iter().map(|t| t.join().expect("thread")).sum()
    });
    assert_eq!(missed, 0, "windows left where they were");
}
