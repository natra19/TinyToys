use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use i_slint_backend_testing::{ElementHandle, ElementQuery, mock_elapsed_time};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, SharedString};
use tt_core::{
    AppHost, AppPaths, Appearance, Environment, Module, ModuleContext, ModuleId, Notice, Rgb,
    Settings, SettingsEdit,
};

use super::*;
use crate::ui::{CompareWindow, FormatData};
use crate::window::fake::Fake;
use crate::window::{Clip, OpenWindow, TimerKind};

#[derive(Default)]
pub(crate) struct Host {
    pub(crate) settings: RefCell<Settings>,
    pub(crate) notices: RefCell<Vec<String>>,
    /// The settings pages asked of the app.
    pub(crate) pages: RefCell<Vec<ModuleId>>,
    pub(crate) failures: Cell<u32>,
    pub(crate) dark: Cell<bool>,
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
            high_contrast: None,
        }
    }

    fn play_sounds(&self) -> bool {
        false
    }
}

pub(crate) struct Setup {
    pub(crate) module: CompareModule,
    pub(crate) shared: Rc<Shared>,
    pub(crate) desktop: Rc<Fake>,
    pub(crate) host: Rc<Host>,
    _folder: tempfile::TempDir,
}

impl Setup {
    /// A started module; the Slint platform must be set already.
    pub(crate) fn started(edit: impl FnOnce(&mut Settings)) -> Self {
        let folder = tempfile::tempdir().expect("temporary folder");
        let environment = Environment {
            data_dir: Some(folder.path().into()),
            ..Environment::default()
        };
        let paths = AppPaths::resolve(&environment).expect("resolves");
        let shared = Rc::new(Shared::default());
        let desktop = Rc::new(Fake::default());
        let host = Rc::new(Host::default());
        let mut module = CompareModule::with_desktop(shared.clone(), desktop.clone());
        edit(&mut host.settings.borrow_mut());
        let context = ModuleContext::new(ModuleId::CompareFormat, host.clone(), Rc::new(paths));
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

    pub(crate) fn opened() -> Self {
        Self::opened_with(|_| {})
    }

    /// A started module with its window open, on the testing backend.
    pub(crate) fn opened_with(edit: impl FnOnce(&mut Settings)) -> Self {
        thread_local!(static BACKEND: std::sync::Once = const { std::sync::Once::new() });
        BACKEND.with(|once| once.call_once(i_slint_backend_testing::init_no_event_loop));
        let mut setup = Self::started(edit);
        setup.module.on_action(OPEN);
        setup.settle();
        setup
    }

    fn running(&self) -> Rc<Running> {
        self.shared.running.borrow().clone().expect("started")
    }

    pub(crate) fn is_open(&self) -> bool {
        self.running().window.borrow().is_some()
    }

    pub(crate) fn window<T>(&self, read: impl FnOnce(&OpenWindow) -> T) -> T {
        let running = self.running();
        let window = running.window.borrow();
        read(window.as_ref().expect("a window"))
    }

    pub(crate) fn ui(&self) -> CompareWindow {
        self.window(|w| w.ui().clone_strong())
    }

    /// What `FormatData` says.
    pub(crate) fn data<T>(&self, read: impl FnOnce(&FormatData<'_>) -> T) -> T {
        read(&self.ui().global::<FormatData<'_>>())
    }

    /// Puts the caret and the selection into the input.
    pub(crate) fn select(&self, anchor: i32, caret: i32) {
        let data = self.ui();
        let data = data.global::<FormatData<'_>>();
        let mut pane = data.get_input();
        pane.focus_serial += 1;
        pane.select_anchor = anchor;
        pane.select_caret = caret;
        data.set_input(pane);
        self.turn();
    }

    pub(crate) fn status(&self) -> String {
        self.data(|d| d.get_status().to_string())
    }

    pub(crate) fn input(&self) -> String {
        self.data(|d| d.get_input_text().to_string())
    }

    /// Lets change handlers run and makes the elements a frame would make.
    pub(crate) fn turn(&self) {
        let _ = self.find("no-such-element");
        mock_elapsed_time(Duration::from_millis(1));
    }

    /// Runs jobs and hands over replies until nothing is left.
    pub(crate) fn settle(&self) {
        for _ in 0..20 {
            if self.is_open() {
                self.turn();
            }
            self.desktop.run_jobs();
            let replies: Vec<Reply> = self
                .desktop
                .replies
                .lock()
                .expect("replies")
                .drain(..)
                .collect();
            if replies.is_empty() && self.desktop.jobs.borrow().is_empty() {
                break;
            }
            for reply in replies {
                self.running().reply(reply);
            }
        }
        if self.is_open() {
            self.turn();
        }
    }

    pub(crate) fn find(&self, id: &str) -> Option<ElementHandle> {
        if !self.is_open() {
            return None;
        }
        let wanted = id.to_owned();
        ElementQuery::from_root(&self.ui())
            .match_descendants()
            .match_predicate(move |e| e.accessible_id().is_some_and(|i| i == wanted.as_str()))
            .find_first()
    }

    pub(crate) fn element(&self, id: &str) -> ElementHandle {
        self.find(id).unwrap_or_else(|| panic!("no element {id}"))
    }

    pub(crate) fn click(&self, id: &str) {
        self.element(id).invoke_accessible_default_action();
        self.settle();
    }

    /// Types `text` into the input and lets the validation delay pass.
    pub(crate) fn enter(&self, text: &str) {
        self.type_only(text);
        self.validate();
    }

    pub(crate) fn type_only(&self, text: &str) {
        self.element("cf-input").set_accessible_value(text);
        self.turn();
    }

    pub(crate) fn validate(&self) {
        self.desktop.fire(TimerKind::Validate);
        self.settle();
    }

    /// What another thread sends back.
    pub(crate) fn reply(&self, reply: Reply) {
        self.running().reply(reply);
    }

    /// Answers the oldest clipboard read.
    pub(crate) fn clipboard(&self, clip: Clip) {
        let token = self.desktop.reads.borrow_mut().remove(0);
        self.running().reply(Reply::Clipboard { token, clip });
        self.settle();
    }

    pub(crate) fn key(&self, modifiers: &[Key], key: impl Into<SharedString>) {
        let ui = self.ui();
        let window = ui.window();
        let key: SharedString = key.into();
        for &modifier in modifiers {
            window.dispatch_event(WindowEvent::KeyPressed {
                text: modifier.into(),
            });
        }
        window.dispatch_event(WindowEvent::KeyPressed { text: key.clone() });
        window.dispatch_event(WindowEvent::KeyReleased { text: key });
        for &modifier in modifiers.iter().rev() {
            window.dispatch_event(WindowEvent::KeyReleased {
                text: modifier.into(),
            });
        }
        // a deferred close
        mock_elapsed_time(Duration::from_millis(1));
        self.settle();
    }

    pub(crate) fn notices(&self) -> Vec<String> {
        self.host.notices.borrow().clone()
    }
}

#[test]
fn second_open_brings_the_same_window_forward() {
    let mut setup = Setup::opened();
    setup.enter("[1]");
    setup.module.on_action(OPEN);
    assert!(setup.desktop.log.borrow().iter().any(|l| l == "activate"));
    assert_eq!(setup.input(), "[1]");
    assert_eq!(setup.running().opened.get(), 1);
}

#[test]
fn the_settings_button_opens_the_tool_page_and_leaves_the_window_open() {
    let setup = Setup::opened();
    setup.click("cf-app-settings");
    assert_eq!(setup.host.pages.borrow()[..], [ModuleId::CompareFormat]);
    assert!(setup.is_open());
}

#[test]
fn closing_drops_the_content_and_stops_work() {
    let mut setup = Setup::opened();
    setup.enter("{\"secret\":1}");
    let window = setup.ui().as_weak();
    setup.key(&[Key::Control], "w");
    assert!(!setup.is_open());
    assert!(window.upgrade().is_none(), "nothing keeps the window");
    assert!(setup.desktop.armed(TimerKind::Validate).is_none());
    assert!(setup.desktop.armed(TimerKind::Working).is_none());
    setup.module.on_action(OPEN);
    setup.settle();
    assert_eq!(setup.input(), "");
    assert_eq!(setup.status(), "No input");
}

#[test]
fn work_under_way_at_close_is_not_run() {
    let setup = Setup::opened();
    setup.type_only("[1,2]");
    setup.desktop.fire(TimerKind::Validate);
    setup.key(&[Key::Control], "w");
    assert!(!setup.is_open());
    assert!(setup.desktop.jobs.borrow().is_empty());
    assert_eq!(setup.host.failures.get(), 0);
}

#[test]
fn size_is_presented_and_remembered() {
    let setup = Setup::opened_with(|s| {
        s.compare_format.window_width = 900;
        s.compare_format.window_height = 600;
    });
    assert!(
        setup
            .desktop
            .log
            .borrow()
            .iter()
            .any(|l| l == "present 900x600")
    );
    setup
        .ui()
        .window()
        .set_size(slint::PhysicalSize::new(800, 500));
    setup.key(&[Key::Control], "w");
    let stored = setup.host.settings.borrow().compare_format.clone();
    assert_eq!((stored.window_width, stored.window_height), (800, 500));
}

#[test]
fn module_reports_its_status_and_stops() {
    let mut setup = Setup::opened();
    assert_eq!(setup.module.id(), ModuleId::CompareFormat);
    assert_eq!(setup.module.status(), "Ready");
    setup.module.stop();
    assert!(setup.shared.running.borrow().is_none());
    setup.shared.open();
}

#[test]
fn settings_change_applies_the_indent() {
    let mut setup = Setup::opened();
    setup.enter("[1]");
    let mut settings = setup.host.settings.borrow().clone();
    settings.compare_format.indent = tt_core::settings::Indent::Four;
    setup.module.settings_changed(&settings);
    setup.settle();
    assert_eq!(setup.data(|d| d.get_indent()), 1);
    setup.click("cf-copy-result");
    assert_eq!(
        setup.desktop.copies.borrow()[0].replace('\r', ""),
        "[\n    1\n]"
    );
}
