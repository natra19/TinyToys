//! The module's life with the real window on the testing backend and threads that record.

use std::path::PathBuf;
use std::time::Duration;

use tt_core::perf::{Demand, Priority, ProcessIdentity};
use tt_core::{AppHost, AppPaths, Appearance, Environment, Notice, Rgb, SettingsEdit};

use super::*;
use crate::engine::{EndRequest, EndScope};

#[derive(Default)]
struct Log {
    made: Cell<usize>,
    shut: Cell<usize>,
    demand: Cell<Demand>,
}

struct Recording(Rc<Log>);

impl Engine for Recording {
    fn watch(&self, demand: Demand, _: Duration) {
        self.0.demand.set(demand);
    }
    fn sample_now(&self) {}
    fn retry_failed(&self) {}
    fn read_details(&self, _: ProcessIdentity) {}
    fn read_icon(&self, _: PathBuf, _: u32) {}
    fn prepare_end(&self, _: EndRequest, _: EndScope) {}
    fn confirm_end(&self, _: EndRequest) {}
    fn cancel_end(&self, _: EndRequest) {}
    fn set_priority(&self, _: ProcessIdentity, _: Priority) {}
    fn set_efficiency(&self, _: ProcessIdentity, _: bool) {}
    fn open_file_location(&self, _: PathBuf) {}
    fn open_task_manager(&self) {}
    fn copy(&self, _: String) {}
    fn load_sections(&self, _: u64, _: Vec<tt_core::perf::system::SectionId>) {}
    fn allow_vendor_disks(&self, _: bool) {}
    fn open_device_manager(&self) {}
}

impl Threads for Recording {
    fn shutdown(&self) {
        self.0.shut.set(self.0.shut.get() + 1);
    }

    fn event(&self, _: Reply) -> Option<Event> {
        None
    }
}

/// A host that also records which settings page a window asked for.
#[derive(Default)]
struct Host {
    opened: Cell<Option<ModuleId>>,
}

impl AppHost for Host {
    fn show_notice(&self, _: ModuleId, _: Notice) {}
    fn refresh_status(&self) {}
    fn open_settings(&self, page: ModuleId) {
        self.opened.set(Some(page));
    }
    fn edit_settings(&self, _: SettingsEdit) {}
    fn report_failure(&self, _: ModuleId) {
        panic!("the module failed");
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

fn context() -> ModuleContext {
    context_of(Rc::new(Host::default()))
}

/// The module's context on a host the test keeps a handle to.
fn context_of(host: Rc<Host>) -> ModuleContext {
    let environment = Environment {
        data_dir: Some("unused".into()),
        ..Environment::default()
    };
    let paths = AppPaths::resolve(&environment).unwrap();
    ModuleContext::new(ModuleId::Performance, host, Rc::new(paths))
}

fn started() -> (PerformanceModule, Rc<Shared>, Rc<Log>) {
    i_slint_backend_testing::init_no_event_loop();
    let log = Rc::new(Log::default());
    let shared = Rc::new(Shared::default());
    let of_log = log.clone();
    let mut module = PerformanceModule::with_threads(
        shared.clone(),
        Box::new(move |_, _, _| {
            of_log.made.set(of_log.made.get() + 1);
            Ok(Rc::new(Recording(of_log.clone())))
        }),
    );
    let context = context();
    module.start(context, &Settings::default()).unwrap();
    (module, shared, log)
}

#[test]
fn threads_come_with_the_window_and_end_with_it() {
    let (mut module, shared, log) = started();
    assert_eq!(log.made.get(), 0);
    shared.open();
    assert!(!log.demand.get().is_nothing());
    // without a native window it is never focused: the action only brings it forward
    module.on_action(OPEN);
    shared.open();
    assert_eq!((log.made.get(), log.shut.get()), (1, 0));
    module.stop();
    assert_eq!(log.shut.get(), 1);
    assert!(log.demand.get().is_nothing());
    shared.open();
    module.on_action(OPEN);
    assert_eq!(log.made.get(), 1);
}

#[test]
fn show_opens_the_window_once_and_never_closes_it() {
    let (mut module, _, log) = started();
    module.on_action(SHOW);
    module.on_action(SHOW);
    assert_eq!((log.made.get(), log.shut.get()), (1, 0));
    module.stop();
}

#[test]
fn the_overlay_is_toggled_and_removed_by_stop() {
    use crate::overlay::fake::{Log as Drawn, Window, source};

    let drawn = Rc::new(RefCell::new(Drawn::default()));
    let of_window = drawn.clone();
    let (make, demands) = source();
    let (module, shared, _) = started();
    drop(module);
    let mut module = PerformanceModule::with_threads(
        shared.clone(),
        Box::new(|_, _, _| Err(std::io::Error::other("no window in this test"))),
    )
    .with_source(make)
    .with_overlay(Box::new(move |_| Ok(Box::new(Window(of_window.clone())))));
    module.start(context(), &Settings::default()).unwrap();
    assert!(!shared.overlay_on(), "hidden after a start");

    module.on_action(TOGGLE_OVERLAY);
    assert!(shared.overlay_on());
    let demand = demands.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(!demand.processes && !demand.device_summaries);
    assert_eq!(drawn.borrow().shown.len(), 1);

    module.on_action(TOGGLE_OVERLAY);
    assert!(!shared.overlay_on());
    module.on_action(TOGGLE_OVERLAY);
    module.stop();
    assert_eq!(drawn.borrow().dropped, 2);
    assert!(!shared.overlay_on());
}

#[test]
fn opening_the_page_reads_every_part_once_and_stops() {
    use crate::overlay::fake::{sample, source};

    let (make, demands) = source();
    let (module, shared, _) = started();
    drop(module);
    let mut module = PerformanceModule::with_threads(
        shared.clone(),
        Box::new(|_, _, _| Err(std::io::Error::other("no window in this test"))),
    )
    .with_source(make);
    module.start(context(), &Settings::default()).unwrap();
    let running = shared.running.borrow().clone().unwrap();

    shared.check_overlay_metrics();
    shared.check_overlay_metrics();
    let demand = demands.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(
        demand,
        crate::overlay::demand_for(&crate::overlay::Metric::ALL, false)
    );
    assert!(demands.recv_timeout(Duration::from_millis(200)).is_err());
    assert!(running.hub.is_running());

    // the testing backend has no event loop to bring the answer over
    running.availability_checked(&sample(Vec::new()));
    assert!(!running.hub.is_running());
    assert!(!shared.overlay_on());
    assert_eq!(
        shared.overlay_unavailable(crate::overlay::Metric::Battery),
        Some("this PC has no battery")
    );
    module.stop();
}

#[test]
fn without_a_window_there_is_no_overlay() {
    let (mut module, shared, _) = started();
    module.on_action(TOGGLE_OVERLAY);
    assert!(!shared.overlay_on());
}

/// The Overlay button of the window this run has open.
fn overlay_button(shared: &Shared) -> i_slint_backend_testing::ElementHandle {
    let running = shared.running.borrow().clone().expect("the module runs");
    let open = running.open.borrow();
    let ui = open.as_ref().expect("a window").window.ui();
    let wanted = "perf-overlay";
    i_slint_backend_testing::ElementQuery::from_root(ui)
        .match_predicate(move |e| e.accessible_id().is_some_and(|id| id == wanted))
        .find_first()
        .expect("the Overlay button")
}

#[test]
fn the_windows_overlay_button_follows_the_overlay_whatever_changes_it() {
    use crate::overlay::fake::{Log as Drawn, Window, source};

    let drawn = Rc::new(RefCell::new(Drawn::default()));
    let of_window = drawn.clone();
    let (make, demands) = source();
    drop(demands);
    i_slint_backend_testing::init_no_event_loop();
    let shared = Rc::new(Shared::default());
    let mut module = PerformanceModule::with_threads(
        shared.clone(),
        Box::new(|_, _, _| Ok(Rc::new(Recording(Rc::default())))),
    )
    .with_source(make)
    .with_overlay(Box::new(move |_| Ok(Box::new(Window(of_window.clone())))));
    module.start(context(), &Settings::default()).unwrap();
    shared.open();

    // off, with the shortcut in its tooltip
    let button = overlay_button(&shared);
    assert_eq!(button.accessible_checkable(), Some(true));
    assert_eq!(button.accessible_checked(), Some(false));
    assert_eq!(
        button.accessible_description().as_deref(),
        Some("Show the overlay (Alt+Shift+O)")
    );
    button.invoke_accessible_default_action();
    assert!(shared.overlay_on());
    assert_eq!(drawn.borrow().shown.len(), 1);
    let button = overlay_button(&shared);
    assert_eq!(
        button.accessible_checked(),
        Some(true),
        "the window says so"
    );
    assert_eq!(
        button.accessible_description().as_deref(),
        Some("Hide the overlay (Alt+Shift+O)")
    );

    // the hotkey's and the tray's action turns it off again
    module.on_action(TOGGLE_OVERLAY);
    assert!(!shared.overlay_on());
    assert_eq!(overlay_button(&shared).accessible_checked(), Some(false));

    // a show that fails leaves the button off
    drawn.borrow_mut().fails = true;
    overlay_button(&shared).invoke_accessible_default_action();
    assert!(!shared.overlay_on());
    assert_eq!(overlay_button(&shared).accessible_checked(), Some(false));
    drawn.borrow_mut().fails = false;

    // closing the window leaves the overlay as it is
    module.on_action(TOGGLE_OVERLAY);
    assert!(shared.overlay_on());
    let running = shared.running.borrow().clone().expect("the module runs");
    running.close();
    assert!(running.open.borrow().is_none());
    assert!(shared.overlay_on(), "the overlay outlives the window");

    // a window opened while the overlay is on starts with the button on
    shared.open();
    assert_eq!(overlay_button(&shared).accessible_checked(), Some(true));
    module.stop();
    assert!(!shared.overlay_on());
}

#[test]
fn the_settings_button_opens_this_tools_page_and_keeps_the_window() {
    i_slint_backend_testing::init_no_event_loop();
    let host = Rc::new(Host::default());
    let shared = Rc::new(Shared::default());
    let mut module = PerformanceModule::with_threads(
        shared.clone(),
        Box::new(|_, _, _| Ok(Rc::new(Recording(Rc::default())))),
    );
    module
        .start(context_of(host.clone()), &Settings::default())
        .unwrap();
    shared.open();
    let running = shared.running.borrow().clone().expect("the module runs");

    let wanted = "perf-app-settings";
    let button = {
        let open = running.open.borrow();
        let ui = open.as_ref().expect("a window").window.ui();
        i_slint_backend_testing::ElementQuery::from_root(ui)
            .match_predicate(move |e| e.accessible_id().is_some_and(|id| id == wanted))
            .find_first()
            .expect("the settings button")
    };
    button.invoke_accessible_default_action();

    assert_eq!(host.opened.get(), Some(ModuleId::Performance));
    assert!(running.open.borrow().is_some(), "the window stays open");
    module.stop();
}

mod history {
    use std::sync::mpsc;

    use super::*;
    use crate::overlay::fake::source;

    const WAIT: Duration = Duration::from_secs(10);

    fn context_in(dir: &std::path::Path) -> ModuleContext {
        let environment = Environment {
            data_dir: Some(dir.into()),
            ..Environment::default()
        };
        let paths = AppPaths::resolve(&environment).unwrap();
        ModuleContext::new(
            ModuleId::Performance,
            Rc::new(Host::default()),
            Rc::new(paths),
        )
    }

    fn settings(record: bool) -> Settings {
        let mut settings = Settings::default();
        settings.performance.record_history = record;
        settings
    }

    fn module() -> (PerformanceModule, Rc<Shared>, mpsc::Receiver<Demand>) {
        i_slint_backend_testing::init_no_event_loop();
        let (make, demands) = source();
        let shared = Rc::new(Shared::default());
        let module = PerformanceModule::with_threads(
            shared.clone(),
            Box::new(|_, _, _| Err(std::io::Error::other("no window in this test"))),
        )
        .with_source(make);
        (module, shared, demands)
    }

    fn running(shared: &Shared) -> Rc<Running> {
        shared.running.borrow().clone().unwrap()
    }

    #[test]
    fn off_by_default_with_no_thread_demand_or_folder() {
        let folder = tempfile::tempdir().unwrap();
        let (mut module, shared, demands) = module();
        module
            .start(context_in(folder.path()), &Settings::default())
            .unwrap();
        assert!(!running(&shared).hub.is_running());
        assert!(!shared.history().recording());
        assert!(demands.recv_timeout(Duration::from_millis(100)).is_err());
        module.stop();
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[test]
    fn recording_needs_no_window_and_follows_the_setting_and_the_module() {
        let folder = tempfile::tempdir().unwrap();
        let (mut module, shared, demands) = module();
        module
            .start(context_in(folder.path()), &settings(true))
            .unwrap();
        assert!(shared.history().recording());
        assert_eq!(
            demands.recv_timeout(WAIT).unwrap(),
            crate::record::sample::demand()
        );

        module.settings_changed(&settings(false));
        assert!(!shared.history().recording());
        assert!(!running(&shared).hub.is_running());

        module.settings_changed(&settings(true));
        demands.recv_timeout(WAIT).unwrap();
        let hub = running(&shared);
        module.stop();
        assert!(!shared.history().recording() && !hub.hub.is_running());

        module
            .start(context_in(folder.path()), &settings(true))
            .unwrap();
        assert!(shared.history().recording(), "resumes");
        module.stop();
    }
}
