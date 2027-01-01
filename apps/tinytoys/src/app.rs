//! Wires the controller to the tray, the windows and what Windows tells the app.

use std::cell::{OnceCell, RefCell};
use std::collections::VecDeque;
use std::path::Path;
use std::process::Command;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant, SystemTime};

use slint::ComponentHandle;
use tt_core::settings::WindowSwitcher;
use tt_core::{
    AppHost as _, AppPaths, ModuleId, Notice, SettingsStore, SettingsWarning, SystemEvent as Change,
};
use tt_win::autostart::Autostart;
use tt_win::focus::Target;
use tt_win::package;
use tt_win::system_window::{SystemEvent, SystemWindow};

use crate::controller::{Controller, Pressed};
use crate::host::{HostQueue, Request};
use crate::hotkeys::HotkeyManager;
use crate::notice::{Notices, Text};
use crate::pages::Page;
use crate::prefs::Prefs;
use crate::registry::Registry;
use crate::system::{NoStartup, RunKey, StartupRegistration, StartupTaskEntry, SystemRegistrar};
use crate::ui::{AppTray, Tool};
use crate::window::{self, SettingsWindow};

mod quick_access;
mod shell;
mod tray;
mod window_switcher;

const SOURCE: &str = "https://github.com/natra19/TinyToys";
const INVALID_FILE: &str = "Settings file was invalid. Defaults are in use.";
const INVALID_VALUE: &str = "Some settings were invalid. Using defaults.";

type Action = Box<dyn FnOnce(&mut Controller<SystemRegistrar>)>;

pub(crate) struct App {
    pub(crate) controller: RefCell<Controller<SystemRegistrar>>,
    /// Changes waiting for the controller to be free.
    pending: RefCell<VecDeque<Action>>,
    settings_window: RefCell<Option<SettingsWindow>>,
    tray: AppTray,
    /// Set once the app exists: the popup asks it for things.
    quick_access: OnceCell<::quick_access::QuickAccess>,
    switcher: OnceCell<::window_switcher::Switcher>,
    /// The window in front when the popup opened, for the switcher to take over.
    popup_origin: window_switcher::PopupOrigin,
    notices: Notices,
    host: Rc<HostQueue>,
    data_folder: std::path::PathBuf,
    notes_folder: std::path::PathBuf,
    pub(crate) shared: crate::modules::Shared,
}

/// Lets the shell popups ask for a specific settings page without coupling their hosts to
/// `App` in tests.
pub(super) trait PageOpener {
    fn open_page(&self, page: Page);
}

impl PageOpener for Weak<App> {
    fn open_page(&self, page: Page) {
        if let Some(app) = self.upgrade() {
            later_on(&app, move |app| app.open_settings(Some(page)));
        }
    }
}

/// Lets callbacks made before the app exists reach it later.
type Link = Rc<OnceCell<Weak<App>>>;

fn later(link: &Link, run: impl FnOnce(&Rc<App>) + 'static) {
    let link = link.clone();
    slint::Timer::single_shot(Duration::ZERO, move || {
        if let Some(app) = link.get().and_then(Weak::upgrade) {
            run(&app);
        }
    });
}

/// Runs until Quit or the end of the Windows session.
pub(crate) fn run(paths: AppPaths, instance_key: &str, show_window: bool) -> anyhow::Result<()> {
    // winit makes the process per-monitor DPI aware here
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(crate::window::attributes)
        .select()?;

    let link = Link::default();
    let system = {
        let link = link.clone();
        Rc::new(SystemWindow::new(instance_key, move |event| {
            on_system_event(&link, event);
        })?)
    };
    let host = {
        let link = link.clone();
        Rc::new(HostQueue::new(move || later(&link, App::drain)))
    };

    let settings_file = paths.settings_file();
    let data_folder = settings_file
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let notes_folder = paths.notes_dir();
    let (prefs, warnings) = Prefs::load(SettingsStore::new(settings_file), SystemTime::now());
    let (modules, shared) = crate::modules::create(&paths);
    let registry = Registry::new(modules, host.clone(), Rc::new(paths));
    let hotkeys = HotkeyManager::new(SystemRegistrar { window: system });
    let mut controller = Controller::new(prefs, registry, hotkeys, startup());
    let publish = host.clone();
    controller.publish_to(move |general| publish.publish(general));

    let app = Rc::new(App {
        controller: RefCell::new(controller),
        pending: RefCell::default(),
        settings_window: RefCell::default(),
        tray: AppTray::new()?,
        quick_access: OnceCell::new(),
        switcher: OnceCell::new(),
        popup_origin: Default::default(),
        notices: Notices::default(),
        host,
        data_folder,
        notes_folder,
        shared,
    });
    let _ = link.set(Rc::downgrade(&app)); // set only here
    tray::wire(&app);
    quick_access::wire(&app);
    window_switcher::wire(&app);
    app.change(Controller::sync);
    app.tray.show()?;
    tray::decorate();
    app.warn(&warnings);
    if show_window {
        later_on(&app, |app| app.open_settings(None));
    }

    slint::run_event_loop_until_quit()?;
    app.shutdown();
    Ok(())
}

/// A run with its own data folder is a test run and must not touch the user's Run key.
fn startup() -> Box<dyn StartupRegistration> {
    let own_folder = std::env::var_os("TINYTOYS_DATA_DIR").is_some_and(|value| !value.is_empty());
    if own_folder {
        Box::new(NoStartup)
    } else if package::has_identity() {
        Box::new(StartupTaskEntry)
    } else {
        let entry = RunKey(Autostart::new("TinyToys"));
        entry.make_silent();
        Box::new(entry)
    }
}

fn on_system_event(link: &Link, event: SystemEvent) {
    let forward = |change: Change| {
        later(link, move |app| {
            app.change(move |controller| controller.system_event(change));
        });
    };
    match event {
        SystemEvent::Hotkey(id) => {
            let at = Instant::now();
            later(link, move |app| app.hotkey(id, at));
        }
        SystemEvent::CaptureKey(key) => {
            let at = Instant::now();
            later(link, move |app| {
                app.change(move |controller| {
                    if let Some(Pressed::Tool(module, action)) =
                        controller.capture_key_action(key, at)
                    {
                        controller.run_action(module, action);
                    }
                });
            });
        }
        SystemEvent::SecondInstance => later(link, |app| app.open_settings(None)),
        SystemEvent::SettingsChanged => forward(Change::SettingsChanged),
        SystemEvent::Resumed => forward(Change::Resumed),
        SystemEvent::TimeChanged => forward(Change::TimeChanged),
        SystemEvent::DisplayChanged => {
            forward(Change::DisplayChanged);
            later(link, |app| app.quick_access_display_changed());
        }
        // Windows may end the process as soon as this returns
        SystemEvent::SessionEnding => {
            if let Some(app) = link.get().and_then(Weak::upgrade) {
                app.quit();
            }
        }
    }
}

impl App {
    /// Runs a change on the controller and shows the result. While the controller is busy
    /// (a module running its own message loop) the change waits for the one that holds it.
    pub(crate) fn change(&self, run: impl FnOnce(&mut Controller<SystemRegistrar>) + 'static) {
        self.pending.borrow_mut().push_back(Box::new(run));
        while !self.pending.borrow().is_empty() {
            let Ok(mut controller) = self.controller.try_borrow_mut() else {
                return;
            };
            loop {
                let next = self.pending.borrow_mut().pop_front();
                let Some(next) = next else { break };
                next(&mut controller);
            }
            drop(controller);
            self.close_quick_access_when_off();
            self.update_switcher();
            self.redraw();
        }
    }

    /// Brings the tray and the open window up to date.
    pub(crate) fn redraw(&self) {
        let (Ok(mut controller), Ok(open)) = (
            self.controller.try_borrow_mut(),
            self.settings_window.try_borrow(),
        ) else {
            return;
        };
        loop {
            tray::refresh(&self.tray, &mut controller);
            if let Some(open) = open.as_ref() {
                window::apply(&open.window, controller.settings().general.theme);
                open.view.refresh(&open.window, &mut controller);
                crate::pages::refresh(&open.window, controller.settings(), &self.shared);
            }
            // a module can fail while it is asked for its status: draw that too
            if !controller.release_failed() {
                break;
            }
        }
    }

    /// What changes as time passes: the Awake status on its page and on the Overview.
    pub(crate) fn redraw_countdown(&self) {
        let failed = {
            let (Ok(mut controller), Ok(open)) = (
                self.controller.try_borrow_mut(),
                self.settings_window.try_borrow(),
            ) else {
                return;
            };
            let Some(open) = open.as_ref() else {
                return;
            };
            open.view.refresh_status(&mut controller, ModuleId::Awake);
            crate::pages::awake::refresh(&open.window, controller.settings(), &self.shared.awake);
            controller.release_failed()
        };
        if failed {
            self.redraw();
        }
    }

    /// True while the settings window is open, not minimized, and in the foreground.
    pub(super) fn settings_is_front(&self) -> bool {
        self.settings_window
            .borrow()
            .as_ref()
            .is_some_and(|open| window::is_front(&open.window))
    }

    /// `page` of `None` keeps the current page, or opens the Overview.
    pub(crate) fn open_settings(self: &Rc<Self>, page: Option<Page>) {
        let previous = Target::foreground();
        if self.settings_window.borrow().is_none() {
            match window::create(self) {
                Ok(open) => *self.settings_window.borrow_mut() = Some(open),
                Err(error) => {
                    tracing::error!(%error, "settings window not opened");
                    return;
                }
            }
        }
        if let Some(open) = self.settings_window.borrow().as_ref()
            && let Some(page) = page
        {
            open.window.set_page(page.index());
        }
        // the user may have changed it in Task Manager or Windows Settings
        self.change(|controller| {
            controller.refresh_startup();
            controller.settings_window_opened();
        });
        self.redraw();
        let Some(window) = self
            .settings_window
            .borrow()
            .as_ref()
            .map(|open| open.window.clone_strong())
        else {
            return;
        };
        let weak = Rc::downgrade(self);
        window::when_native(window, move |window, _| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let Ok(controller) = app.controller.try_borrow() else {
                return;
            };
            let theme = controller.settings().general.theme;
            drop(controller);
            window::focus(window, theme, previous);
        });
    }

    pub(crate) fn close_settings(&self) {
        let closed = self.settings_window.borrow_mut().take();
        drop(closed);
        self.change(|controller| {
            controller.cancel_recording();
            controller.settings_window_closed();
        });
    }

    pub(crate) fn open_settings_folder(&self) {
        if let Err(error) = std::fs::create_dir_all(&self.data_folder) {
            tracing::warn!(%error, "settings folder not created");
        }
        explorer(self.data_folder.as_os_str());
    }

    pub(crate) fn open_notes_folder(&self) {
        if let Err(error) = std::fs::create_dir_all(&self.notes_folder) {
            tracing::warn!(kind = ?error.kind(), "notes folder not created");
        }
        explorer(self.notes_folder.as_os_str());
    }

    /// The user's Quit. A tool may ask first: the question comes as a notice whose button
    /// quits; ignoring it keeps the app running.
    pub(crate) fn request_quit(self: &Rc<Self>) {
        let objection = self
            .controller
            .try_borrow_mut()
            .ok()
            .and_then(|mut controller| controller.registry.quit_objection());
        let Some((from, question)) = objection else {
            return self.quit();
        };
        let weak = Rc::downgrade(self);
        let text = Text {
            text: question,
            action: Some("Quit anyway".to_owned()),
            tool: tool_of(from),
        };
        self.notice(text, move || {
            if let Some(app) = weak.upgrade() {
                later_on(&app, |app| app.quit());
            }
        });
    }

    pub(crate) fn quit(&self) {
        self.shutdown();
        if let Err(error) = slint::quit_event_loop() {
            tracing::warn!(%error, "event loop not stopped");
        }
    }

    fn shutdown(&self) {
        self.close_switcher();
        self.close_quick_access();
        self.notices.close();
        match self.controller.try_borrow_mut() {
            Ok(mut controller) => controller.shutdown(&self.host),
            Err(_) => tracing::warn!("quit while the app was busy"),
        }
    }

    fn hotkey(self: &Rc<Self>, id: i32, at: Instant) {
        let app = self.clone();
        self.change(move |controller| match controller.hotkey_action(id, at) {
            Some(Pressed::Tool(module, action)) => controller.run_action(module, action),
            // a popup needs the controller free
            Some(Pressed::Shell(press)) => later_on(&app, move |app| app.shell_pressed(press)),
            None => {}
        });
    }

    /// Where `settings.toml` and the other files of the app are.
    pub(crate) fn data_folder(&self) -> &Path {
        &self.data_folder
    }

    /// Handles what modules asked for.
    fn drain(self: &Rc<Self>) {
        while let Some(request) = self.host.next() {
            match request {
                Request::Notice(from, notice) => self.show_notice(from, notice),
                Request::Refresh => self.redraw(),
                Request::OpenSettings(page) => self.open_settings(Some(Page::Tool(page))),
                Request::EditSettings(edit) => self.change(move |c| c.edit(edit)),
                Request::Failed(module) => self.change(move |c| c.module_failed(module)),
            }
        }
    }

    fn show_notice(self: &Rc<Self>, from: ModuleId, notice: Notice) {
        let tool = tool_of(from);
        let id = notice.action.as_ref().map(|action| action.id);
        let weak = Rc::downgrade(self);
        self.notice(
            Text {
                text: notice.text,
                action: notice.action.map(|action| action.label),
                tool,
            },
            move || {
                if let (Some(app), Some(id)) = (weak.upgrade(), id) {
                    later_on(&app, move |app| {
                        app.change(move |controller| controller.run_action(from, id));
                    });
                }
            },
        );
    }

    fn notice(&self, text: Text, on_action: impl Fn() + 'static) {
        let theme = self.host.appearance();
        if let Err(error) = self.notices.show(text, &theme, on_action) {
            tracing::warn!(%error, "notice not shown");
        }
    }

    fn warn(self: &Rc<Self>, warnings: &[SettingsWarning]) {
        for warning in warnings {
            tracing::warn!(?warning, "settings");
        }
        let unreadable = self
            .controller
            .try_borrow()
            .ok()
            .and_then(|controller| controller.prefs.error());
        // the reason for a refused switcher hotkey says more than the general message
        let shifted = warnings.contains(&SettingsWarning::ShiftInSwitcherHotkey);
        let text = match warnings.first() {
            None => match unreadable {
                Some(message) => message,
                None => return,
            },
            _ if shifted => WindowSwitcher::SHIFT_REFUSED,
            Some(SettingsWarning::InvalidFile { .. }) => INVALID_FILE,
            Some(_) => INVALID_VALUE,
        };
        later_on(self, move |app| {
            let text = Text {
                text: text.to_owned(),
                action: None,
                tool: Tool::App,
            };
            app.notice(text, || {});
        });
    }
}

fn tool_of(module: ModuleId) -> Tool {
    match module {
        ModuleId::AdvancedCopy => Tool::Copy,
        ModuleId::DeskNotes => Tool::Notes,
        ModuleId::AlwaysOnTop => Tool::Pin,
        ModuleId::ColorPicker => Tool::Color,
        ModuleId::Awake => Tool::Awake,
        ModuleId::Converter => Tool::Converter,
        ModuleId::CompareFormat => Tool::Compare,
        ModuleId::Performance => Tool::Performance,
        ModuleId::ScreenCapture => Tool::Capture,
        ModuleId::HttpClient => Tool::Http,
    }
}

fn later_on(app: &Rc<App>, run: impl FnOnce(&Rc<App>) + 'static) {
    let link = Link::default();
    let _ = link.set(Rc::downgrade(app)); // a new cell
    later(&link, run);
}

pub(crate) fn open_source() {
    explorer(SOURCE.as_ref());
}

/// Opens a folder or a web address the way a double click does.
fn explorer(target: &std::ffi::OsStr) {
    if let Err(error) = Command::new("explorer.exe").arg(target).spawn() {
        tracing::warn!(%error, "explorer not started");
    }
}
