//! The [`Module`] the app drives, and the handle the settings page uses.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex, PoisonError};

use tt_core::color::format;
use tt_core::{
    HotkeyBinding, Module, ModuleContext, ModuleError, ModuleId, Rgb, Settings, SystemEvent,
};
use tt_win::screen_pick::PickEvent;

use crate::engine::{Engine, Start};
use crate::history::History;
use crate::live;

pub(crate) const PICK: &str = "pick-color";

thread_local! {
    /// Where events of the threads end up: set while the module runs.
    static ACTIVE: RefCell<Weak<Running>> = const { RefCell::new(Weak::new()) };
    /// Tells the events of one run from those of the run before it.
    static RUNS: Cell<u64> = const { Cell::new(0) };
}

struct Running {
    context: ModuleContext,
    run: u64,
    engine: RefCell<Engine>,
}

impl Running {
    fn run(&self, work: impl FnOnce(&mut Engine)) {
        match self.engine.try_borrow_mut() {
            Ok(mut engine) => work(&mut engine),
            Err(_) => tracing::warn!("Color Picker was entered twice"),
        }
    }

    /// For entry points the app does not call itself.
    fn guarded(&self, work: impl FnOnce(&mut Engine)) {
        self.context.guard(|| self.run(work));
    }
}

/// Runs on the UI thread; what comes for a run that ended is dropped.
fn deliver(run: u64, work: impl FnOnce(&mut Engine)) {
    if let Some(running) = ACTIVE.with_borrow(Weak::upgrade)
        && running.run == run
    {
        running.guarded(work);
    }
}

/// Keeps the newest mouse move while the UI thread is busy.
#[derive(Default)]
struct Latest(Mutex<Option<PickEvent>>);

impl Latest {
    /// True when nothing was waiting, so the UI thread has to be woken.
    fn put(&self, event: PickEvent) -> bool {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        slot.replace(event).is_none()
    }

    fn take(&self) -> Option<PickEvent> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// Hands `work` to the UI thread.
fn post(work: impl FnOnce() + Send + 'static) {
    // fails only once the event loop is gone, when nothing is left to show
    drop(slint::invoke_from_event_loop(work));
}

/// The closure the picking thread of pick `serial` reports to.
fn notifier(run: u64, serial: u64) -> impl Fn(PickEvent) + Send + 'static {
    let latest = Arc::new(Latest::default());
    move |event| match event {
        PickEvent::Moved { .. } => {
            if latest.put(event) {
                let latest = latest.clone();
                post(move || {
                    if let Some(event) = latest.take() {
                        deliver(run, |engine| engine.event(serial, event));
                    }
                });
            }
        }
        other => post(move || deliver(run, |engine| engine.event(serial, other))),
    }
}

/// What the settings page and the module share. The history is here so that the page can
/// show it while the tool is off.
pub struct Shared {
    history: Rc<RefCell<History>>,
    running: RefCell<Option<Rc<Running>>>,
}

impl Shared {
    /// Reads `colors.toml` once; a small file, read at startup.
    pub fn load(colors_file: PathBuf) -> Rc<Self> {
        Rc::new(Self {
            history: Rc::new(RefCell::new(History::load(colors_file))),
            running: RefCell::new(None),
        })
    }

    /// The recent colours, newest first.
    pub fn recent(&self) -> Vec<Rgb> {
        self.history
            .try_borrow()
            .map_or_else(|_| Vec::new(), |history| history.colors().to_vec())
    }

    fn act(&self, work: impl FnOnce(&mut Engine)) {
        let running = self.running.borrow().clone();
        if let Some(running) = running {
            running.guarded(work);
        }
    }

    /// The page's button: starts a pick, or cancels the one under way.
    pub fn pick(&self) {
        self.act(Engine::toggle);
    }

    /// Copies a recent colour in the default format.
    pub fn copy(&self, color: Rgb) {
        self.act(|engine| engine.copy_color(color));
    }

    pub fn remove(&self, color: Rgb) {
        self.act(|engine| engine.remove(color));
    }

    pub fn clear(&self) {
        self.act(Engine::clear);
    }
}

/// The Color Picker tool.
pub struct ColorPickerModule {
    /// The app's catalog owns the shortcuts and their labels.
    bindings: fn(&Settings) -> Vec<HotkeyBinding>,
    shared: Rc<Shared>,
    /// The default format, for the status line.
    format: tt_core::settings::ColorFormat,
}

impl ColorPickerModule {
    pub fn new(shared: Rc<Shared>, bindings: fn(&Settings) -> Vec<HotkeyBinding>) -> Self {
        Self {
            bindings,
            shared,
            format: Default::default(),
        }
    }
}

impl Module for ColorPickerModule {
    fn id(&self) -> ModuleId {
        ModuleId::ColorPicker
    }

    fn hotkeys(&self, settings: &Settings) -> Vec<HotkeyBinding> {
        (self.bindings)(settings)
    }

    fn start(&mut self, context: ModuleContext, settings: &Settings) -> Result<(), ModuleError> {
        self.stop();
        let run = RUNS.get() + 1;
        RUNS.set(run);
        self.format = settings.color_picker.format;
        let copier = live::Copier::start(move |code, written| {
            post(move || deliver(run, |engine| engine.copied(&code, written)));
        })
        .map_err(ModuleError::new)?;
        let start: Start = Box::new(move |serial| {
            live::start_pick(notifier(run, serial))
                .inspect_err(|error| tracing::warn!(%error, "no picking thread"))
                .ok()
        });
        let engine = Engine::new(
            context.clone(),
            self.shared.history.clone(),
            settings.color_picker.clone(),
            copier,
            start,
            Rc::new(move |command| deliver(run, |engine| engine.command(command))),
        );
        let running = Rc::new(Running {
            context,
            run,
            engine: RefCell::new(engine),
        });
        ACTIVE.set(Rc::downgrade(&running));
        *self.shared.running.borrow_mut() = Some(running);
        Ok(())
    }

    fn stop(&mut self) {
        let Some(running) = self.shared.running.borrow_mut().take() else {
            return;
        };
        ACTIVE.set(Weak::new());
        running.run(Engine::stop);
    }

    fn on_action(&mut self, action: &str) {
        match action {
            PICK => self.shared.act(Engine::toggle),
            _ => tracing::warn!("unknown action"),
        }
    }

    fn settings_changed(&mut self, settings: &Settings) {
        self.format = settings.color_picker.format;
        self.shared.act(|engine| {
            engine.set_settings(settings.color_picker.clone());
            engine.retheme();
        });
    }

    fn on_system_event(&mut self, event: SystemEvent) {
        if event == SystemEvent::SettingsChanged {
            self.shared.act(Engine::retheme);
        }
    }

    fn status(&self) -> String {
        self.shared.recent().first().map_or_else(
            || "Ready".to_owned(),
            |&color| format!("Last color {}", format(color, self.format)),
        )
    }
}

#[cfg(test)]
mod tests;
