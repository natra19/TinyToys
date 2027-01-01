use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use i_slint_backend_testing::{ElementHandle, ElementQuery, mock_elapsed_time};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, SharedString};
use tt_core::{
    AppHost, AppPaths, Appearance, Environment, Module, ModuleContext, ModuleId, Notice, Rgb,
    Settings, SettingsEdit, SystemEvent,
};

use super::*;
use crate::ui::{ConverterWindow, TimeData, UnitsData};
use crate::window::fake::Fake;

#[derive(Default)]
pub(crate) struct Host {
    pub(crate) settings: RefCell<Settings>,
    pub(crate) notices: RefCell<Vec<String>>,
    /// The settings pages asked of the app.
    pub(crate) pages: RefCell<Vec<ModuleId>>,
    pub(crate) failures: Cell<u32>,
    pub(crate) dark: Cell<bool>,
    pub(crate) contrast: Cell<bool>,
}

impl AppHost for Host {
    fn show_notice(&self, _: ModuleId, notice: Notice) {
        self.notices.borrow_mut().push(notice.text);
    }

    fn refresh_status(&self) {}

    fn open_settings(&self, page: ModuleId) {
        self.pages.borrow_mut().push(page);
    }

    fn edit_settings(&self, edit: SettingsEdit) {
        edit(&mut self.settings.borrow_mut());
    }

    fn report_failure(&self, _: ModuleId) {
        self.failures.set(self.failures.get() + 1);
    }

    fn appearance(&self) -> Appearance {
        Appearance {
            dark: self.dark.get(),
            accent: Rgb(0, 95, 184),
            high_contrast: self.contrast.get().then_some(tt_core::HighContrast {
                background: Rgb(0, 0, 0),
                text: Rgb(255, 255, 255),
                highlight: Rgb(26, 235, 255),
                highlight_text: Rgb(38, 59, 80),
                disabled: Rgb(63, 242, 63),
            }),
        }
    }

    fn play_sounds(&self) -> bool {
        false
    }
}

pub(crate) struct Setup {
    pub(crate) module: ConverterModule,
    pub(crate) shared: Rc<Shared>,
    pub(crate) desktop: Rc<Fake>,
    pub(crate) host: Rc<Host>,
    _folder: tempfile::TempDir,
}

impl Setup {
    /// A started module; the Slint platform must be set already.
    pub(crate) fn started(edit: impl FnOnce(&mut Settings, &Fake)) -> Self {
        let folder = tempfile::tempdir().expect("temporary folder");
        let environment = Environment {
            data_dir: Some(folder.path().into()),
            ..Environment::default()
        };
        let paths = AppPaths::resolve(&environment).expect("resolves");
        let shared = Rc::new(Shared::default());
        let desktop = Rc::new(Fake::default());
        let host = Rc::new(Host::default());
        let mut module = ConverterModule::with_desktop(shared.clone(), desktop.clone());
        edit(&mut host.settings.borrow_mut(), &desktop);
        let context = ModuleContext::new(ModuleId::Converter, host.clone(), Rc::new(paths));
        let settings = host.settings.borrow().clone();
        module.start(context, &settings).expect("starts");
        Self {
            module,
            shared,
            desktop,
            host,
            _folder: folder,
        }
    }

    /// A started module with its window open, on the testing backend.
    pub(crate) fn opened(edit: impl FnOnce(&mut Settings, &Fake)) -> Self {
        i_slint_backend_testing::init_no_event_loop();
        let mut setup = Self::started(edit);
        setup.module.on_action(SHOW);
        settle();
        setup
    }

    pub(crate) fn is_open(&self) -> bool {
        let running = self.shared.running.borrow();
        running
            .as_ref()
            .is_some_and(|r| r.window.borrow().is_some())
    }

    pub(crate) fn window<T>(&self, read: impl FnOnce(&Converter) -> T) -> T {
        let running = self.shared.running.borrow().clone().expect("started");
        let window = running.window.borrow();
        read(window.as_ref().expect("a window"))
    }

    pub(crate) fn ui(&self) -> ConverterWindow {
        self.window(|w| w.ui().clone_strong())
    }

    pub(crate) fn find(&self, id: &str) -> Option<ElementHandle> {
        let wanted = id.to_owned();
        ElementQuery::from_root(&self.ui())
            .match_descendants()
            .match_predicate(move |e| e.accessible_id().is_some_and(|i| i == wanted.as_str()))
            .find_first()
    }

    pub(crate) fn element(&self, id: &str) -> ElementHandle {
        self.find(id).unwrap_or_else(|| panic!("no element {id}"))
    }

    pub(crate) fn type_into(&self, id: &str, text: &str) {
        self.element(id).set_accessible_value(text);
        settle();
    }

    pub(crate) fn click(&self, id: &str) {
        self.element(id).invoke_accessible_default_action();
        settle();
    }

    /// Makes the elements of a newly shown tab, as drawing a frame does; they take the
    /// keyboard when they are made.
    pub(crate) fn frame(&self) {
        let _ = self.find("no-such-element");
        settle();
    }

    pub(crate) fn press(&self, text: impl Into<SharedString>) {
        self.frame();
        let text = text.into();
        let ui = self.ui();
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text });
        settle();
    }

    pub(crate) fn press_with(&self, modifiers: &[Key], text: impl Into<SharedString>) {
        self.frame();
        let ui = self.ui();
        for &key in modifiers {
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: key.into() });
        }
        let text = text.into();
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text });
        for &key in modifiers.iter().rev() {
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text: key.into() });
        }
        settle();
    }

    pub(crate) fn units<T>(&self, read: impl FnOnce(&UnitsData<'_>) -> T) -> T {
        read(&self.ui().global::<UnitsData<'_>>())
    }

    pub(crate) fn time<T>(&self, read: impl FnOnce(&TimeData<'_>) -> T) -> T {
        read(&self.ui().global::<TimeData<'_>>())
    }

    /// What the next opening would start with.
    pub(crate) fn settings(&self) -> Settings {
        self.host.settings.borrow().clone()
    }
}

/// Runs the deferred callbacks and change handlers.
pub(crate) fn settle() {
    mock_elapsed_time(Duration::from_millis(1));
    mock_elapsed_time(Duration::from_millis(1));
}

#[test]
fn has_no_default_shortcut() {
    assert_eq!(Settings::default().converter.open_hotkey, None);
}

#[test]
fn opens_with_the_keyboard_in_the_query() {
    let setup = Setup::opened(|_, _| {});
    setup.press("5");
    assert_eq!(setup.units(|u| u.get_query()), "5");
    assert_eq!(setup.desktop.log.borrow()[..2], ["remember", "present"]);
}

#[test]
fn esc_closes_and_gives_the_keyboard_back() {
    let setup = Setup::opened(|_, _| {});
    setup.press(Key::Escape);
    assert!(!setup.is_open());
    assert_eq!(
        setup.desktop.log.borrow().last().map(String::as_str),
        Some("return")
    );
}

#[test]
fn closing_while_another_window_is_in_front_leaves_the_keyboard_there() {
    let mut setup = Setup::opened(|_, _| {});
    setup.desktop.focused.set(false);
    setup.module.stop();
    assert!(!setup.desktop.log.borrow().iter().any(|l| l == "return"));
}

#[test]
fn an_open_list_takes_the_first_esc() {
    let setup = Setup::opened(|_, _| {});
    setup.click("unit-from");
    setup.press(Key::Escape);
    assert!(setup.is_open());
    setup.press(Key::Escape);
    assert!(!setup.is_open());
}

#[test]
fn the_settings_button_opens_the_tool_page_and_leaves_the_window_open() {
    let setup = Setup::opened(|_, _| {});
    setup.click("converter-app-settings");
    assert_eq!(setup.host.pages.borrow()[..], [ModuleId::Converter]);
    assert!(setup.is_open());
}

#[test]
fn the_shortcut_closes_the_focused_window_and_brings_an_other_forward() {
    let mut setup = Setup::opened(|_, _| {});
    setup.desktop.focused.set(false);
    setup.module.on_action(OPEN);
    assert!(setup.is_open());
    assert_eq!(
        setup.desktop.log.borrow().last().map(String::as_str),
        Some("activate")
    );
    setup.module.on_action(OPEN);
    assert!(!setup.is_open());
    setup.module.on_action(OPEN);
    assert!(setup.is_open());
}

#[test]
fn stop_closes_the_window_and_later_actions_do_nothing() {
    let mut setup = Setup::opened(|_, _| {});
    setup.module.stop();
    assert!(!setup.is_open());
    setup.module.on_action(SHOW);
    setup.shared.open();
    assert!(!setup.is_open());
}

#[test]
fn closing_remembers_the_choices_and_the_next_opening_uses_them() {
    let mut setup = Setup::opened(|_, _| {});
    setup.type_into("unit-query", "1 kg to g");
    setup.press_with(&[Key::Control], "2");
    setup.click("time-mode-duration");
    setup.press(Key::Escape);
    let converter = setup.settings().converter;
    assert_eq!(converter.last_tab, tt_core::settings::ConverterTab::Time);
    assert_eq!(converter.time_mode, tt_core::settings::TimeMode::Duration);
    assert_eq!(converter.category.id(), "mass");
    assert_eq!(converter.units["mass"], ["kg", "g"]);
    setup.module.on_action(SHOW);
    settle();
    assert_eq!(setup.ui().get_tab(), 1);
    setup.press("7");
    assert_eq!(setup.time(|t| t.get_duration()), "7");
}

#[test]
fn typed_input_is_not_kept() {
    let setup = Setup::opened(|_, _| {});
    setup.type_into("unit-query", "271828 km");
    setup.press_with(&[Key::Control], "2");
    setup.type_into("time-input", "1798761600");
    setup.press(Key::Escape);
    let saved = format!("{:?}", setup.settings());
    assert!(!saved.contains("271828"), "{saved}");
    assert!(!saved.contains("1798761600"), "{saved}");
}

#[test]
fn the_timer_runs_only_while_a_relative_time_is_visible() {
    let setup = Setup::opened(|_, _| {});
    assert_eq!(setup.desktop.armed(), None);
    setup.press_with(&[Key::Control], "2");
    assert_eq!(setup.desktop.armed(), None, "nothing typed");
    setup
        .desktop
        .now
        .set("2026-12-27T05:00:30Z".parse().expect("time"));
    setup.type_into("time-input", "1798761600");
    assert_eq!(setup.desktop.armed(), Some(Duration::from_millis(30_020)));

    let ui = setup.ui();
    ui.window().set_minimized(true);
    setup.window(Converter::minimized_changed);
    assert_eq!(setup.desktop.armed(), None, "minimized");
    ui.window().set_minimized(false);
    setup.window(Converter::minimized_changed);
    assert!(setup.desktop.armed().is_some());

    setup.press_with(&[Key::Control], "1");
    assert_eq!(setup.desktop.armed(), None, "another tab");
    setup.press_with(&[Key::Control], "2");
    setup.type_into("time-input", "");
    assert_eq!(setup.desktop.armed(), None);
    setup.type_into("time-input", "0");
    setup.press(Key::Escape);
    assert_eq!(setup.desktop.armed(), None, "closed");
}

#[test]
fn a_minute_later_the_relative_time_moves() {
    let setup = Setup::opened(|_, _| {});
    setup.press_with(&[Key::Control], "2");
    setup.type_into("time-input", "now");
    let relative = |setup: &Setup| {
        setup
            .element("time-out-relative")
            .accessible_label()
            .expect("a label")
    };
    assert_eq!(relative(&setup), "Relative just now");
    setup.desktop.fire();
    settle();
    assert_eq!(relative(&setup), "Relative 1 minute ago");
    assert!(setup.desktop.armed().is_some());
}

#[test]
fn a_change_of_theme_or_clock_reaches_the_window() {
    let mut setup = Setup::opened(|_, _| {});
    setup.host.dark.set(true);
    setup.module.on_system_event(SystemEvent::SettingsChanged);
    assert_eq!(
        setup.desktop.log.borrow().last().map(String::as_str),
        Some("retheme")
    );
    setup.module.on_system_event(SystemEvent::TimeChanged);
    assert!(setup.is_open());
    assert_eq!(setup.host.failures.get(), 0);
    assert!(setup.host.notices.borrow().is_empty());
}

#[test]
fn a_window_larger_than_the_work_area_starts_at_its_corner() {
    let work = tt_win::window_style::Rect {
        x: 100,
        y: 0,
        width: 1000,
        height: 800,
    };
    assert_eq!(live::centred(work, (760, 540)), (220, 130));
    assert_eq!(live::centred(work, (1140, 900)), (100, 0));
}
