use std::time::Duration;

use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementQuery, mock_elapsed_time};
use slint::ComponentHandle;
use tt_core::color::loupe::{Pixels, SIDE};
use tt_core::paths::Environment;
use tt_core::settings::{AfterPick, ColorFormat};
use tt_core::{AppHost, AppPaths, Appearance, Notice, SettingsEdit};
use tt_win::screen_pick::{Cancel, Fail};
use tt_win::window_style::{Monitor, Point, Rect};

use super::*;
use crate::details::Command;
use crate::engine::{COPY_FAILED, DISPLAY_CHANGED, NO_CAPTURE, NO_PICKER, NOT_SAVED};
use crate::live::{REFUSE, take};

const BLUE: Rgb = Rgb(47, 111, 235);
const GREEN: Rgb = Rgb(31, 138, 76);

#[derive(Default)]
struct Host {
    notices: RefCell<Vec<String>>,
    opened_settings: RefCell<Vec<ModuleId>>,
    /// The next notice panics, as a fault of the app would.
    broken: Cell<bool>,
    failures: Cell<u32>,
}

impl Host {
    fn notices(&self) -> Vec<String> {
        self.notices.take()
    }
}

impl AppHost for Host {
    fn show_notice(&self, _: ModuleId, notice: Notice) {
        assert!(!self.broken.replace(false), "a broken notice");
        self.notices.borrow_mut().push(notice.text);
    }
    fn refresh_status(&self) {}
    fn open_settings(&self, page: ModuleId) {
        self.opened_settings.borrow_mut().push(page);
    }
    fn edit_settings(&self, _: SettingsEdit) {}
    fn report_failure(&self, _: ModuleId) {
        self.failures.set(self.failures.get() + 1);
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

struct Setup {
    module: ColorPickerModule,
    shared: Rc<Shared>,
    host: Rc<Host>,
    folder: tempfile::TempDir,
    settings: Settings,
}

impl Setup {
    fn new(history: Option<&str>) -> Self {
        i_slint_backend_testing::init_no_event_loop();
        take();
        let folder = tempfile::tempdir().expect("temporary folder");
        if let Some(text) = history {
            std::fs::write(folder.path().join("colors.toml"), text).expect("written");
        }
        let shared = Shared::load(folder.path().join("colors.toml"));
        Self {
            module: ColorPickerModule::new(shared.clone(), |_| Vec::new()),
            shared,
            host: Rc::default(),
            folder,
            settings: Settings::default(),
        }
    }

    fn started() -> Self {
        let mut setup = Self::new(None);
        setup.start();
        setup
    }

    fn start(&mut self) {
        let environment = Environment {
            data_dir: Some(self.folder.path().into()),
            ..Environment::default()
        };
        let paths = AppPaths::resolve(&environment).expect("resolves");
        let context = ModuleContext::new(ModuleId::ColorPicker, self.host.clone(), Rc::new(paths));
        self.module.start(context, &self.settings).expect("starts");
    }

    fn change(&mut self, edit: impl FnOnce(&mut Settings)) {
        edit(&mut self.settings);
        self.module.settings_changed(&self.settings);
    }

    fn file(&self) -> Option<String> {
        std::fs::read_to_string(self.folder.path().join("colors.toml")).ok()
    }

    /// Presses the hotkey and returns the number of the pick.
    fn pick(&mut self) -> u64 {
        self.module.on_action(PICK);
        let mut serial = 0;
        deliver(RUNS.get(), |engine| serial = engine.serial());
        serial
    }
}

fn send(serial: u64, event: PickEvent) {
    deliver(RUNS.get(), |engine| engine.event(serial, event));
}

fn picked(serial: u64, color: Rgb) {
    send(
        serial,
        PickEvent::Picked {
            at: Point { x: 10, y: 10 },
            color,
        },
    );
}

fn answer(code: &str, written: bool) {
    deliver(RUNS.get(), |engine| engine.copied(code, written));
}

fn moved(color: Rgb) -> PickEvent {
    let monitor = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    };
    PickEvent::Moved {
        at: Point { x: 100, y: 100 },
        monitor: Monitor {
            work: monitor,
            bounds: monitor,
            dpi: 96,
        },
        pixels: Pixels::new([Some(color); SIDE * SIDE]),
    }
}

fn loupe_code() -> Option<String> {
    let mut code = None;
    deliver(RUNS.get(), |engine| {
        code = engine
            .loupe()
            .map(|loupe| loupe.window().get_code().to_string());
    });
    code
}

fn has_details() -> bool {
    let mut open = false;
    deliver(RUNS.get(), |engine| open = engine.details().is_some());
    open
}

#[test]
fn a_pick_is_copied_stored_and_announced() {
    let mut setup = Setup::started();
    assert_eq!(setup.module.status(), "Ready");
    let serial = setup.pick();
    send(serial, PickEvent::Ready { overlay: 1 });
    send(serial, moved(BLUE));
    assert_eq!(loupe_code().as_deref(), Some("#2F6FEB"));
    picked(serial, BLUE);
    assert_eq!(loupe_code(), None);
    assert_eq!(take(), ["pick 1", "release 1", "copy #2F6FEB"]);
    assert!(setup.host.notices().is_empty(), "not before it is copied");
    answer("#2F6FEB", true);
    assert_eq!(setup.host.notices(), ["Copied #2F6FEB"]);
    assert_eq!(setup.module.status(), "Last color #2F6FEB");
    assert_eq!(setup.file().as_deref(), Some("colors = [\"#2F6FEB\"]\n"));
    assert!(!has_details());
}

#[test]
fn the_hotkey_while_picking_cancels_and_no_second_pick_starts() {
    let mut setup = Setup::started();
    let serial = setup.pick();
    send(serial, moved(BLUE));
    setup.module.on_action(PICK);
    assert_eq!(loupe_code(), None, "gone at once");
    send(serial, moved(BLUE));
    assert_eq!(loupe_code(), None, "a move already on its way");
    setup.shared.pick();
    assert_eq!(take(), ["pick 1", "cancel 1", "cancel 1"]);
    send(serial, PickEvent::Cancelled(Cancel::Asked));
    assert_eq!(take(), ["release 1"]);
    assert!(setup.host.notices().is_empty());
    assert_eq!(setup.file(), None);
    setup.pick();
    assert_eq!(take(), ["pick 2"]);
}

#[test]
fn every_way_a_pick_ends_has_its_message_and_leaves_no_magnifier() {
    let mut setup = Setup::started();
    let ends = [
        (PickEvent::Cancelled(Cancel::Asked), None),
        (PickEvent::Cancelled(Cancel::FocusLost), None),
        (PickEvent::Cancelled(Cancel::Locked), None),
        (
            PickEvent::Cancelled(Cancel::DisplayChanged),
            Some(DISPLAY_CHANGED),
        ),
        (PickEvent::Failed(Fail::Capture), Some(NO_CAPTURE)),
        (PickEvent::Failed(Fail::Overlay), Some(NO_PICKER)),
    ];
    for (event, message) in ends {
        let serial = setup.pick();
        send(serial, moved(BLUE));
        send(serial, event);
        assert_eq!(loupe_code(), None, "{event:?}");
        assert_eq!(setup.host.notices(), Vec::from_iter(message), "{event:?}");
    }
    assert_eq!(setup.file(), None);
    assert!(!take().iter().any(|line| line.starts_with("copy")));
}

#[test]
fn a_picker_that_cannot_start_says_so() {
    let mut setup = Setup::started();
    REFUSE.set(true);
    setup.pick();
    assert_eq!(setup.host.notices(), [NO_PICKER]);
    REFUSE.set(false);
    setup.pick();
    assert_eq!(take(), ["pick 1"]);
}

#[test]
fn events_of_an_older_pick_or_run_are_dropped() {
    let mut setup = Setup::started();
    let first = setup.pick();
    send(first, PickEvent::Cancelled(Cancel::Asked));
    let second = setup.pick();
    picked(first, BLUE);
    send(first, moved(BLUE));
    assert_eq!(loupe_code(), None);
    assert_eq!(setup.file(), None);
    let old_run = RUNS.get();
    setup.module.stop();
    setup.start();
    deliver(old_run, |engine| engine.copied("#000000", true));
    deliver(old_run, |engine| engine.event(second, moved(BLUE)));
    assert!(setup.host.notices().is_empty());
}

#[test]
fn stop_while_picking_releases_everything() {
    let mut setup = Setup::started();
    let serial = setup.pick();
    send(serial, moved(BLUE));
    setup.module.stop();
    assert_eq!(take(), ["pick 1", "release 1", "copier stopped"]);
    picked(serial, BLUE);
    setup.module.on_action(PICK);
    setup.shared.pick();
    setup.shared.clear();
    assert!(take().is_empty());
    assert_eq!(setup.file(), None);
}

#[test]
fn a_busy_clipboard_keeps_the_color() {
    let mut setup = Setup::started();
    let serial = setup.pick();
    picked(serial, BLUE);
    answer("#2F6FEB", false);
    assert_eq!(setup.host.notices(), [COPY_FAILED]);
    assert_eq!(setup.shared.recent(), [BLUE]);
}

#[test]
fn an_unreadable_history_is_left_alone_and_reported_once() {
    let mut setup = Setup::new(Some("colors = 5"));
    setup.start();
    assert!(setup.host.notices().is_empty());
    for color in [BLUE, GREEN] {
        let serial = setup.pick();
        picked(serial, color);
    }
    assert!(setup.host.notices().is_empty(), "after the copied notice");
    mock_elapsed_time(Duration::from_secs(4));
    assert_eq!(setup.host.notices(), [NOT_SAVED]);
    assert_eq!(setup.file().as_deref(), Some("colors = 5"));
    assert_eq!(setup.shared.recent(), [GREEN, BLUE]);
    setup.shared.remove(BLUE);
    assert!(setup.host.notices().is_empty());
}

#[test]
fn an_unwritable_history_is_reported_from_the_page_at_once() {
    let mut setup = Setup::new(Some("colors = [\"#2F6FEB\", \"#1F8A4C\"]"));
    setup.start();
    // a folder in the way of the sibling file
    std::fs::create_dir(setup.folder.path().join("colors.toml.tmp")).expect("made");
    setup.shared.remove(BLUE);
    setup.shared.clear();
    assert_eq!(setup.host.notices(), [NOT_SAVED]);
    assert!(setup.shared.recent().is_empty());
}

#[test]
fn recent_colors_survive_a_restart_and_follow_the_size() {
    let mut setup = Setup::started();
    for color in [BLUE, GREEN, BLUE] {
        let serial = setup.pick();
        picked(serial, color);
    }
    assert_eq!(setup.shared.recent(), [BLUE, GREEN]);
    setup.module.stop();
    assert_eq!(setup.shared.recent(), [BLUE, GREEN], "shown while off");
    let shared = Shared::load(setup.folder.path().join("colors.toml"));
    assert_eq!(shared.recent(), [BLUE, GREEN]);
    setup.start();
    setup.change(|settings| settings.color_picker.history_size = 1);
    assert_eq!(setup.shared.recent(), [BLUE]);
    assert_eq!(setup.file().as_deref(), Some("colors = [\"#2F6FEB\"]\n"));
    setup.change(|settings| settings.color_picker.history_size = 0);
    let serial = setup.pick();
    picked(serial, GREEN);
    assert!(setup.shared.recent().is_empty());
    assert_eq!(setup.file().as_deref(), Some("colors = []\n"));
}

#[test]
fn the_default_format_is_used_everywhere() {
    let mut setup = Setup::started();
    let serial = setup.pick();
    send(serial, moved(BLUE));
    setup.change(|settings| settings.color_picker.format = ColorFormat::Rgb);
    assert_eq!(loupe_code().as_deref(), Some("rgb(47, 111, 235)"));
    picked(serial, BLUE);
    assert_eq!(setup.module.status(), "Last color rgb(47, 111, 235)");
    take();
    setup.shared.copy(GREEN);
    assert_eq!(take(), ["copy rgb(31, 138, 76)"]);
}

#[test]
fn the_wheel_zooms_within_the_steps_and_starts_at_nine_again() {
    let mut setup = Setup::started();
    let cells = || {
        let mut cells = None;
        deliver(RUNS.get(), |engine| cells = engine.cells());
        cells
    };
    let serial = setup.pick();
    send(serial, moved(BLUE));
    assert_eq!(cells(), Some(9));
    send(serial, PickEvent::Zoom(1));
    assert_eq!(cells(), Some(7));
    send(serial, PickEvent::Zoom(-10));
    assert_eq!(cells(), Some(15));
    send(serial, PickEvent::Cancelled(Cancel::Asked));
    setup.pick();
    assert_eq!(cells(), Some(9));
}

#[test]
fn details_open_after_a_pick_copy_each_format_and_close() {
    let mut setup = Setup::started();
    setup.change(|settings| settings.color_picker.after_pick = AfterPick::Details);
    let serial = setup.pick();
    picked(serial, BLUE);
    assert!(has_details());
    assert_eq!(take(), ["pick 1", "release 1", "copy #2F6FEB"]);
    for (id, code) in [
        ("copy-hex", "#2F6FEB"),
        ("copy-rgb", "rgb(47, 111, 235)"),
        ("copy-hsl", "hsl(220, 82%, 55%)"),
        ("copy-oklch", "oklch(57.3% 0.199 261.8)"),
    ] {
        press(id);
        assert_eq!(take(), [format!("copy {code}")]);
    }
    let mut window = None;
    deliver(RUNS.get(), |engine| {
        window = engine.details().map(|d| d.window().clone_strong());
    });
    window.expect("open").invoke_dismiss();
    mock_elapsed_time(Duration::from_millis(1));
    assert!(!has_details());
}

fn press(id: &str) {
    let mut window = None;
    deliver(RUNS.get(), |engine| {
        window = engine.details().map(|d| d.window().clone_strong());
    });
    let window = window.expect("details are open");
    ElementHandle::find_by_accessible_label(&window, &label_of(id))
        .next()
        .expect("the button")
        .invoke_accessible_default_action();
    mock_elapsed_time(Duration::from_millis(1));
}

fn label_of(id: &str) -> String {
    format!("Copy {}", id.trim_start_matches("copy-").to_uppercase())
}

#[test]
fn a_new_pick_closes_the_details() {
    let mut setup = Setup::started();
    setup.change(|settings| settings.color_picker.after_pick = AfterPick::Details);
    let serial = setup.pick();
    picked(serial, BLUE);
    setup.pick();
    assert!(!has_details());
}

#[test]
fn clicking_settings_in_details_opens_color_picker_settings_and_keeps_window_open() {
    let mut setup = Setup::started();
    setup.change(|settings| settings.color_picker.after_pick = AfterPick::Details);
    let serial = setup.pick();
    picked(serial, BLUE);
    take();

    let mut window = None;
    deliver(RUNS.get(), |engine| {
        window = engine.details().map(|d| d.window().clone_strong());
    });
    let window = window.expect("details are open");
    let button = ElementQuery::from_root(&window)
        .match_predicate(|e| e.accessible_id().as_deref() == Some("details-app-settings"))
        .find_first()
        .expect("settings button");
    assert_eq!(button.accessible_role(), Some(AccessibleRole::Button));
    assert_eq!(
        button.accessible_label().as_deref(),
        Some("Color Picker settings")
    );
    button.invoke_accessible_default_action();
    mock_elapsed_time(Duration::from_millis(1));

    assert_eq!(
        setup.host.opened_settings.borrow().as_slice(),
        [ModuleId::ColorPicker]
    );
    assert!(has_details(), "details window stays open");
    assert_eq!(window.get_hex(), "#2F6FEB", "keeps its content");
    assert!(take().is_empty(), "nothing copied");
}

#[test]
fn only_the_newest_move_waits() {
    let latest = Latest::default();
    assert!(latest.put(moved(BLUE)), "wakes the UI thread");
    assert!(!latest.put(moved(GREEN)), "already woken");
    let Some(PickEvent::Moved { pixels, .. }) = latest.take() else {
        panic!("a move waits");
    };
    assert_eq!(pixels.center(), Some(GREEN));
    assert!(latest.take().is_none());
}

#[test]
fn a_waiting_save_warning_is_held_while_the_next_pick_runs() {
    let mut setup = Setup::new(Some("colors = 5"));
    setup.start();
    let first = setup.pick();
    picked(first, BLUE);
    let second = setup.pick();
    mock_elapsed_time(Duration::from_secs(10));
    assert!(
        setup.host.notices().is_empty(),
        "not over the frozen screen"
    );
    send(second, PickEvent::Cancelled(Cancel::Asked));
    mock_elapsed_time(Duration::from_secs(4));
    assert_eq!(setup.host.notices(), [NOT_SAVED]);
}

#[test]
fn a_panic_under_the_delayed_warning_is_reported_not_thrown() {
    let mut setup = Setup::new(Some("colors = 5"));
    setup.start();
    let serial = setup.pick();
    picked(serial, BLUE);
    setup.host.broken.set(true);
    mock_elapsed_time(Duration::from_secs(4));
    assert_eq!(setup.host.failures.get(), 1);
}

#[test]
fn debug_of_a_details_command_shows_no_code() {
    let text = format!("{:?}", Command::Copy("#2F6FEB".to_owned()));
    assert!(!text.contains("2F6FEB"), "{text}");
}
