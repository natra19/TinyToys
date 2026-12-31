mod annotate;
pub(crate) mod fake;
mod recording;
mod scrolling;

use tt_core::capture::names::Stamp;
use tt_core::capture::{Point, Rect};
use tt_win::capture_overlay::{Cursor, Escape, Handles};

pub(crate) use fake::{FakeDesk, at, pixel, rect};

use super::*;
use crate::output::Finish;

pub(super) const TAKEN: Stamp = Stamp {
    year: 2026,
    month: 12,
    day: 29,
    hour: 14,
    minute: 20,
    second: 5,
};

pub(super) fn flow_on(desk: FakeDesk) -> Flow {
    Flow::new(Box::new(desk), at(50, 50), Prefs::default(), None).expect("monitors")
}

pub(super) fn flow() -> Flow {
    flow_on(FakeDesk::default())
}

pub(super) fn key_of(flow: &mut Flow, key: Key) -> Step {
    flow.handle(Input::Key {
        key,
        shift: false,
        control: false,
    })
}

pub(super) fn char_of(flow: &mut Flow, c: char) -> Step {
    key_of(flow, Key::Char(c))
}

pub(super) fn esc(flow: &mut Flow) -> Step {
    key_of(flow, Key::Escape)
}

pub(super) fn drag(flow: &mut Flow, from: Point, to: Point) -> Step {
    flow.handle(Input::Pressed {
        at: from,
        clicks: 1,
    });
    flow.handle(Input::Moved { at: to });
    flow.handle(Input::Released { at: to })
}

pub(super) fn click(flow: &mut Flow, p: Point) -> Step {
    drag(flow, p, p)
}

fn selected(flow: &Flow) -> Option<Rect> {
    flow.view().selection.map(|s| s.rect)
}

#[test]
fn hovering_outlines_a_window_with_its_title_and_size() {
    let mut flow = flow();
    flow.handle(Input::Moved { at: at(120, 130) });
    let view = flow.view();
    let outline = view.outline.expect("a window");
    assert_eq!(outline.rect, rect(100, 100, 300, 200));
    assert_eq!(outline.label, "Trip planner \u{b7} 300 \u{d7} 200");
    assert_eq!(view.magnifier, Some(at(120, 130)));
    assert!(matches!(view.escape, Escape::Closes));
    let chrome = flow.chrome();
    assert!(chrome.strip.is_some() && chrome.bar.is_none() && chrome.panel.is_none());
}

#[test]
fn a_protected_window_says_that_it_appears_black() {
    let mut flow = flow();
    flow.handle(Input::Moved { at: at(520, 130) });
    let panel = flow.chrome().panel.expect("a notice");
    assert_eq!(panel.title, "This window blocks capture.");
    assert_eq!(
        panel.body,
        "It appears black in screenshots and recordings."
    );
}

#[test]
fn a_click_takes_the_window_and_a_click_on_the_desktop_the_monitor() {
    let mut flow = flow();
    click(&mut flow, at(120, 130));
    assert_eq!(selected(&flow), Some(rect(100, 100, 300, 200)));
    assert!(flow.chrome().bar.is_some() && flow.chrome().strip.is_none());
    esc(&mut flow);
    click(&mut flow, at(-50, 200));
    assert_eq!(selected(&flow), Some(rect(-400, 0, 400, 300)));
}

#[test]
fn a_drag_across_monitors_is_composed_pixel_for_pixel() {
    let mut flow = flow();
    drag(&mut flow, at(-20, 10), at(29, 19));
    assert_eq!(selected(&flow), Some(rect(-20, 10, 50, 10)));
    let shot = flow.shot(TAKEN).expect("a shot");
    assert_eq!((shot.base.width(), shot.base.height()), (50, 10));
    let bytes = shot.base.bgra();
    assert_eq!(bytes[0..4], pixel(-20, 10));
    assert_eq!(bytes[bytes.len() - 4..], pixel(29, 19));
    assert_eq!(shot.place.work, rect(-400, 0, 400, 300));
}

#[test]
fn a_capture_needs_no_pointer() {
    let mut flow = flow();
    // the pointer starts at 50,50: on to the planner
    for _ in 0..6 {
        flow.handle(Input::Key {
            key: Key::Right,
            shift: true,
            control: false,
        });
    }
    for _ in 0..6 {
        flow.handle(Input::Key {
            key: Key::Down,
            shift: true,
            control: false,
        });
    }
    assert_eq!(key_of(&mut flow, Key::Enter), Step::Stay);
    assert_eq!(selected(&flow), Some(rect(100, 100, 300, 200)));
    key_of(&mut flow, Key::Right);
    key_of(&mut flow, Key::Up);
    flow.handle(Input::Key {
        key: Key::Left,
        shift: true,
        control: true,
    });
    assert_eq!(selected(&flow), Some(rect(101, 99, 290, 200)));
    assert_eq!(key_of(&mut flow, Key::Enter), Step::Finish(Finish::Copy));
    let save = flow.handle(Input::Key {
        key: Key::Char('S'),
        shift: false,
        control: true,
    });
    assert_eq!(save, Step::Finish(Finish::Save));
    assert_eq!(char_of(&mut flow, 'E'), Step::Finish(Finish::Preview));
    assert_eq!(key_of(&mut flow, Key::Tab), Step::FocusChrome);
}

#[test]
fn handles_resize_the_selection_and_inside_moves_it() {
    let mut flow = flow();
    drag(&mut flow, at(100, 100), at(299, 299));
    flow.handle(Input::Moved { at: at(299, 299) });
    assert_eq!(flow.view().cursor, Cursor::SizeNorthWestSouthEast);
    assert_eq!(flow.view().selection.map(|s| s.handles), Some(Handles::All));
    drag(&mut flow, at(299, 299), at(349, 279));
    assert_eq!(selected(&flow), Some(rect(100, 100, 250, 180)));
    drag(&mut flow, at(200, 200), at(190, 230));
    assert_eq!(selected(&flow), Some(rect(90, 130, 250, 180)));
    // outside starts a new area
    drag(&mut flow, at(500, 400), at(539, 439));
    assert_eq!(selected(&flow), Some(rect(500, 400, 40, 40)));
    assert_eq!(
        flow.view().selection.map(|s| s.handles),
        Some(Handles::Corners)
    );
}

#[test]
fn a_double_click_inside_copies() {
    let mut flow = flow();
    drag(&mut flow, at(100, 100), at(299, 299));
    let step = flow.handle(Input::Pressed {
        at: at(200, 200),
        clicks: 2,
    });
    assert_eq!(step, Step::Finish(Finish::Copy));
}

#[test]
fn window_mode_takes_the_window_by_itself() {
    let mut flow = flow();
    char_of(&mut flow, '2');
    drag(&mut flow, at(120, 130), at(160, 170));
    assert_eq!(
        selected(&flow),
        Some(rect(100, 100, 300, 200)),
        "no free area in window mode"
    );
    let patches = flow.take_patches();
    assert_eq!(patches.len(), 1, "laid over the frozen screen");
    assert_eq!(patches[0].1.bgra()[0..4], [7, 8, 9, 255]);
    let shot = flow.shot(TAKEN).expect("a shot");
    assert_eq!(shot.base.bgra()[0..4], [7, 8, 9, 255]);
    // moved, it is an area of the screen again
    key_of(&mut flow, Key::Right);
    let restored = flow.take_patches();
    assert_eq!(restored[0].1.bgra()[0..4], pixel(100, 100));
    let shot = flow.shot(TAKEN).expect("a shot");
    assert_eq!(shot.base.bgra()[0..4], pixel(101, 100));
}

#[test]
fn a_window_that_closed_is_said_and_no_longer_offered() {
    let mut flow = flow_on(FakeDesk {
        window_answer: Err(WindowError::Closed),
        ..FakeDesk::default()
    });
    char_of(&mut flow, '2');
    click(&mut flow, at(120, 130));
    assert_eq!(selected(&flow), None);
    let panel = flow.chrome().panel.expect("a message");
    assert_eq!(panel.title, "That window has closed.");
    flow.handle(Input::Moved { at: at(121, 131) });
    assert!(flow.view().outline.is_none());
}

#[test]
fn a_window_without_own_pixels_comes_from_the_frozen_screen() {
    let mut flow = flow_on(FakeDesk {
        window_answer: Err(WindowError::Unavailable),
        ..FakeDesk::default()
    });
    char_of(&mut flow, '2');
    click(&mut flow, at(120, 130));
    let shot = flow.shot(TAKEN).expect("a shot");
    assert_eq!(shot.base.bgra()[0..4], pixel(100, 100));
}

#[test]
fn the_screen_and_last_region_keys() {
    let mut flow = flow();
    char_of(&mut flow, 'L');
    assert_eq!(selected(&flow), None, "no last region yet");
    // Two monitors: `3` enters Screen mode with the picker; Enter takes the focused monitor.
    char_of(&mut flow, '3');
    assert_eq!(flow.mode(), Mode::Screen);
    assert!(flow.chrome().screen_picker.is_some());
    assert_eq!(selected(&flow), None);
    key_of(&mut flow, Key::Enter);
    assert_eq!(selected(&flow), Some(rect(0, 0, 800, 600)));

    let last = Some(rect(10, 20, 30, 40));
    let desk = Box::new(FakeDesk::default());
    let mut flow = Flow::new(desk, at(0, 0), Prefs::default(), last).expect("monitors");
    char_of(&mut flow, 'L');
    assert_eq!(selected(&flow), last);
}

#[test]
fn screen_mode_takes_single_monitor_at_once_and_lets_multi_monitor_pick_without_dragging() {
    // Single monitor: pressing `3` takes it immediately without opening the picker.
    let single = FakeDesk {
        monitors: vec![FakeDesk::default().monitors[0]],
        ..FakeDesk::default()
    };
    let mut flow_one = flow_on(single);
    char_of(&mut flow_one, '3');
    assert_eq!(selected(&flow_one), Some(rect(0, 0, 800, 600)));
    assert!(flow_one.chrome().screen_picker.is_none());

    // Two monitors: dragging does not create a free region; hovering in the panel outlines that
    // monitor; clicking takes it; `A` takes all screens joined in desktop arrangement.
    let mut flow = flow();
    char_of(&mut flow, '3');
    assert_eq!(flow.mode(), Mode::Screen);
    drag(&mut flow, at(100, 100), at(300, 300));
    // Releasing on the real desktop takes the monitor under the pointer, never a free area.
    assert_eq!(selected(&flow), Some(rect(0, 0, 800, 600)));

    esc(&mut flow);
    assert_eq!(selected(&flow), None);
    // Hover monitor 0 (the left -400..0 monitor in sorted order) from the panel -> outlines it.
    flow.handle(Input::Do(Action::HoverScreen(Some(
        crate::pick::ScreenPick::Monitor(0),
    ))));
    assert_eq!(
        flow.view().outline.as_ref().map(|o| o.rect),
        Some(rect(-400, 0, 400, 300))
    );
    // Click tile 0 -> selects the left monitor.
    flow.handle(Input::Do(Action::PickScreen(0)));
    assert_eq!(selected(&flow), Some(rect(-400, 0, 400, 300)));

    // Back to picker: arrows move spatially, `A` takes All screens.
    esc(&mut flow);
    char_of(&mut flow, 'A');
    assert_eq!(selected(&flow), Some(rect(-400, 0, 1200, 600)));
    let shot = flow.shot(TAKEN).expect("all screens shot");
    assert_eq!((shot.base.width(), shot.base.height()), (1200, 600));
    // Area on no monitor (-400..0, 300..600) stays transparent (alpha = 0).
    let empty_at = ((350 * 1200 + 10) * 4) as usize;
    assert_eq!(shot.base.bgra()[empty_at + 3], 0);
}

#[test]
fn window_mode_picker_lists_minimised_last_outlines_hovered_and_captures_covered() {
    let mut desk = FakeDesk::default();
    desk.windows.push(WindowInfo {
        id: 99,
        pid: 199,
        bounds: Rect::default(),
        title: "Minimised Mail".to_owned(),
        blocked: false,
        minimized: true,
    });
    let mut flow = flow_on(desk);
    char_of(&mut flow, '2');
    let picker = flow.chrome().window_picker.expect("window picker");
    assert_eq!(picker.windows.len(), 3);
    assert!(!picker.windows[0].minimized);
    assert!(!picker.windows[1].minimized);
    assert!(picker.windows[2].minimized);
    assert_eq!(picker.windows[2].subtitle, "Minimised");

    // Hovering a visible window in the panel outlines it on the overlay.
    flow.handle(Input::Do(Action::HoverWindow(Some(2))));
    assert_eq!(
        flow.view().outline.as_ref().map(|o| o.rect),
        Some(rect(500, 100, 200, 150))
    );

    // Picking a minimised window does nothing (never restores it).
    flow.handle(Input::Do(Action::PickWindow(99)));
    assert_eq!(selected(&flow), None);

    // Picking a capturable window by handle takes it with WGC Window capture.
    flow.handle(Input::Do(Action::PickWindow(1)));
    assert_eq!(selected(&flow), Some(rect(100, 100, 300, 200)));
    assert!(flow.chrome().window_picker.is_none());
}

#[test]
fn the_delay_menu_is_a_step_of_its_own() {
    let mut flow = flow();
    char_of(&mut flow, 'D');
    assert!(flow.chrome().delay_menu.is_some());
    assert!(matches!(flow.view().escape, Escape::Reported));
    assert_eq!(esc(&mut flow), Step::Stay);
    assert!(flow.chrome().delay_menu.is_none());
    char_of(&mut flow, 'D');
    assert_eq!(char_of(&mut flow, '0'), Step::Delay(10));
    let menu = flow.handle(Input::Do(Action::Delay(5)));
    assert_eq!(menu, Step::Delay(5));
}

#[test]
fn esc_goes_back_from_a_selection_to_the_screen_and_then_closes() {
    let mut flow = flow();
    drag(&mut flow, at(100, 100), at(299, 299));
    assert!(matches!(flow.view().escape, Escape::Reported));
    assert_eq!(esc(&mut flow), Step::Stay);
    assert_eq!(selected(&flow), None);
    assert!(matches!(flow.view().escape, Escape::Closes));
    assert_eq!(esc(&mut flow), Step::Close);
}

#[test]
fn esc_drops_a_drag_first() {
    let mut flow = flow();
    flow.handle(Input::Pressed {
        at: at(100, 100),
        clicks: 1,
    });
    flow.handle(Input::Moved { at: at(200, 200) });
    assert_eq!(esc(&mut flow), Step::Stay);
    assert_eq!(selected(&flow), None);
    flow.handle(Input::Released { at: at(200, 200) });
    assert_eq!(selected(&flow), None, "the release belongs to no drag");
}

#[test]
fn no_memory_ends_the_capture() {
    let mut flow = flow_on(FakeDesk {
        no_memory: true,
        ..FakeDesk::default()
    });
    drag(&mut flow, at(100, 100), at(200, 200));
    assert_eq!(char_of(&mut flow, 'A'), Step::Fail(Failure::Memory));
    assert_eq!(flow.shot(TAKEN).err(), Some(Failure::Memory));
}
