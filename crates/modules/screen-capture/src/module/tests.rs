mod fakes;
mod recording;
mod scrolling;

use std::panic::{AssertUnwindSafe, catch_unwind};

use tt_core::capture::Point;
use tt_core::{AppHost, AppPaths, Appearance, Environment, Notice, Rgb, SettingsEdit};
use tt_win::capture_overlay::{CloseReason, Escape, View};

use self::fakes::{FakeEnv, FakeOutput, Shared};
use super::engine::Engine;
use super::*;
use crate::flow::tests::fake::{FakeDesk, at, rect};
use crate::flow::{Action, Failure, Input, Key};

struct Rig {
    log: Shared,
    engine: Engine<FakeEnv>,
}

impl Rig {
    fn new() -> Self {
        Self::on(FakeDesk::default())
    }

    fn on(desk: FakeDesk) -> Self {
        let log = Shared::default();
        let env = FakeEnv {
            log: log.clone(),
            desk,
            freeze_fails: None,
            front: None,
            asked_from_menu: None,
        };
        let engine = Engine::new(env, Box::new(FakeOutput(log.clone())));
        Self { log, engine }
    }

    fn capture_number(&self) -> u64 {
        *self.log.borrow().captures.last().expect("a capture")
    }

    fn send(&mut self, event: Event) {
        let capture = self.capture_number();
        self.engine.event(capture, event);
    }

    fn input(&mut self, input: Input) {
        self.send(Event::Input(input));
    }

    fn key(&mut self, key: Key) {
        self.input(Input::Key {
            key,
            shift: false,
            control: false,
        });
    }

    fn drag(&mut self, from: Point, to: Point) {
        self.input(Input::Pressed {
            at: from,
            clicks: 1,
            control: false,
        });
        self.input(Input::Moved { at: to });
        self.input(Input::Released {
            at: to,
            control: false,
        });
    }

    fn all_gone(&self) -> bool {
        let log = self.log.borrow();
        !self.engine.busy() && log.overlays == 0 && log.windows == 0
    }

    fn lines(&self) -> Vec<String> {
        self.log.borrow().lines.clone()
    }
}

#[test]
fn a_keyboard_capture_ends_with_the_overlay_gone_before_the_output() {
    let mut rig = Rig::new();
    rig.engine.capture();
    assert!(rig.engine.busy());
    assert!(rig.log.borrow().chrome.strip.is_some());
    rig.key(Key::Enter);
    rig.key(Key::Enter);
    assert!(rig.all_gone());
    assert_eq!(rig.log.borrow().finished, [(800, 600, Finish::Copy)]);
    assert_eq!(rig.lines(), ["overlay gone", "windows gone", "output"]);
}

#[test]
fn every_esc_path_leaves_nothing() {
    for path in [
        &[Key::Escape][..],
        &[Key::Enter, Key::Escape, Key::Escape],
        &[Key::Char('D'), Key::Escape, Key::Escape],
        &[
            Key::Enter,
            Key::Char('A'),
            Key::Escape,
            Key::Escape,
            Key::Escape,
            Key::Escape,
        ],
    ] {
        let mut rig = Rig::new();
        rig.engine.capture();
        for &key in path {
            assert!(rig.engine.busy(), "{path:?} ended early");
            rig.key(key);
        }
        assert!(rig.all_gone(), "{path:?}");
        assert!(rig.log.borrow().finished.is_empty());
    }
}

#[test]
fn every_way_the_overlay_closes_takes_the_chrome_along() {
    for (reason, said) in [
        (CloseReason::Escape, None),
        (CloseReason::Asked, None),
        (CloseReason::FocusLost, None),
        (CloseReason::Locked, None),
        (
            CloseReason::Blocked,
            Some("Close the menu or switch to another window, then capture again."),
        ),
        (
            CloseReason::Failed,
            Some("Couldn\u{2019}t start screen capture."),
        ),
        (
            CloseReason::DisplayChanged,
            Some("Display changed. Capture again."),
        ),
    ] {
        let mut rig = Rig::new();
        rig.engine.capture();
        rig.send(Event::Gone(reason));
        assert!(rig.all_gone(), "{reason:?}");
        let extra = rig.lines().split_off(2);
        assert_eq!(
            extra,
            said.map(str::to_owned).into_iter().collect::<Vec<_>>()
        );
    }
}

#[test]
fn a_display_change_during_the_selection_ends_it_and_says_so_once() {
    let mut rig = Rig::new();
    rig.engine.capture();
    rig.drag(at(100, 100), at(200, 200));
    let capture = rig.capture_number();
    rig.engine.display_changed();
    assert!(rig.all_gone());
    // what the overlay reports afterwards belongs to no capture
    rig.engine
        .event(capture, Event::Gone(CloseReason::DisplayChanged));
    rig.engine.display_changed();
    let said = rig.lines();
    assert_eq!(
        said.last().map(String::as_str),
        Some("Display changed. Capture again.")
    );
    assert_eq!(said.len(), 3);
}

#[test]
fn the_tool_going_off_takes_the_overlay_away() {
    let mut rig = Rig::new();
    rig.engine.capture();
    rig.drag(at(100, 100), at(200, 200));
    rig.key(Key::Char('A'));
    rig.drag(at(110, 110), at(150, 150));
    rig.engine.end();
    assert!(rig.all_gone());
    assert!(rig.log.borrow().finished.is_empty());
}

#[test]
fn dropping_the_engine_takes_the_overlay_away() {
    let mut rig = Rig::new();
    rig.engine.capture();
    let log = rig.log.clone();
    drop(rig);
    assert_eq!((log.borrow().overlays, log.borrow().windows), (0, 0));
}

#[test]
fn a_panic_while_an_event_is_handled_takes_the_overlay_away() {
    let mut rig = Rig::on(FakeDesk {
        panic_on_window: true,
        ..FakeDesk::default()
    });
    rig.engine.capture();
    rig.key(Key::Char('2'));
    let fault = catch_unwind(AssertUnwindSafe(|| {
        rig.drag(at(120, 130), at(120, 130));
    }));
    assert!(fault.is_err());
    assert!(rig.all_gone());
}

#[test]
fn the_shortcut_cancels_a_capture_that_is_up() {
    let mut rig = Rig::new();
    rig.engine.capture();
    rig.engine.capture();
    assert!(rig.all_gone());
    rig.engine.capture();
    rig.engine.open_card();
    assert!(rig.engine.busy());
    rig.engine.capture_last_region();
    assert!(rig.all_gone());
    assert!(!rig.lines().contains(&"open card".to_owned()));
    rig.engine.open_card();
    assert_eq!(rig.lines().last().map(String::as_str), Some("open card"));
}

#[test]
fn the_last_region_is_taken_again_without_the_overlay() {
    let mut rig = Rig::new();
    rig.engine.capture_last_region();
    assert!(rig.engine.busy(), "nothing to repeat: the overlay");
    rig.drag(at(10, 20), at(49, 59));
    rig.key(Key::Enter);
    rig.engine.capture_last_region();
    assert!(rig.all_gone());
    let done = rig.log.borrow().finished.clone();
    assert_eq!(done, [(40, 40, Finish::Copy), (40, 40, Finish::Copy)]);
}

#[test]
fn a_delay_closes_counts_down_and_freezes_again() {
    let mut rig = Rig::new();
    rig.engine.capture();
    rig.key(Key::Char('D'));
    rig.key(Key::Char('3'));
    assert_eq!(rig.log.borrow().overlays, 0);
    assert_eq!(rig.log.borrow().countdown, Some(3));
    rig.send(Event::Tick);
    assert_eq!(rig.log.borrow().countdown, Some(2));
    rig.send(Event::Tick);
    rig.send(Event::Tick);
    assert_eq!(rig.log.borrow().overlays, 1);
    assert!(rig.log.borrow().countdown.is_none());
    rig.engine.end();
    assert!(rig.all_gone());
}

#[test]
fn a_countdown_is_cancelled_by_the_shortcut_and_by_a_click() {
    for by_click in [false, true] {
        let mut rig = Rig::new();
        rig.engine.capture();
        rig.input(Input::Do(Action::Delay(5)));
        let capture = rig.capture_number();
        if by_click {
            rig.input(Input::Do(Action::Close));
        } else {
            rig.engine.capture();
        }
        assert!(rig.all_gone());
        rig.engine.event(capture, Event::Tick);
        assert!(rig.all_gone());
    }
}

#[test]
fn a_screen_that_cannot_be_read_is_said_and_nothing_appears() {
    let mut rig = Rig::new();
    rig.engine.env.freeze_fails = Some(Failure::Screen);
    rig.engine.capture();
    assert!(!rig.engine.busy());
    assert_eq!(rig.log.borrow().overlays, 0);
    assert!(rig.lines()[0].starts_with("Couldn\u{2019}t capture the screen."));
}

#[test]
fn a_composition_is_committed_before_the_command_runs() {
    let mut rig = Rig::new();
    rig.engine.capture();
    rig.drag(at(100, 100), at(399, 299));
    rig.key(Key::Char('A'));
    rig.key(Key::Char('T'));
    rig.drag(at(150, 150), at(150, 150));
    rig.log.borrow_mut().composing = true;
    rig.input(Input::Do(Action::Copy));
    assert!(rig.engine.busy(), "waits for the composed text");
    rig.input(Input::Text("Vi\u{1ec7}t".to_owned()));
    let (capture, event) = rig.log.borrow_mut().later.remove(0);
    rig.engine.event(capture, event);
    assert!(rig.all_gone());
    assert_eq!(rig.log.borrow().finished.len(), 1);
}

#[test]
fn esc_on_the_overlay_is_answered_with_the_view() {
    let mut rig = Rig::new();
    rig.engine.capture();
    rig.key(Key::Enter);
    rig.log.borrow_mut().view = View::default();
    rig.send(Event::Answer);
    assert!(matches!(rig.log.borrow().view.escape, Escape::Reported));
    assert_eq!(
        rig.log.borrow().view.selection.map(|s| s.rect),
        Some(rect(0, 0, 800, 600))
    );
}

/// Records every request a module makes of the app.
#[derive(Default)]
struct Host {
    events: RefCell<Vec<&'static str>>,
    opened_settings: RefCell<Vec<ModuleId>>,
}

impl AppHost for Host {
    fn show_notice(&self, _: ModuleId, _: Notice) {
        self.events.borrow_mut().push("notice");
    }
    fn refresh_status(&self) {}
    fn open_settings(&self, page: ModuleId) {
        self.events.borrow_mut().push("settings window");
        self.opened_settings.borrow_mut().push(page);
    }
    fn edit_settings(&self, _: SettingsEdit) {
        self.events.borrow_mut().push("edit");
    }
    fn report_failure(&self, _: ModuleId) {
        self.events.borrow_mut().push("failure");
    }
    fn appearance(&self) -> Appearance {
        Appearance {
            dark: false,
            accent: Rgb(0, 95, 184),
            high_contrast: None,
        }
    }
    fn play_sounds(&self) -> bool {
        false
    }
}

fn context(host: &Rc<Host>) -> ModuleContext {
    let environment = Environment {
        data_dir: Some("unused".into()),
        ..Environment::default()
    };
    let paths = Rc::new(AppPaths::resolve(&environment).expect("paths"));
    ModuleContext::new(ModuleId::ScreenCapture, host.clone(), paths)
}

#[test]
fn it_starts_and_stops_and_an_unknown_action_does_nothing() {
    let host = Rc::new(Host::default());
    let mut settings = Settings::default();
    let mut module = ScreenCaptureModule::new(|_| Vec::new());
    module.start(context(&host), &settings).expect("starts");
    settings.screen_capture.auto_save = true;
    module.settings_changed(&settings);
    module.on_action("unknown");
    module.on_action(STOP_RECORDING);
    module.on_action(OPEN_CARD);
    module.on_system_event(SystemEvent::DisplayChanged);
    module.stop();
    module.on_action(CAPTURE);
    module.settings_changed(&settings);
    assert!(
        host.events.borrow().is_empty(),
        "{:?}",
        host.events.borrow()
    );
    assert!(module.tray_items().is_empty(), "nothing runs");
}

#[test]
fn the_captures_button_and_key_cancel_first_and_then_open_the_window() {
    for input in [Some(Action::Library), None] {
        let mut rig = Rig::new();
        rig.engine.capture();
        match input {
            Some(action) => rig.input(Input::Do(action)),
            None => rig.key(Key::Char('G')),
        }
        assert!(rig.all_gone(), "overlay and chrome gone");
        assert!(rig.log.borrow().finished.is_empty(), "nothing captured");
        assert_eq!(rig.lines(), ["overlay gone", "windows gone", "library"]);
    }
}

#[test]
fn the_captures_action_opens_the_window_at_once_when_no_capture_is_up() {
    let mut rig = Rig::new();
    rig.engine.library();
    assert_eq!(rig.lines(), ["output library"]);
}

#[test]
fn clicking_settings_on_capture_bar_cancels_first_and_opens_settings() {
    let mut rig = Rig::new();
    rig.engine.capture();
    let strip = rig.log.borrow().chrome.strip.expect("strip shown");
    assert!(strip.show_settings);

    rig.input(Input::Do(Action::OpenSettings));
    assert!(rig.all_gone(), "overlay and chrome gone");
    assert!(rig.log.borrow().finished.is_empty(), "nothing captured");
    assert_eq!(
        rig.lines(),
        ["overlay gone", "windows gone", "open settings"]
    );
}

#[test]
fn capture_bar_hides_settings_button_while_a_recording_runs() {
    let mut rig = Rig::new();
    rig.engine.record();
    rig.drag(at(100, 100), at(300, 300));
    rig.input(Input::Do(Action::RecordStart));
    assert!(rig.engine.recording.is_some(), "recording started");

    rig.engine.capture();
    let strip = rig.log.borrow().chrome.strip.expect("strip shown");
    assert!(!strip.show_settings, "no settings button while recording");

    rig.input(Input::Do(Action::OpenSettings));
    assert!(rig.engine.busy(), "open-settings ignored while recording");
    assert!(!rig.lines().contains(&"open settings".to_owned()));
    rig.engine.end();
    rig.engine.finish_recording();
}

#[test]
fn live_env_open_settings_requests_screen_capture_page() {
    use super::engine::Env;

    i_slint_backend_testing::init_no_event_loop();
    let host = Rc::new(Host::default());
    let ctx = context(&host);
    let temp = ctx.paths().capture_temp_dir();
    let mut live = Live {
        context: ctx,
        ledger: Ledger::new(temp.with_file_name("recordings-unfinished.txt")),
        scraps: record::scraps(&temp),
        run: 1,
        post: deliver,
    };
    live.open_settings();
    assert!(
        host.opened_settings.borrow().is_empty(),
        "deferred until closed windows leave the screen"
    );
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1));
    assert_eq!(
        host.opened_settings.borrow().as_slice(),
        [ModuleId::ScreenCapture]
    );
}

fn planner() -> crate::flow::WindowInfo {
    FakeDesk::default().windows[0].clone()
}

#[test]
fn the_window_in_front_is_copied_at_once_without_the_overlay() {
    let mut rig = Rig::new();
    rig.engine.env.front = Some(planner());
    rig.engine.capture_window(false);
    assert_eq!(rig.log.borrow().overlays, 0);
    assert!(rig.log.borrow().captures.is_empty());
    assert_eq!(rig.log.borrow().finished, [(300, 200, Finish::Copy)]);
    assert_eq!(rig.engine.env.asked_from_menu, Some(false));
    rig.engine.capture_window(true);
    assert_eq!(rig.engine.env.asked_from_menu, Some(true));
}

#[test]
fn a_protected_or_missing_window_is_said() {
    let mut rig = Rig::new();
    rig.engine.capture_window(false);
    rig.engine.env.front = Some(FakeDesk::default().windows[1].clone());
    rig.engine.capture_window(false);
    assert_eq!(rig.log.borrow().finished.len(), 1);
    rig.engine.env.front = Some(crate::flow::WindowInfo {
        id: 4_040,
        ..planner()
    });
    rig.engine.capture_window(false);
    assert_eq!(rig.log.borrow().finished.len(), 1, "a window that has gone");
    let lines = rig.lines().join("\n");
    for text in [
        "Click a window first",
        "blocks capture",
        "That window has closed.",
    ] {
        assert!(lines.contains(text), "{text}: {lines}");
    }
}

#[test]
fn an_open_capture_is_left_alone() {
    let mut rig = Rig::new();
    rig.engine.env.front = Some(planner());
    rig.engine.capture();
    rig.engine.capture_window(false);
    assert!(rig.engine.busy());
    assert!(rig.log.borrow().finished.is_empty());
}

#[test]
fn capture_last_region_keeps_unticked_monitors_masked() {
    let a = rect(-60, -40, 60, 40);
    let b = rect(0, -40, 60, 40);
    let c = rect(0, 0, 60, 40);
    let sentinel = [0x11u8, 0xEE, 0x33, 0xFF];
    let desk = FakeDesk {
        monitors: vec![
            crate::flow::Monitor {
                bounds: a,
                work: a,
                dpi: 96,
            },
            crate::flow::Monitor {
                bounds: b,
                work: b,
                dpi: 96,
            },
            crate::flow::Monitor {
                bounds: c,
                work: c,
                dpi: 120,
            },
        ],
        windows: Vec::new(),
        monitor_colors: vec![
            (a, [40, 80, 180, 255]),
            (b, sentinel),
            (c, [180, 80, 40, 255]),
        ],
        ..FakeDesk::default()
    };
    let mut rig = Rig::on(desk);
    rig.engine.capture();
    rig.input(Input::Do(Action::Screen));
    rig.input(Input::Do(Action::ToggleScreen(0)));
    rig.input(Input::Do(Action::ToggleScreen(2)));
    rig.input(Input::Do(Action::TakeTickedScreens));
    rig.key(Key::Enter);
    assert_eq!(rig.log.borrow().finished.len(), 1);
    let first = rig.log.borrow().last_shot.clone().expect("first shot");
    assert!(!first.bgra().as_chunks::<4>().0.contains(&sentinel));

    // Re-capturing last region without the overlay must still mask out unticked monitor B.
    rig.engine.capture_last_region();
    assert_eq!(rig.log.borrow().finished.len(), 2);
    let second = rig.log.borrow().last_shot.clone().expect("second shot");
    assert_eq!((second.width(), second.height()), (120, 80));
    assert!(!second.bgra().as_chunks::<4>().0.contains(&sentinel));
    for y in 0..40u32 {
        for x in 60..120u32 {
            let off = ((y * 120 + x) * 4) as usize;
            assert_eq!(&second.bgra()[off..off + 4], &[0, 0, 0, 0]);
        }
    }
}
