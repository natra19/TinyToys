//! The FPS group, headless. `TT_SHOTS=<folder>` also writes each state as a PNG.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use i_slint_backend_testing::{ElementHandle, mock_elapsed_time};
use performance::fps::{CaptureStatus, FpsSnapshot, Problem};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, WindowAdapter, WindowEvent};
use slint::{PhysicalSize, Rgb8Pixel};
use tt_core::ModuleId;
use tt_core::settings::Theme;

use super::*;
use crate::controller::tests::{Setup, setup_with};
use crate::registry::tests::Fault;
use crate::view::View;
use crate::window::shell_tests::Headless;

use super::super::tests::{PAGE, find, get, open, save as save_png};

const STATE: &str = "set-perf-fps-state";
const TURN_ON: &str = "set-perf-fps-turn-on";
const RETRY: &str = "set-perf-fps-retry";
const REMOVE: &str = "set-perf-fps-remove";
const BUTTONS: [&str; 3] = [TURN_ON, RETRY, REMOVE];

struct Case {
    name: &'static str,
    access: Option<FpsAccess>,
    capture: Option<CaptureStatus>,
    added: bool,
    text: &'static str,
    buttons: &'static [(&'static str, &'static str)],
}

const ON_BUTTON: (&str, &str) = (TURN_ON, "Turn on FPS");
const RETRY_BUTTON: (&str, &str) = (RETRY, "Try again");
const REMOVE_BUTTON: (&str, &str) = (REMOVE, "Remove access");
const WAITING: &str = "Waiting for Windows...";
const SIGN_OUT: &str = "Access added. FPS will show after you next sign in to Windows.";
const BLOCKED: &str = "FPS is blocked on this PC. A policy may not allow this access.";

const fn case(
    name: &'static str,
    access: FpsAccess,
    added: bool,
    text: &'static str,
    buttons: &'static [(&'static str, &'static str)],
) -> Case {
    Case {
        name,
        access: Some(access),
        capture: None,
        added,
        text,
        buttons,
    }
}

fn cases() -> Vec<Case> {
    use FpsAccess as A;
    let mut cases = vec![
        case("off", A::Off, false, "FPS is off.", &[ON_BUTTON]),
        case(
            "unsupported",
            A::Unsupported,
            false,
            "TinyToys can't turn on FPS for this type of Windows account.",
            &[],
        ),
        case("waiting", A::Waiting, true, WAITING, &[]),
        case(
            "refused",
            A::Refused,
            false,
            "Windows didn't allow the change. Nothing was changed.",
            &[RETRY_BUTTON],
        ),
        case(
            "sign-out",
            A::SignOutNeeded,
            true,
            SIGN_OUT,
            &[REMOVE_BUTTON],
        ),
        case("sign-out-not-ours", A::SignOutNeeded, false, SIGN_OUT, &[]),
        case("active", A::Active, true, "FPS is on.", &[REMOVE_BUTTON]),
        case("blocked", A::Blocked, false, BLOCKED, &[RETRY_BUTTON]),
        case(
            "blocked-capture",
            A::Blocked,
            true,
            BLOCKED,
            &[RETRY_BUTTON, REMOVE_BUTTON],
        ),
        case(
            "already",
            A::AlreadyHad,
            false,
            "FPS is on. Your account already had this access, so TinyToys won't remove it.",
            &[],
        ),
        case("removing", A::Removing, true, WAITING, &[]),
        case(
            "removed",
            A::RemovedUntilSignOut,
            true,
            "Access removed. It ends fully after you sign out.",
            &[ON_BUTTON],
        ),
    ];
    let mut no_game = case(
        "no-game",
        A::Active,
        true,
        "FPS is on. No game detected.",
        &[REMOVE_BUTTON],
    );
    no_game.capture = Some(CaptureStatus::NoGame);
    cases.push(no_game);
    cases
}

fn snapshot(case: &Case) -> FpsSnapshot {
    FpsSnapshot {
        access: case.access,
        capture: case.capture,
        added_by_app: case.added,
        usable: matches!(case.access, Some(FpsAccess::Active | FpsAccess::AlreadyHad)),
        problem: None,
    }
}

fn of(access: FpsAccess, added_by_app: bool) -> FpsSnapshot {
    FpsSnapshot {
        access: Some(access),
        capture: None,
        added_by_app,
        usable: matches!(access, FpsAccess::Active | FpsAccess::AlreadyHad),
        problem: None,
    }
}

fn text(window: &MainWindow, id: &str) -> Option<String> {
    find(window, id)?.accessible_label().map(Into::into)
}

/// Runs what `changed` handlers wait for.
fn settle() {
    mock_elapsed_time(Duration::from_millis(50));
}

fn key(window: &MainWindow, key: Key) {
    let text: slint::SharedString = key.into();
    let window = window.window();
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
    settle();
}

fn press(window: &MainWindow, id: &str) {
    get(window, id).invoke_accessible_default_action();
    settle();
}

/// What the page asked Rust to do.
fn record(window: &MainWindow) -> Rc<RefCell<Vec<&'static str>>> {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let state = window.global::<PerformanceState>();
    let log = asked.clone();
    state.on_fps_turn_on(move || log.borrow_mut().push("turn on"));
    let log = asked.clone();
    state.on_fps_remove(move || log.borrow_mut().push("remove"));
    let log = asked.clone();
    state.on_fps_retry(move || log.borrow_mut().push("retry"));
    asked
}

#[test]
fn every_state_has_its_text_and_buttons() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup);
    for case in cases() {
        show(&window, snapshot(&case));
        settle();
        let name = case.name;
        assert_eq!(text(&window, STATE).as_deref(), Some(case.text), "{name}");
        for id in BUTTONS {
            let wanted = case.buttons.iter().find(|(button, _)| *button == id);
            assert_eq!(
                text(&window, id).as_deref(),
                wanted.map(|(_, label)| *label),
                "{name}: {id}"
            );
        }
    }
}

#[test]
fn a_failed_capture_is_said_under_the_state() {
    let mut snapshot = of(FpsAccess::Active, true);
    assert_eq!(message(snapshot), "");
    snapshot.capture = Some(CaptureStatus::StartFailed);
    assert_eq!(message(snapshot), "Couldn't start FPS capture.");
    snapshot.capture = Some(CaptureStatus::Stopped);
    assert_eq!(message(snapshot), "FPS capture stopped.");
    // a refused removal: the page says so, FPS goes on and so does its error
    snapshot.access = Some(FpsAccess::Refused);
    assert_eq!(message(snapshot), "FPS capture stopped.");
    snapshot.access = Some(FpsAccess::Off);
    snapshot.usable = false;
    assert_eq!(message(snapshot), "");
}

#[test]
fn cancel_has_the_keyboard_and_gives_it_back() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup);
    let asked = record(&window);
    show(&window, of(FpsAccess::Off, false));
    press(&window, TURN_ON);
    assert_eq!(
        text(&window, "set-perf-fps-dialog-title").as_deref(),
        Some("Turn on FPS")
    );
    let body = text(&window, "set-perf-fps-dialog-body").expect("body");
    assert!(body.starts_with("TinyToys will add your account"), "{body}");
    assert!(
        body.ends_with("after you next sign in to Windows."),
        "{body}"
    );
    // Enter presses the focused button
    key(&window, Key::Return);
    assert!(find(&window, "set-perf-fps-dialog-title").is_none());
    assert!(asked.borrow().is_empty());
    // and the keyboard is on the button that opened the dialog
    key(&window, Key::Return);
    assert!(find(&window, "set-perf-fps-dialog-title").is_some());
    key(&window, Key::Escape);
    assert!(find(&window, "set-perf-fps-dialog-title").is_none());
    assert!(asked.borrow().is_empty());
}

#[test]
fn continue_turns_on_and_the_removal_asks_first() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup);
    let asked = record(&window);
    show(&window, of(FpsAccess::Off, false));
    press(&window, TURN_ON);
    press(&window, "set-perf-fps-dialog-continue");
    assert_eq!(*asked.borrow(), ["turn on"]);

    show(&window, of(FpsAccess::Refused, false));
    settle();
    // the button that appears takes the keyboard
    key(&window, Key::Return);
    assert_eq!(*asked.borrow(), ["turn on", "retry"]);

    show(&window, of(FpsAccess::Active, true));
    settle();
    press(&window, REMOVE);
    assert_eq!(
        text(&window, "set-perf-fps-dialog-body").as_deref(),
        Some(
            "Remove your account from \"Performance Log Users\"? \
             Other tools that rely on it will lose access too."
        )
    );
    assert_eq!(asked.borrow().len(), 2);
    press(&window, "set-perf-fps-dialog-remove");
    assert_eq!(asked.borrow().last(), Some(&"remove"));
}

#[test]
fn switched_off_the_state_stays_and_the_button_is_disabled() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, view) = open(&mut setup);
    setup.controller.set_enabled(ModuleId::Performance, false);
    view.refresh(&window, &mut setup.controller);
    show(&window, of(FpsAccess::Active, true));
    settle();
    assert_eq!(text(&window, STATE).as_deref(), Some("FPS is on."));
    assert_eq!(get(&window, REMOVE).accessible_enabled(), Some(false));
    let kept = ElementHandle::find_by_accessible_label(
        &window,
        "Turning Performance off keeps this access.",
    )
    .next();
    assert!(kept.is_some());
}

struct Shot {
    name: String,
    snapshot: FpsSnapshot,
    dark: bool,
    on: bool,
    /// The button that opens the dialog to draw; without one the group is drawn.
    dialog: Option<&'static str>,
}

/// Draws on its own thread: a platform can be set once per thread.
fn draw(shot: Shot) {
    std::thread::spawn(move || {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(screen.clone()))).expect("a new thread");
        let mut setup: Setup = setup_with(Fault::None, &[]);
        setup.controller.set_enabled(ModuleId::Performance, shot.on);
        let window = MainWindow::new().expect("window");
        let _view = View::new(&window, &mut setup.controller);
        refresh(&window, false, &performance::fps::Fps::default());
        show(&window, shot.snapshot);
        let theme = if shot.dark { Theme::Dark } else { Theme::Light };
        crate::window::apply(&window, theme);
        window.set_page(PAGE);
        window.show().expect("show");
        screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
        // tall enough that the group is in view without scrolling
        let (width, height) = (960u32, 3600u32);
        screen.set_size(PhysicalSize::new(width, height));
        let mut pixels = vec![Rgb8Pixel::default(); (width * height) as usize];
        let mut render = || {
            for _ in 0..3 {
                slint::platform::update_timers_and_animations();
                screen.request_redraw();
                screen.draw_if_needed(|renderer| {
                    renderer.render(&mut pixels, width as usize);
                });
            }
        };
        render();
        let (from, rows) = if let Some(button) = shot.dialog {
            get(&window, button).invoke_accessible_default_action();
            render();
            // the dialog is in the middle of the window
            (height / 2 - 320, 640)
        } else {
            let top = get(&window, STATE).absolute_position().y as u32;
            (top.saturating_sub(60), 160)
        };
        let start = (from * width) as usize;
        let crop = &pixels[start..start + (rows * width) as usize];
        save_png(&shot.name, (width, rows), crop);
    })
    .join()
    .expect("drawn");
}

#[test]
fn every_state_draws() {
    for dark in [false, true] {
        let theme = if dark { "dark" } else { "light" };
        for case in cases() {
            draw(Shot {
                name: format!("fps-{}-{theme}", case.name),
                snapshot: snapshot(&case),
                dark,
                on: true,
                dialog: None,
            });
        }
        let mut failed = of(FpsAccess::Active, true);
        failed.capture = Some(CaptureStatus::StartFailed);
        let others = [
            ("failed", failed, true, None),
            ("tool-off", of(FpsAccess::Active, true), false, None),
            ("dialog-on", of(FpsAccess::Off, false), true, Some(TURN_ON)),
            (
                "dialog-remove",
                of(FpsAccess::Active, true),
                true,
                Some(REMOVE),
            ),
        ];
        for (name, snapshot, on, dialog) in others {
            draw(Shot {
                name: format!("fps-{name}-{theme}"),
                snapshot,
                dark,
                on,
                dialog,
            });
        }
    }
}

#[test]
fn a_local_failure_has_its_own_text_and_try_again() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup);
    for (problem, said) in [
        (
            Problem::Unread,
            "TinyToys couldn't read your access to FPS.",
        ),
        (
            Problem::NotSaved,
            "TinyToys couldn't save its settings. Nothing was changed.",
        ),
    ] {
        let mut snapshot = of(FpsAccess::Off, false);
        snapshot.problem = Some(problem);
        show(&window, snapshot);
        settle();
        assert_eq!(text(&window, STATE).as_deref(), Some(said));
        assert!(find(&window, RETRY).is_some() && find(&window, TURN_ON).is_none());
    }
}

#[test]
fn a_button_that_appears_later_does_not_take_the_keyboard() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup);
    let asked = record(&window);
    show(&window, of(FpsAccess::Off, false));
    press(&window, TURN_ON);
    key(&window, Key::Escape);
    show(&window, of(FpsAccess::Blocked, false));
    settle();
    key(&window, Key::Return);
    assert!(asked.borrow().is_empty());
}

#[test]
fn a_switched_off_tool_says_it_keeps_the_access_also_when_blocked() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, view) = open(&mut setup);
    setup.controller.set_enabled(ModuleId::Performance, false);
    view.refresh(&window, &mut setup.controller);
    show(&window, of(FpsAccess::Blocked, true));
    settle();
    let kept = "Turning Performance off keeps this access.";
    assert!(
        ElementHandle::find_by_accessible_label(&window, kept)
            .next()
            .is_some()
    );
}
