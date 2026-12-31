//! FP-01: the FPS states of the settings page, walked with the app's fake access. The fake
//! starts no elevated process; nothing is pressed before the app says it is in use.

use e2e::{App, Desk, Window, wait_until};
use tt_win::input::Modifiers;

use crate::color_picker_support::scroll_down_to;
use crate::common::{SETTINGS, VK_ENTER, go_to, wait_saved};
use crate::performance_overlay::tab_to;

const FAKE: &str = "TINYTOYS_FAKE_ACCESS";
const STATE: &str = "set-perf-fps-state";
const TURN_ON: &str = "set-perf-fps-turn-on";
const RETRY: &str = "set-perf-fps-retry";
const REMOVE: &str = "set-perf-fps-remove";
const CANCEL: &str = "set-perf-fps-dialog-cancel";

fn access(list: &str) -> Vec<(&'static str, String)> {
    vec![(FAKE, list.to_owned())]
}

/// The settings page, only once the app has said that it uses the fake.
#[track_caller]
fn open_page(desk: &Desk, app: &App) -> Window {
    let page = app.open_settings();
    page.activate(desk);
    assert!(
        app.log().contains("fake FPS access in use"),
        "this build has no fake: pressing a button could raise a Windows prompt"
    );
    go_to(desk, &page, "nav-performance", "open-performance");
    // the FPS group ends the page: what is below the fold is not in the tree
    scroll_down_to(desk, &page, STATE);
    page
}

#[track_caller]
fn wait_state(page: &Window, expected: &str) {
    wait_until(&format!("the state '{expected}'"), || {
        page.try_element(STATE)
            .is_some_and(|state| state.name() == expected)
    });
}

#[track_caller]
fn press(desk: &Desk, page: &Window, id: &str) {
    tab_to(desk, page, id);
    page.press(desk, Modifiers::NONE, VK_ENTER);
}

/// Presses `id`, which opens a question with Cancel focused.
#[track_caller]
fn ask(desk: &Desk, page: &Window, id: &str) {
    press(desk, page, id);
    wait_until("Cancel to have the keyboard", || {
        page.focused_id() == CANCEL
    });
}

/// The second button of the question.
#[track_caller]
fn answer(desk: &Desk, page: &Window, id: &str) {
    press(desk, page, id);
    wait_until("the question to close", || {
        page.try_element(CANCEL).is_none()
    });
}

const WAITING: &str = "Waiting for Windows...";
const SIGN_OUT: &str = "Access added. FPS will show after you next sign in to Windows.";

#[test]
#[ignore = "uses the real desktop"]
fn fp01_states() {
    let Some(desk) = Desk::acquire("FP-01") else {
        return;
    };
    let mut app =
        App::launch_with_variables("FP-01", SETTINGS, access("off,cancelled,failed,done"));
    let page = open_page(&desk, &app);
    wait_state(&page, "FPS is off.");

    // Cancel changes nothing, and takes no outcome from the list
    ask(&desk, &page, TURN_ON);
    page.press(&desk, Modifiers::NONE, VK_ENTER);
    wait_until("the question to close", || {
        page.try_element(CANCEL).is_none()
    });
    wait_until("the focus back", || page.focused_id() == TURN_ON);
    wait_state(&page, "FPS is off.");

    ask(&desk, &page, TURN_ON);
    answer(&desk, &page, "set-perf-fps-dialog-continue");
    wait_state(&page, WAITING);
    wait_state(
        &page,
        "Windows didn't allow the change. Nothing was changed.",
    );
    press(&desk, &page, RETRY);
    wait_state(
        &page,
        "FPS is blocked on this PC. A policy may not allow this access.",
    );
    press(&desk, &page, RETRY);
    wait_state(&page, SIGN_OUT);
    wait_saved(&app, "performance", "fps_added_by_app", "true");
    assert!(page.try_element(REMOVE).is_some());

    // the next sign-in
    app.set_variables(access("active,done"));
    app.restart();
    let page = open_page(&desk, &app);
    wait_state(&page, "FPS is on.");
    ask(&desk, &page, REMOVE);
    answer(&desk, &page, "set-perf-fps-dialog-remove");
    wait_state(&page, "Access removed. It ends fully after you sign out.");
    assert!(page.try_element(TURN_ON).is_some());
    drop(app);

    // access that TinyToys did not add
    let app = App::launch_with_variables("FP-01", SETTINGS, access("active"));
    let page = open_page(&desk, &app);
    wait_state(
        &page,
        "FPS is on. Your account already had this access, so TinyToys won't remove it.",
    );
    for button in [TURN_ON, RETRY, REMOVE] {
        assert!(page.try_element(button).is_none(), "{button}");
    }
}
