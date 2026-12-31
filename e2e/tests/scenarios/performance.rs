//! PM-01 (list), PM-02 (end task), PM-03 (end tree) and PM-04 (refusals). No screenshots: the
//! list shows the user's processes.

use e2e::{App, Desk, Window, wait_until};
use tt_win::input::Modifiers;
use tt_win::window_style::Point;

use crate::color_picker_support::scroll_down_at;

use crate::common::{CHORD, VK_ENTER};
use crate::performance_support::*;

/// The app with its window open from the hotkey, sent from the settings window.
fn open_by_hotkey(scenario: &'static str, desk: &Desk) -> (App, Window) {
    let app = App::launch(scenario, &settings()).without_screenshots();
    let page = app.open_settings();
    page.activate(desk);
    press_hotkey(desk, &page);
    let window = wait_open(&app);
    (app, window)
}

fn top(window: &Window, id: &str) -> Option<i32> {
    Some(window.try_element(id)?.bounds()?.1)
}

#[test]
#[ignore = "uses the real desktop"]
fn pm01_list() {
    let Some(desk) = Desk::acquire("PM-01") else {
        return;
    };
    if e2e::hold_hotkey(CHORD, OPEN).is_none() {
        desk.skip("another program owns Ctrl+Alt+Shift+F11");
        return;
    }
    let fakes = Fakes::new();
    let (_app, window) = open_by_hotkey("PM-01", &desk);
    let (a, b) = (fakes.start("a", 0), fakes.start("b", 0));

    filter(&desk, &window, &fakes.prefix);
    wait_row(&window, a.identity);
    wait_row(&window, b.identity);
    let pid = a.identity.pid.to_string();
    let label = window.element(&row(a.identity)).name();
    assert!(label.contains(&pid), "the row does not show its PID");
    assert!(label.contains(&a.name), "the row does not show its name");

    let (first, second) = (row(a.identity), row(b.identity));
    let a_above = |wanted: bool| {
        let tops = (top(&window, &first), top(&window, &second));
        matches!(tops, (Some(x), Some(y)) if (x < y) == wanted)
    };
    window.click(&desk, "proc-col-name");
    wait_until("the names ascending", || a_above(true));
    window.click(&desk, "proc-col-name");
    wait_until("the names descending", || a_above(false));

    filter(&desk, &window, &pid);
    wait_row(&window, a.identity);
}

#[test]
#[ignore = "uses the real desktop"]
fn pm02_end_task() {
    let Some(desk) = Desk::acquire("PM-02") else {
        return;
    };
    let fakes = Fakes::new();
    let app = App::launch("PM-02", &settings()).without_screenshots();
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    let fake = fakes.start("", 0);
    filter(&desk, &window, &fakes.prefix);
    wait_row(&window, fake.identity);

    select_own(&desk, &window, fake.identity);
    ask_to_end(&desk, &window, fake.identity, false);
    check_dialog(&desk, &window, &fake.name, &[fake.identity]);
    window.click(&desk, "dlg-cancel");
    wait_until("the dialog to close", || {
        window.try_element("dlg-confirm").is_none()
    });
    assert!(alive(fake.identity), "Cancel ended the process");

    select_own(&desk, &window, fake.identity);
    ask_to_end(&desk, &window, fake.identity, false);
    check_dialog(&desk, &window, &fake.name, &[fake.identity]);
    window.click(&desk, "dlg-confirm");
    wait_until("the process to end", || !alive(fake.identity));
    fake.assert_young();
    wait_until("the row to go", || {
        window.try_element(&row(fake.identity)).is_none()
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn pm03_end_tree() {
    let Some(desk) = Desk::acquire("PM-03") else {
        return;
    };
    let fakes = Fakes::new();
    let app = App::launch("PM-03", &settings()).without_screenshots();
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    let parent = fakes.start("tree", 2);
    let other = fakes.start("other", 0);
    filter(&desk, &window, &fakes.prefix);
    wait_row(&window, parent.identity);
    wait_row(&window, other.identity);

    select_own(&desk, &window, parent.identity);
    ask_to_end(&desk, &window, parent.identity, true);
    let mut tree = parent.children.clone();
    tree.push(parent.identity);
    check_dialog(&desk, &window, &parent.name, &tree);
    window.click(&desk, "dlg-confirm");
    wait_until("the three processes to end", || {
        !tree.iter().any(|&identity| alive(identity))
    });
    parent.assert_young();
    assert!(alive(other.identity), "an unrelated process was ended");
    wait_row(&window, other.identity);
}

#[test]
#[ignore = "uses the real desktop"]
fn pm04_refusals() {
    let Some(desk) = Desk::acquire("PM-04") else {
        return;
    };
    let app = App::launch("PM-04", &settings()).without_screenshots();
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    filter(&desk, &window, "System");
    // numbers sort descending first: the second click puts PID 4 on top
    window.click(&desk, "proc-col-pid");
    window.click(&desk, "proc-col-pid");
    window.click(&desk, "proc-row-4");
    wait_until("System to be selected", || {
        window.element("proc-row-4").selected() == Some(true)
    });
    window.press(&desk, Modifiers::NONE, VK_ENTER);
    wait_until("the details of System", || {
        window.has_item("PID: 4") && window.has_item("Name: System")
    });
    // nothing destructive is pressed from here on
    // the buttons end the panel, below the fold for this process
    let (x, y, width, height) = window.element("proc-details").bounds().expect("panel");
    let panel = Point {
        x: x + width / 2,
        y: y + height / 2,
    };
    scroll_down_at(&desk, &window, panel, "proc-details-tree");
    for id in ["proc-end", "proc-details-end", "proc-details-tree"] {
        let button = window.element(id);
        assert!(!button.is_enabled(), "{id} is enabled");
        let why = button.description();
        assert!(
            why.starts_with("Windows needs this process."),
            "{id} says {why:?}"
        );
    }
}
