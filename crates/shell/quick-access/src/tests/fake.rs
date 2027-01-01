//! A desktop that only records, a host that only records, and the popup driven through them.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use i_slint_backend_testing::{ElementHandle, ElementQuery, mock_elapsed_time};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, SharedString};
use tt_core::quick_access::{Item, Point, ToolAction};
use tt_core::{Appearance, ModuleId, Rgb};
use tt_win::shell_items::{App, Generic, Icon, IconImage, LaunchFailure, Presence, ShellTarget};

use crate::desktop::{
    Desktop, DialogDone, FocusTarget, Job, LaunchDone, Poster, RunningWindow, Screen, Shell, Signal,
};
use crate::session::Session;
use crate::ui::{Qa, QuickWindow};
use crate::{Host, QuickAccess, ToolState};

pub(crate) type Log = Rc<RefCell<Vec<String>>>;

pub(crate) struct FakeHost {
    pub log: Log,
    pub tools: RefCell<HashMap<ModuleId, ToolState>>,
    pub folder: PathBuf,
    pub dark: Cell<bool>,
    pub contrast: Cell<bool>,
    pub show_tools: Cell<bool>,
    pub recent: Cell<bool>,
}

impl Host for FakeHost {
    fn tool_state(&self, module: ModuleId) -> ToolState {
        self.tools
            .borrow()
            .get(&module)
            .copied()
            .unwrap_or(ToolState::On)
    }

    fn run_action(&self, action: ToolAction) {
        self.log.borrow_mut().push(format!("run {}", action.id()));
    }

    fn open_tool_page(&self, module: ModuleId) {
        self.log.borrow_mut().push(format!("page {}", module.id()));
    }

    fn open_settings(&self) {
        self.log.borrow_mut().push("quick access settings".into());
    }

    fn open_app_window(&self) {
        self.log.borrow_mut().push("app window".into());
    }

    fn show_tools(&self) -> bool {
        self.show_tools.get()
    }

    fn recent_enabled(&self) -> bool {
        self.recent.get()
    }

    fn set_recent_enabled(&self, on: bool) {
        self.recent.set(on);
        self.log.borrow_mut().push(format!("recent {on}"));
    }

    fn notice(&self, text: String) {
        self.log.borrow_mut().push(format!("notice {text}"));
    }

    fn data_dir(&self) -> PathBuf {
        self.folder.clone()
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
}

/// What the workers are told.
#[derive(Default)]
pub(crate) struct Disk {
    pub missing: HashSet<ShellTarget>,
    pub windows: Vec<RunningWindow>,
    pub exes: HashMap<ShellTarget, PathBuf>,
    pub icons: HashMap<ShellTarget, IconImage>,
    pub asked: Vec<String>,
    /// The targets whose icons were asked for, in order.
    pub loaded: Vec<ShellTarget>,
    /// `None`: the list cannot be read.
    pub apps: Option<Vec<App>>,
    /// What Start has pinned; `None`: it cannot be read.
    pub pins: Option<Vec<Item>>,
}

#[derive(Default)]
pub(crate) struct FakeShell(pub Mutex<Disk>);

impl Shell for FakeShell {
    fn icon(&self, target: &ShellTarget, _size: u32) -> Icon {
        let mut disk = self.0.lock().expect("fake");
        disk.asked.push("icon".into());
        disk.loaded.push(target.clone());
        disk.icons
            .get(target)
            .cloned()
            .map_or(Icon::Generic(Generic::App), Icon::Image)
    }

    fn exists(&self, target: &ShellTarget) -> Presence {
        let mut disk = self.0.lock().expect("fake");
        disk.asked.push("exists".into());
        if disk.missing.contains(target) {
            Presence::Missing
        } else {
            Presence::Present
        }
    }

    fn pinned_exe(&self, target: &ShellTarget) -> Option<PathBuf> {
        self.0.lock().expect("fake").exes.get(target).cloned()
    }

    fn apps(&self) -> Option<Vec<App>> {
        let mut disk = self.0.lock().expect("fake");
        disk.asked.push("apps".into());
        disk.apps.clone()
    }

    fn start_pins(&self) -> Option<Vec<Item>> {
        let mut disk = self.0.lock().expect("fake");
        disk.asked.push("start".into());
        disk.pins.clone()
    }

    fn windows(&self, _own: isize) -> Vec<RunningWindow> {
        let mut disk = self.0.lock().expect("fake");
        disk.asked.push("windows".into());
        disk.windows.clone()
    }

    fn known_folder(&self, name: &str) -> Option<String> {
        name.eq_ignore_ascii_case("USERPROFILE")
            .then(|| r"C:\Users\Sample".to_owned())
    }
}

struct Previous(Log);

impl FocusTarget for Previous {
    fn activate(&self) {
        self.0.borrow_mut().push("restore".into());
    }
}

type SignalSink = Rc<dyn Fn(Signal)>;

pub(crate) struct FakeDesktop {
    pub log: Log,
    pub screen: Cell<Screen>,
    pub scales: RefCell<Vec<f32>>,
    pub motion: Cell<bool>,
    pub switches: Cell<bool>,
    pub shell: Arc<FakeShell>,
    pub signal: RefCell<Option<SignalSink>>,
    pub jobs: RefCell<VecDeque<Job>>,
    pub posted: Arc<Mutex<VecDeque<Job>>>,
    pub launches: RefCell<Vec<(ShellTarget, Option<LaunchDone>)>>,
    pub dialog: RefCell<Option<DialogDone>>,
    pub warm_calls: Cell<usize>,
    pub hide_calls: Cell<usize>,
}

impl FakeDesktop {
    fn new(log: Log) -> Self {
        Self {
            log,
            screen: Cell::new(Screen {
                cursor: Point { x: 900, y: 500 },
                work: (0, 0, 1920, 1040),
                bounds: (0, 0, 1920, 1080),
                scale: 1.0,
            }),
            scales: RefCell::default(),
            motion: Cell::new(false),
            switches: Cell::new(true),
            shell: Arc::default(),
            signal: RefCell::default(),
            jobs: RefCell::default(),
            posted: Arc::default(),
            launches: RefCell::default(),
            dialog: RefCell::default(),
            warm_calls: Cell::new(0),
            hide_calls: Cell::new(0),
        }
    }
}

impl Desktop for FakeDesktop {
    fn screen(&self) -> Option<Screen> {
        Some(self.screen.get())
    }

    fn monitor_scales(&self) -> Vec<f32> {
        let scales = self.scales.borrow();
        if scales.is_empty() {
            vec![self.screen.get().scale]
        } else {
            scales.clone()
        }
    }

    fn animations_enabled(&self) -> bool {
        self.motion.get()
    }

    fn foreground(&self) -> Option<Rc<dyn FocusTarget>> {
        Some(Rc::new(Previous(self.log.clone())))
    }

    fn warm_window(&self, _ui: &QuickWindow, ready: Box<dyn FnOnce(Option<isize>)>) {
        self.warm_calls.set(self.warm_calls.get() + 1);
        ready(Some(7));
    }

    fn present(
        &self,
        ui: &QuickWindow,
        _place: (i32, i32, i32, i32),
        _handle: isize,
        signal: Rc<dyn Fn(Signal)>,
    ) -> Result<(), slint::PlatformError> {
        ui.show()?;
        *self.signal.borrow_mut() = Some(signal);
        Ok(())
    }

    fn hide_window(&self, ui: &QuickWindow, _handle: isize) {
        self.hide_calls.set(self.hide_calls.get() + 1);
        let _ = ui.hide();
    }

    fn resize(&self, _window: isize, place: (i32, i32, i32, i32)) {
        let line = format!("resize {}x{}", place.2, place.3);
        self.log.borrow_mut().push(line);
    }

    fn set_alpha(&self, _window: isize, alpha: u8) {
        self.log.borrow_mut().push(format!("alpha {alpha}"));
    }

    fn switch_to(&self, window: isize, _pid: u32) -> bool {
        self.log.borrow_mut().push(format!("switch {window}"));
        self.switches.get()
    }

    fn pick_path(&self, _owner: isize, folder: bool, done: DialogDone) -> Option<Box<dyn Fn()>> {
        self.log
            .borrow_mut()
            .push(format!("dialog folder={folder}"));
        *self.dialog.borrow_mut() = Some(done);
        let log = self.log.clone();
        Some(Box::new(move || {
            log.borrow_mut().push("dialog closed".into())
        }))
    }

    fn launch(&self, target: ShellTarget, done: LaunchDone) {
        self.launches.borrow_mut().push((target, Some(done)));
    }

    fn spawn(&self, job: Job) {
        self.jobs.borrow_mut().push_back(job);
    }

    fn poster(&self) -> Poster {
        let posted = self.posted.clone();
        Arc::new(move |job| posted.lock().expect("fake").push_back(job))
    }

    fn shell(&self) -> Arc<dyn Shell> {
        self.shell.clone()
    }
}

/// Runs workers and what they post until nothing is left, and lets timers run.
pub(crate) fn settle(desktop: &FakeDesktop) {
    for _ in 0..20 {
        mock_elapsed_time(Duration::from_millis(5));
        let job = desktop.jobs.borrow_mut().pop_front();
        if let Some(job) = job {
            job();
        }
        loop {
            let next = desktop.posted.lock().expect("fake").pop_front();
            let Some(job) = next else {
                break;
            };
            job();
        }
    }
}

pub(crate) struct Setup {
    pub popup: QuickAccess,
    pub desktop: Rc<FakeDesktop>,
    pub host: Rc<FakeHost>,
    pub log: Log,
    pub folder: tempfile::TempDir,
}

impl Setup {
    /// A closed popup over `layout`; the Slint platform must be set already.
    pub(crate) fn closed(layout: Option<&str>) -> Self {
        let folder = tempfile::tempdir().expect("temporary folder");
        if let Some(layout) = layout {
            std::fs::write(folder.path().join("quick-access.toml"), layout).expect("written");
        }
        let log = Log::default();
        let host = Rc::new(FakeHost {
            log: log.clone(),
            tools: RefCell::default(),
            folder: folder.path().to_owned(),
            dark: Cell::new(false),
            contrast: Cell::new(false),
            show_tools: Cell::new(true),
            recent: Cell::new(true),
        });
        let desktop = Rc::new(FakeDesktop::new(log.clone()));
        let popup = QuickAccess::with_desktop(host.clone(), desktop.clone());
        Self {
            popup,
            desktop,
            host,
            log,
            folder,
        }
    }

    /// Opened by the hotkey, with the keyboard.
    pub(crate) fn open(layout: Option<&str>) -> Self {
        i_slint_backend_testing::init_no_event_loop();
        let setup = Self::closed(layout);
        setup.show();
        setup
    }

    pub(crate) fn show(&self) {
        self.popup.toggle(Instant::now());
        self.settle();
        self.signal(Signal::Focused(7));
    }

    pub(crate) fn settle(&self) {
        settle(&self.desktop);
    }

    pub(crate) fn signal(&self, signal: Signal) {
        let call = self.desktop.signal.borrow().clone().expect("presented");
        call(signal);
        self.settle();
    }

    pub(crate) fn session(&self) -> Rc<Session> {
        self.popup.inner().session().expect("open")
    }

    pub(crate) fn ui(&self) -> QuickWindow {
        self.session().ui().clone_strong()
    }

    pub(crate) fn qa<T>(&self, read: impl FnOnce(&Qa) -> T) -> T {
        read(&self.ui().global::<Qa>())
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

    pub(crate) fn label(&self, id: &str) -> String {
        let label = self.element(id).accessible_label();
        label.map(String::from).unwrap_or_default()
    }

    pub(crate) fn click(&self, id: &str) {
        self.element(id).invoke_accessible_default_action();
        self.settle();
    }

    pub(crate) fn key(&self, text: impl Into<SharedString>) {
        let text = text.into();
        let window = self.ui();
        window
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        if self.popup.is_open() {
            window
                .window()
                .dispatch_event(WindowEvent::KeyReleased { text });
        }
        self.settle();
    }

    pub(crate) fn ctrl(&self, text: impl Into<SharedString>) {
        let window = self.ui();
        window.window().dispatch_event(WindowEvent::KeyPressed {
            text: Key::Control.into(),
        });
        self.key(text);
        window.window().dispatch_event(WindowEvent::KeyReleased {
            text: Key::Control.into(),
        });
    }

    pub(crate) fn type_text(&self, text: &str) {
        for typed in text.chars() {
            self.key(String::from(typed));
        }
    }

    /// The accessible names of what the arrows walk, in order: the members of the open
    /// folder, the tiles of the board, or the lines of a list.
    pub(crate) fn shown(&self) -> Vec<String> {
        self.items().into_iter().map(|item| item.0).collect()
    }

    pub(crate) fn selected(&self) -> String {
        let found = self.items().into_iter().find(|item| item.2);
        found.map_or_else(String::new, |item| item.1)
    }

    /// Accessible name, name, selected.
    fn items(&self) -> Vec<(String, String, bool)> {
        use slint::Model;
        self.qa(|qa| {
            let tile = |t: crate::ui::TileData| (t.accessible.into(), t.name.into(), t.selected);
            if qa.get_folder().shown {
                return qa.get_members().iter().map(tile).collect();
            }
            if qa.get_tiled() {
                return qa.get_tiles().iter().map(tile).collect();
            }
            let rows = qa.get_rows();
            rows.iter()
                .filter(|row| !row.heading)
                .map(|row| (row.accessible.into(), row.name.into(), row.selected))
                .collect()
        })
    }

    pub(crate) fn lines(&self) -> Vec<String> {
        self.log.borrow().clone()
    }

    pub(crate) fn launched(&self) -> Vec<ShellTarget> {
        let launches = self.desktop.launches.borrow();
        launches.iter().map(|(target, _)| target.clone()).collect()
    }

    /// Answers the newest launch.
    pub(crate) fn answer(&self, result: Result<(), LaunchFailure>) {
        let done = self
            .desktop
            .launches
            .borrow_mut()
            .last_mut()
            .and_then(|(_, done)| done.take())
            .expect("a pending launch");
        done(result);
        self.settle();
    }

    pub(crate) fn file(&self) -> Option<String> {
        std::fs::read_to_string(self.folder.path().join("quick-access.toml")).ok()
    }
}
