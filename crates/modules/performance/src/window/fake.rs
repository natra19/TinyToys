//! A fake engine, a fake host, made-up processes and devices, and a rig that opens the window.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use i_slint_backend_testing::{ElementHandle, ElementQuery, mock_elapsed_time};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, LogicalSize, SharedString};
use tt_core::perf::system::SectionId;
use tt_core::perf::*;
use tt_core::settings::PerformanceTab;
use tt_core::{
    AppHost, AppPaths, Appearance, Environment, ModuleContext, ModuleId, Notice, Rgb, Settings,
    SettingsEdit,
};
use tt_win::window_at::Picked;

use super::OpenWindow;
use crate::engine::{EndRequest, EndScope, Engine, Event, Services};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Call {
    Watch(Demand, Duration),
    SampleNow,
    Retry,
    Details(ProcessIdentity),
    Icon(PathBuf, u32),
    Prepare(EndRequest, EndScope),
    Confirm(EndRequest),
    Cancel(EndRequest),
    Priority(ProcessIdentity, Priority),
    Efficiency(ProcessIdentity, bool),
    Location(PathBuf),
    TaskManager,
    Copy(String),
    LoadSections(u64, Vec<SectionId>),
    DeviceManager,
    VendorDisks(bool),
    ChooseFile(isize),
    FileUsers(u64, PathBuf),
}

#[derive(Default)]
pub(crate) struct FakeEngine(
    pub(crate) RefCell<Vec<Call>>,
    /// What Windows would answer.
    pub(crate) RefCell<Windows>,
);

#[derive(Default)]
pub(crate) struct Windows {
    pub(crate) control_down: Option<bool>,
    pub(crate) at_pointer: Option<Picked>,
    pub(crate) in_front: Option<Picked>,
    pub(crate) core_classes: Option<CoreClasses>,
}

impl FakeEngine {
    fn push(&self, call: Call) {
        self.0.borrow_mut().push(call);
    }
}

impl Engine for FakeEngine {
    fn watch(&self, demand: Demand, interval: Duration) {
        self.push(Call::Watch(demand, interval));
    }
    fn sample_now(&self) {
        self.push(Call::SampleNow);
    }
    fn retry_failed(&self) {
        self.push(Call::Retry);
    }
    fn read_details(&self, process: ProcessIdentity) {
        self.push(Call::Details(process));
    }
    fn read_icon(&self, path: PathBuf, size: u32) {
        self.push(Call::Icon(path, size));
    }
    fn prepare_end(&self, request: EndRequest, scope: EndScope) {
        self.push(Call::Prepare(request, scope));
    }
    fn confirm_end(&self, request: EndRequest) {
        self.push(Call::Confirm(request));
    }
    fn cancel_end(&self, request: EndRequest) {
        self.push(Call::Cancel(request));
    }
    fn set_priority(&self, process: ProcessIdentity, priority: Priority) {
        self.push(Call::Priority(process, priority));
    }
    fn set_efficiency(&self, process: ProcessIdentity, on: bool) {
        self.push(Call::Efficiency(process, on));
    }
    fn open_file_location(&self, path: PathBuf) {
        self.push(Call::Location(path));
    }
    fn open_task_manager(&self) {
        self.push(Call::TaskManager);
    }
    fn copy(&self, text: String) {
        self.push(Call::Copy(text));
    }
    fn load_sections(&self, generation: u64, sections: Vec<SectionId>) {
        self.push(Call::LoadSections(generation, sections));
    }
    fn open_device_manager(&self) {
        self.push(Call::DeviceManager);
    }
    fn allow_vendor_disks(&self, on: bool) {
        self.push(Call::VendorDisks(on));
    }
    fn core_classes(&self) -> Option<CoreClasses> {
        self.1.borrow().core_classes.clone()
    }
    fn control_down(&self) -> Option<bool> {
        self.1.borrow().control_down
    }
    fn pick_at_pointer(&self) -> Picked {
        self.1.borrow().at_pointer.unwrap_or(Picked::Nothing)
    }
    fn pick_in_front(&self) -> Picked {
        self.1.borrow().in_front.unwrap_or(Picked::Nothing)
    }
    fn choose_file(&self, owner: isize) {
        self.push(Call::ChooseFile(owner));
    }
    fn file_users(&self, check: u64, path: PathBuf) {
        self.push(Call::FileUsers(check, path));
    }
}

#[derive(Default)]
pub(crate) struct Host {
    pub(crate) settings: RefCell<Settings>,
}

impl AppHost for Host {
    fn show_notice(&self, _: ModuleId, _: Notice) {}
    fn refresh_status(&self) {}
    fn open_settings(&self, _: ModuleId) {}
    fn edit_settings(&self, edit: SettingsEdit) {
        edit(&mut self.settings.borrow_mut());
    }
    fn report_failure(&self, _: ModuleId) {
        panic!("a handler panicked");
    }
    fn appearance(&self) -> Appearance {
        appearance(false)
    }
    fn play_sounds(&self) -> bool {
        false
    }
}

pub(crate) fn appearance(dark: bool) -> Appearance {
    Appearance {
        dark,
        accent: Rgb(0, 95, 184),
        high_contrast: None,
    }
}

pub(crate) struct Rig {
    pub(crate) window: OpenWindow,
    pub(crate) engine: Rc<FakeEngine>,
    pub(crate) host: Rc<Host>,
    pub(crate) closed: Rc<Cell<u32>>,
    /// How often the Overlay toggle was clicked.
    pub(crate) toggled: Rc<Cell<u32>>,
    pub(crate) start: Instant,
    ticks: Cell<u64>,
}

pub(crate) struct Options {
    pub(crate) tab: PerformanceTab,
    pub(crate) group: bool,
    pub(crate) size: (u16, u16),
    pub(crate) appearance: Appearance,
    pub(crate) core_classes: Option<CoreClasses>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            tab: PerformanceTab::Processes,
            group: true,
            size: (960, 640),
            appearance: appearance(false),
            core_classes: None,
        }
    }
}

impl Rig {
    /// The Slint platform must be set already.
    pub(crate) fn open(options: Options) -> Self {
        let environment = Environment {
            data_dir: Some(r"C:\tinytoys-test-unused".into()),
            ..Environment::default()
        };
        let paths = AppPaths::resolve(&environment).expect("resolves");
        let host = Rc::new(Host::default());
        let engine = Rc::new(FakeEngine::default());
        engine.1.borrow_mut().core_classes = options.core_classes.clone();
        let closed = Rc::new(Cell::new(0));
        let counter = closed.clone();
        let toggled = Rc::new(Cell::new(0));
        let overlay = toggled.clone();
        let services = Services {
            engine: engine.clone(),
            context: ModuleContext::new(ModuleId::Performance, host.clone(), Rc::new(paths)),
            close: Rc::new(move || counter.set(counter.get() + 1)),
            toggle_overlay: Rc::new(move || overlay.set(overlay.get() + 1)),
        };
        let mut stored = host.settings.borrow().performance.clone();
        stored.last_tab = options.tab;
        stored.group_by_app = options.group;
        (stored.window_width, stored.window_height) = options.size;
        let window =
            OpenWindow::open(services, &stored, &options.appearance).expect("the window opens");
        // what `Running::make_window` would tell a real window about the overlay
        window.overlay_started(true, false, stored.overlay.toggle_hotkey);
        Self {
            window,
            engine,
            host,
            closed,
            toggled,
            start: Instant::now(),
            ticks: Cell::new(0),
        }
    }

    pub(crate) fn testing() -> Self {
        Self::testing_with(Options::default())
    }

    pub(crate) fn testing_with(options: Options) -> Self {
        thread_local!(static BACKEND: std::sync::Once = const { std::sync::Once::new() });
        BACKEND.with(|once| once.call_once(i_slint_backend_testing::init_no_event_loop));
        let size = options.size;
        let rig = Self::open(options);
        rig.resize(size.0, size.1);
        rig
    }

    pub(crate) fn resize(&self, width: u16, height: u16) {
        let size = LogicalSize::new(width.into(), height.into());
        self.window.ui().window().set_size(size);
        self.settle();
    }

    pub(crate) fn settle(&self) {
        for _ in 0..4 {
            mock_elapsed_time(Duration::from_millis(200));
        }
    }

    pub(crate) fn event(&self, event: Event) {
        self.window.event(event);
        self.settle();
    }

    /// The instant of the next sample, one second after the last.
    pub(crate) fn tick(&self) -> Instant {
        self.ticks.set(self.ticks.get() + 1);
        self.start + Duration::from_secs(self.ticks.get())
    }

    pub(crate) fn processes(&self, list: ProcessList) {
        self.event(Event::Sample(PerfSample {
            at: self.tick(),
            processes: Some(Ok(list)),
            totals: Some(Totals {
                cpu_percent: Ok(14.0),
                memory_used: Ok(9 * GIB + GIB * 3 / 10),
                memory_total: Ok(16 * GIB),
            }),
            devices: Vec::new(),
            connections: None,
        }));
    }

    pub(crate) fn devices(&self, devices: Vec<DeviceSample>) {
        self.event(Event::Sample(PerfSample {
            at: self.tick(),
            processes: None,
            totals: None,
            devices,
            connections: None,
        }));
    }

    pub(crate) fn calls(&self) -> Vec<Call> {
        self.engine.0.borrow().clone()
    }

    pub(crate) fn clear(&self) {
        self.engine.0.borrow_mut().clear();
    }

    pub(crate) fn last_demand(&self) -> Demand {
        let calls = self.calls();
        let watched = calls.iter().rev().find_map(|call| match call {
            Call::Watch(demand, _) => Some(*demand),
            _ => None,
        });
        watched.expect("watched")
    }

    pub(crate) fn press(&self, modifiers: &[Key], key: impl Into<SharedString>) {
        let text = key.into();
        let window = self.window.ui().window();
        for &modifier in modifiers {
            window.dispatch_event(WindowEvent::KeyPressed {
                text: modifier.into(),
            });
        }
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window.dispatch_event(WindowEvent::KeyReleased { text });
        for &modifier in modifiers.iter().rev() {
            window.dispatch_event(WindowEvent::KeyReleased {
                text: modifier.into(),
            });
        }
        self.settle();
    }

    pub(crate) fn key(&self, key: Key) {
        self.press(&[], key);
    }

    /// Auto-repeat of a key that was already down.
    pub(crate) fn repeat(&self, key: Key) {
        let text: SharedString = key.into();
        let window = self.window.ui().window();
        window.dispatch_event(WindowEvent::KeyPressRepeated { text });
        self.settle();
    }

    pub(crate) fn find(&self, id: &str) -> Option<ElementHandle> {
        let wanted = id.to_owned();
        ElementQuery::from_root(self.window.ui())
            .match_predicate(move |e| e.accessible_id().is_some_and(|i| i == wanted.as_str()))
            .find_first()
    }

    pub(crate) fn element(&self, id: &str) -> ElementHandle {
        self.find(id)
            .unwrap_or_else(|| panic!("no element with accessible-id {id}"))
    }

    pub(crate) fn label(&self, id: &str) -> String {
        let label = self.element(id).accessible_label();
        label.unwrap_or_default().to_string()
    }

    pub(crate) fn click(&self, id: &str) {
        self.element(id).invoke_accessible_default_action();
        self.settle();
    }

    /// The accessible labels of the list rows, top to bottom.
    pub(crate) fn rows(&self) -> Vec<String> {
        let mut rows: Vec<(f32, String)> = ElementQuery::from_root(self.window.ui())
            .match_predicate(|e| {
                e.accessible_id()
                    .is_some_and(|id| id.starts_with("proc-row-") || id.starts_with("proc-group-"))
            })
            .find_all()
            .into_iter()
            .map(|e| {
                (
                    e.absolute_position().y,
                    e.accessible_label().unwrap_or_default().to_string(),
                )
            })
            .collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        rows.into_iter().map(|r| r.1).collect()
    }

    /// The names of the rows, top to bottom.
    pub(crate) fn names(&self) -> Vec<String> {
        let name = |label: String| label.split(", ").next().unwrap_or_default().to_owned();
        self.rows().into_iter().map(name).collect()
    }
}

mod data;

pub(crate) use data::*;
