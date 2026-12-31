//! A picture of every state, in both themes, on every monitor.

use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use tt_win::test_support::{move_mouse, screenshot, skip, type_text};
use tt_win::window_style::{Monitor, Point, monitor_at, window_rect};

use crate::ui_thread::{Desk, VK_DOWN, VK_ESCAPE, VK_RIGHT, VK_TAB, drop_popup, on_ui, with_popup};

const PAINT: Duration = Duration::from_millis(400);

#[derive(Clone, Copy)]
enum Step {
    Key(u16),
    Type(&'static str),
    Remove(&'static str),
}

/// Picture name, demo state and what to do before the picture.
fn scenarios() -> Vec<(&'static str, &'static str, Vec<Step>)> {
    use Step::{Key, Remove, Type};
    vec![
        ("current", "current", vec![Key(VK_TAB)]),
        ("warning", "warning", vec![Key(VK_TAB)]),
        ("warning-history", "warning", vec![]),
        ("private", "private", vec![]),
        ("empty", "empty", vec![Key(VK_TAB)]),
        ("history", "history", vec![]),
        (
            "scrolled",
            "history",
            (0..11).map(|_| Key(VK_DOWN)).collect(),
        ),
        ("filtered", "history", vec![Type("da nang")]),
        ("no-match", "history", vec![Type("zzz")]),
        ("removed", "history", vec![Remove("1")]),
        ("expanded", "history", vec![Key(VK_RIGHT)]),
        (
            "expanded-child",
            "history",
            vec![Key(VK_RIGHT), Key(VK_RIGHT)],
        ),
        (
            "expanded-image",
            "history",
            vec![Key(VK_DOWN), Key(VK_RIGHT)],
        ),
        ("loading", "loading", vec![]),
        // without items the popup goes to Current by itself; Tab leads back
        ("off", "history-off", vec![Key(VK_TAB)]),
        ("unreadable", "history-unreadable", vec![Key(VK_TAB)]),
        ("history-empty", "history-empty", vec![Key(VK_TAB)]),
    ]
}

/// The monitors, found by asking for points all around.
fn monitors() -> Vec<Monitor> {
    let mut found: Vec<Monitor> = Vec::new();
    for x in (-8000..=12000).step_by(400) {
        for y in [-1500, 0, 500, 1500, 2500] {
            if let Ok(monitor) = monitor_at(Point { x, y })
                && !found.iter().any(|m| m.bounds == monitor.bounds)
            {
                found.push(monitor);
            }
        }
    }
    found
}

fn take(
    desk: &Desk,
    folder: &std::path::Path,
    monitor: &Monitor,
    dark: bool,
) -> Result<(), String> {
    let middle = Point {
        x: monitor.work.x + monitor.work.width / 3,
        y: monitor.work.y + monitor.work.height / 4,
    };
    let theme = if dark { "dark" } else { "light" };
    let percent = monitor.dpi * 100 / 96;
    for (name, state, steps) in scenarios() {
        move_mouse(&desk.session, middle)?;
        let popup = desk.open(state, dark)?;
        for step in steps {
            thread::sleep(Duration::from_millis(60));
            match step {
                Step::Key(vk) => desk.press(&popup, vk)?,
                Step::Type(text) => type_text(&desk.session, &popup, text)?,
                Step::Remove(id) => {
                    with_popup(move |popup| popup.item_removed(id));
                }
            }
        }
        thread::sleep(PAINT);
        let window = popup.id();
        let rect = window_rect(window).map_err(|e| e.to_string())?;
        println!("{name} {theme} {percent}%: {rect:?}");
        screenshot(
            window,
            &folder.join(format!("popup-{name}-{theme}-{percent}.png")),
        )?;
        desk.press(&popup, VK_ESCAPE)?;
        thread::sleep(Duration::from_millis(60));
        if popup.is_foreground() {
            desk.press(&popup, VK_ESCAPE)?;
        }
        drop_popup();
        on_ui(|| {});
    }
    Ok(())
}

#[test]
#[ignore = "takes the keyboard, mouse and focus"]
fn popup_screenshots() {
    let Some(folder) = std::env::var_os("TT_POPUP_SHOTS").map(PathBuf::from) else {
        return skip("TT_POPUP_SHOTS is not set");
    };
    let desk = match Desk::start() {
        Ok(desk) => desk,
        Err(reason) => return skip(&reason),
    };
    for monitor in monitors() {
        for dark in [false, true] {
            take(&desk, &folder, &monitor, dark).expect("pictures");
        }
    }
}
