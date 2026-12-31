//! The page, headless, driven by accessible id.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{ElementHandle, ElementQuery};
use slint::{ModelRc, VecModel};

use super::*;

fn find(window: &MainWindow, id: &str) -> Option<ElementHandle> {
    let wanted = id.to_owned();
    ElementQuery::from_root(window)
        .match_predicate(move |e| e.accessible_id().is_some_and(|i| i == wanted.as_str()))
        .find_first()
}

fn get(window: &MainWindow, id: &str) -> ElementHandle {
    find(window, id).unwrap_or_else(|| panic!("no element with accessible-id {id}"))
}

fn press(window: &MainWindow, id: &str) {
    get(window, id).invoke_accessible_default_action();
}

/// Types into a field and presses Enter.
fn enter(window: &MainWindow, id: &str, text: &str, accept: impl Fn(SharedString)) {
    get(window, id).set_accessible_value(text);
    accept(text.into());
}

struct Page {
    window: MainWindow,
    chosen: Rc<RefCell<Vec<Mode>>>,
    /// Durations stored without starting.
    kept: Rc<RefCell<Vec<u16>>>,
    settings: Rc<RefCell<Awake>>,
}

fn view(mode: Mode) -> awake::View {
    awake::View {
        mode,
        line: "Keeping awake".to_owned(),
        counting: false,
    }
}

impl Page {
    fn open() -> Self {
        i_slint_backend_testing::init_no_event_loop();
        let window = MainWindow::new().expect("window");
        let mut tools: Vec<crate::ui::ToolState> = vec![Default::default(); 6];
        tools[5].on = true;
        window
            .global::<crate::ui::AppState>()
            .set_tools(ModelRc::new(VecModel::from(tools)));
        window.show().expect("show");
        window
            .window()
            .set_size(slint::LogicalSize::new(960.0, 2000.0));
        window.set_page(6);
        let chosen = Rc::<RefCell<Vec<Mode>>>::default();
        let settings = Rc::new(RefCell::new(Awake::default()));
        let kept = Rc::<RefCell<Vec<u16>>>::default();
        let (log, stored) = (chosen.clone(), settings.clone());
        let (keep, saved) = (kept.clone(), settings.clone());
        connect(
            &window,
            move || Some(stored.borrow().clone()),
            move |minutes| {
                keep.borrow_mut().push(minutes);
                saved.borrow_mut().duration_minutes = minutes;
            },
            move |mode| log.borrow_mut().push(mode),
        );
        let page = Self {
            window,
            chosen,
            kept,
            settings,
        };
        page.show(Mode::Off);
        page
    }

    fn show(&self, mode: Mode) {
        show(&self.window, &self.settings.borrow(), &view(mode));
    }

    fn take(&self) -> Vec<Mode> {
        self.chosen.take()
    }

    fn state(&self) -> AwakeState<'_> {
        self.window.global::<AwakeState>()
    }
}

fn until(hour: u8, minute: u8) -> Mode {
    Mode::Until {
        time: TimeOfDay::new(hour, minute).expect("time"),
    }
}

#[test]
fn the_modes_and_presets_start_what_they_say() {
    let page = Page::open();
    let window = &page.window;
    press(window, "awake-mode-off");
    assert!(page.take().is_empty(), "already off");
    press(window, "awake-mode-indefinite");
    press(window, "awake-mode-duration");
    press(window, "awake-mode-until");
    assert_eq!(
        page.take(),
        [Mode::Indefinite, Mode::For { minutes: 60 }, until(18, 0)]
    );
    page.show(Mode::For { minutes: 60 });
    press(window, "duration-30");
    assert_eq!(page.take(), [Mode::For { minutes: 30 }]);
    page.show(Mode::Indefinite);
    assert_eq!(
        get(window, "awake-mode-indefinite").accessible_checked(),
        Some(true)
    );
    press(window, "awake-mode-indefinite");
    assert!(page.take().is_empty(), "no restart of the chosen mode");
    press(window, "stop-now");
    assert_eq!(page.take(), [Mode::Off]);
    get(window, "awake-status");
}

#[test]
fn a_custom_duration_is_checked_before_it_starts() {
    let page = Page::open();
    let window = &page.window;
    assert!(find(window, "custom-duration").is_none());
    press(window, "duration-custom");
    assert!(page.take().is_empty(), "Custom only shows the field");
    let state = page.state();
    for bad in ["0", "1441", "soon", ""] {
        enter(window, "custom-duration", bad, |text| {
            state.invoke_accept_custom(text)
        });
        assert_eq!(state.get_custom_error(), BAD_DURATION, "{bad}");
    }
    assert!(page.take().is_empty());
    enter(window, "custom-duration", " 45 ", |text| {
        state.invoke_accept_custom(text)
    });
    assert_eq!(state.get_custom_error(), "");
    assert_eq!(page.take(), [Mode::For { minutes: 45 }]);
}

#[test]
fn a_time_is_checked_before_it_starts() {
    let page = Page::open();
    let state = page.state();
    for bad in ["24:00", "7", "12:60", "noon"] {
        enter(&page.window, "until-time", bad, |text| {
            state.invoke_accept_time(text)
        });
        assert_eq!(state.get_time_error(), BAD_TIME, "{bad}");
    }
    assert!(page.take().is_empty());
    press(&page.window, "awake-mode-until");
    assert!(
        page.take().is_empty(),
        "the radio takes what the field shows"
    );
    enter(&page.window, "until-time", "7:05", |text| {
        state.invoke_accept_time(text)
    });
    assert_eq!(state.get_time_error(), "");
    assert_eq!(page.take(), [until(7, 5)]);
}

#[test]
fn a_refresh_keeps_what_is_being_typed() {
    let page = Page::open();
    press(&page.window, "duration-custom");
    get(&page.window, "custom-duration").set_accessible_value("4");
    get(&page.window, "until-time").set_accessible_value("2");
    page.show(Mode::Indefinite);
    assert_eq!(page.state().get_custom_draft(), "4");
    assert_eq!(page.state().get_time_draft(), "2");
    // a new stored value, as from the tray, replaces it
    page.settings.borrow_mut().duration_minutes = 30;
    page.show(Mode::For { minutes: 30 });
    assert_eq!(page.state().get_custom_draft(), "30");
    assert_eq!(page.state().get_preset(), 0);
    assert_eq!(page.state().get_time_draft(), "2");
}

#[test]
fn the_preset_follows_the_stored_duration() {
    assert_eq!(preset(60, false), 1);
    assert_eq!(preset(45, false), CUSTOM);
    assert_eq!(preset(60, true), CUSTOM);
}

#[test]
fn a_preset_value_entered_in_custom_keeps_the_field() {
    let page = Page::open();
    let window = &page.window;
    press(window, "duration-custom");
    let state = page.state();
    enter(window, "custom-duration", "30", |text| {
        state.invoke_accept_custom(text)
    });
    assert_eq!(page.take(), [Mode::For { minutes: 30 }]);
    // what the module's `remember` and the redraw that follows do
    page.settings.borrow_mut().duration_minutes = 30;
    page.show(Mode::For { minutes: 30 });
    assert!(find(window, "custom-duration").is_some(), "field vanished");
    // a duration from elsewhere, such as the tray, moves the tabs
    page.settings.borrow_mut().duration_minutes = 120;
    page.show(Mode::For { minutes: 120 });
    assert!(find(window, "custom-duration").is_none());
    assert_eq!(page.state().get_preset(), 2);
}

#[test]
fn a_duration_tab_starts_nothing_outside_the_duration_mode() {
    let page = Page::open();
    for mode in [Mode::Off, Mode::Indefinite, until(18, 0)] {
        page.show(mode);
        press(&page.window, "duration-30");
        press(&page.window, "duration-120");
        assert_eq!(page.take(), [], "{mode:?}");
        assert_eq!(page.kept.take(), [30, 120], "{mode:?}");
        page.settings.borrow_mut().duration_minutes = 60;
    }
}

#[test]
fn only_another_duration_restarts_a_running_one() {
    let page = Page::open();
    page.show(Mode::For { minutes: 60 });
    press(&page.window, "duration-60");
    assert_eq!(page.take(), [], "the chosen one");
    press(&page.window, "duration-30");
    assert_eq!(page.take(), [Mode::For { minutes: 30 }]);
}

#[test]
fn stop_now_stays_and_is_disabled_while_off() {
    let page = Page::open();
    let enabled = || get(&page.window, "stop-now").accessible_enabled();
    assert_eq!(enabled(), Some(false));
    page.show(Mode::Indefinite);
    assert_eq!(enabled(), Some(true));
}

#[test]
fn the_refresh_runs_only_where_a_line_changes() {
    let page = Page::open();
    let ticks = Rc::new(RefCell::new(0));
    let count = ticks.clone();
    page.state().on_tick(move || *count.borrow_mut() += 1);
    page.state().set_counting(true);
    let after = |at: i32, mode: i32| {
        page.window.set_page(at);
        page.state().set_mode(mode);
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(20));
        ticks.replace(0);
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1100));
        ticks.replace(0) > 0
    };
    assert!(after(6, 3), "the countdown on the page");
    window_resized(&page.window, 0, 0);
    assert!(!after(6, 3), "minimized");
    window_resized(&page.window, 960, 640);
    assert!(after(6, 3), "restored");
    assert!(after(0, 2), "the minutes left on the Overview");
    assert!(!after(0, 3), "the Overview shows only the end time");
    assert!(!after(2, 2), "another page");
}

/// Through the real key: the field itself has to pass Enter on.
#[test]
fn enter_in_a_field_starts_its_mode() {
    use slint::platform::{Key, PointerEventButton, WindowEvent};

    let page = Page::open();
    press(&page.window, "duration-custom");
    for (id, text) in [("custom-duration", "45"), ("until-time", "07:05")] {
        let field = get(&page.window, id);
        field.mock_single_click(PointerEventButton::Left);
        field.set_accessible_value(text);
        let text = SharedString::from(Key::Return);
        let window = page.window.window();
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window.dispatch_event(WindowEvent::KeyReleased { text });
    }
    assert_eq!(page.take(), [Mode::For { minutes: 45 }, until(7, 5)]);
}
