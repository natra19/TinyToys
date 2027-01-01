//! The module, and the harness the window tests use: a started module with a fake desktop.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use i_slint_backend_testing::{ElementHandle, ElementQuery, mock_elapsed_time};
use slint::ComponentHandle;
use tt_core::{AppHost, AppPaths, Appearance, Environment, Notice, Rgb, SettingsEdit};

use super::*;
use crate::ui::{HttpData, HttpWindow};
use crate::window::fake::Fake;

/// Records every request a module makes of the app.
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
    pub(crate) module: HttpClientModule,
    pub(crate) desktop: Rc<Fake>,
    pub(crate) host: Rc<Host>,
    folder: tempfile::TempDir,
}

impl Setup {
    /// A started module; the Slint platform must be set already.
    pub(crate) fn started() -> Self {
        let folder = tempfile::tempdir().expect("temporary folder");
        let desktop = Rc::new(Fake::default());
        let host = Rc::new(Host::default());
        let mut module = HttpClientModule::with_desktop(desktop.clone());
        let settings = host.settings.borrow().clone();
        module
            .start(context(&host, folder.path().into()), &settings)
            .expect("starts");
        Self {
            module,
            desktop,
            host,
            folder,
        }
    }

    /// A started module with its window open, on the testing backend.
    pub(crate) fn opened() -> Self {
        thread_local!(static BACKEND: std::sync::Once = const { std::sync::Once::new() });
        BACKEND.with(|once| once.call_once(i_slint_backend_testing::init_no_event_loop));
        let mut setup = Self::started();
        setup.module.on_action(OPEN);
        setup.settle();
        setup
    }

    pub(crate) fn local(&self) -> PathBuf {
        let environment = Environment {
            data_dir: Some(self.folder.path().into()),
            ..Environment::default()
        };
        AppPaths::resolve(&environment).expect("paths").http_dir()
    }

    fn running(&self) -> Rc<Running> {
        self.module.running.clone().expect("started")
    }

    pub(crate) fn is_open(&self) -> bool {
        self.module
            .running
            .as_ref()
            .is_some_and(|running| running.window.borrow().is_some())
    }

    pub(crate) fn window<T>(&self, read: impl FnOnce(&OpenWindow) -> T) -> T {
        let running = self.running();
        let window = running.window.borrow();
        read(window.as_ref().expect("a window"))
    }

    pub(crate) fn ui(&self) -> HttpWindow {
        self.window(|w| w.inner().ui.clone_strong())
    }

    /// What `HttpData` says.
    pub(crate) fn data<T>(&self, read: impl FnOnce(&HttpData<'_>) -> T) -> T {
        read(&self.ui().global::<HttpData<'_>>())
    }

    pub(crate) fn act(&self, name: &str, index: i32) -> bool {
        let handled = self.data(|d| d.invoke_act(name.into(), index));
        self.settle();
        handled
    }

    pub(crate) fn edit(&self, field: &str, text: &str) {
        self.data(|d| d.invoke_edited(field.into(), text.into()));
        self.settle();
    }

    /// Lets change handlers run and makes the elements a frame would make.
    pub(crate) fn turn(&self) {
        let _ = self.find("no-such-element");
        mock_elapsed_time(Duration::from_millis(1));
    }

    /// Hands over what other threads answered.
    pub(crate) fn deliver(&self) -> bool {
        let replies: Vec<Reply> = self
            .desktop
            .replies
            .lock()
            .expect("replies")
            .drain(..)
            .collect();
        let any = !replies.is_empty();
        // a stopped tool drops what is still on its way
        if let Some(running) = &self.module.running {
            for reply in replies {
                running.reply(reply);
            }
        }
        any
    }

    pub(crate) fn reply(&self, reply: Reply) {
        self.running().reply(reply);
        self.settle();
    }

    /// Runs jobs, not requests, until nothing is left.
    pub(crate) fn settle(&self) {
        for _ in 0..20 {
            if self.is_open() {
                self.turn();
            }
            self.desktop.run_jobs();
            let idle =
                self.desktop.jobs.borrow().is_empty() && self.desktop.previews.borrow().is_empty();
            if !self.deliver() && idle {
                break;
            }
        }
    }

    /// Lets the waiting requests be answered.
    pub(crate) fn answer(&self) {
        self.desktop.run_requests();
        self.settle();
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
}

fn context(host: &Rc<Host>, folder: PathBuf) -> ModuleContext {
    let environment = Environment {
        data_dir: Some(folder.into()),
        ..Environment::default()
    };
    let paths = Rc::new(AppPaths::resolve(&environment).expect("paths"));
    ModuleContext::new(ModuleId::HttpClient, host.clone(), paths)
}

#[test]
fn it_starts_takes_new_settings_and_stops() {
    let host = Rc::new(Host::default());
    let desktop = Rc::new(Fake::default());
    let mut module = HttpClientModule::with_desktop(desktop.clone());
    let mut settings = Settings::default();
    module
        .start(context(&host, "unused".into()), &settings)
        .expect("starts");
    let stored =
        |module: &HttpClientModule| module.running.as_ref().map(|r| r.stored.borrow().clone());
    assert_eq!(stored(&module), Some(settings.http_client.clone()));

    settings.http_client.history = false;
    module.on_system_event(SystemEvent::DisplayChanged);
    module.stop();
    assert_eq!(stored(&module), None);
    module.settings_changed(&settings);
    assert_eq!(stored(&module), None, "a stopped tool stays stopped");
    assert!(desktop.log.borrow().is_empty(), "nothing before the window");
}

#[test]
fn an_unknown_action_does_nothing() {
    let host = Rc::new(Host::default());
    let mut module = HttpClientModule::with_desktop(Rc::new(Fake::default()));
    module
        .start(context(&host, "unused".into()), &Settings::default())
        .expect("starts");
    module.on_action("unknown");
    assert!(
        host.notices.borrow().is_empty(),
        "{:?}",
        host.notices.borrow()
    );
}
