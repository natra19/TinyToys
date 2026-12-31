//! The [`Module`] the app drives, and the handle the settings page uses.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use tt_core::{HotkeyBinding, Module, ModuleContext, ModuleError, ModuleId, Settings, SystemEvent};
use tt_win::pins::PinEvent;

use crate::engine::{Engine, Options, PinnedWindow};
use crate::style::border_style;
use live::Live;

/// The real pins thread; a fake in the tests of this file.
#[cfg(not(test))]
mod live {
    use tt_core::ModuleError;
    use tt_win::pins::{BorderStyle, PinEvent, Pins};

    pub(super) type Live = Pins;

    pub(super) fn start(
        style: BorderStyle,
        notify: impl Fn(PinEvent) + Send + 'static,
    ) -> Result<Live, ModuleError> {
        let pins = Pins::start(style, notify).map_err(ModuleError::new)?;
        pins.unpin_leftovers();
        Ok(pins)
    }
}
#[cfg(test)]
use tests::live;

thread_local! {
    /// Where events of the pins thread end up: set while the module runs.
    static ACTIVE: RefCell<Weak<Running>> = const { RefCell::new(Weak::new()) };
    /// Tells the events of one run from those of the run before it.
    static RUNS: Cell<u64> = const { Cell::new(0) };
}

struct Running {
    context: ModuleContext,
    run: u64,
    engine: RefCell<Engine<Live>>,
    /// As last applied, for colours that follow the theme.
    settings: RefCell<tt_core::settings::AlwaysOnTop>,
}

impl Running {
    fn run(&self, work: impl FnOnce(&mut Engine<Live>)) {
        match self.engine.try_borrow_mut() {
            Ok(mut engine) => work(&mut engine),
            Err(_) => tracing::warn!("Always On Top was entered twice"),
        }
    }

    /// For entry points the app does not call itself.
    fn guarded(&self, work: impl FnOnce(&mut Engine<Live>)) {
        self.context.guard(|| self.run(work));
    }

    fn list(&self) -> Vec<PinnedWindow> {
        self.engine
            .try_borrow()
            .map_or_else(|_| Vec::new(), |engine| engine.list())
    }

    fn options(&self, settings: &Settings) -> Options {
        options(settings, &self.context)
    }
}

fn options(settings: &Settings, context: &ModuleContext) -> Options {
    let settings = &settings.always_on_top;
    Options {
        style: border_style(settings, &context.appearance()),
        play_sound: settings.play_sound,
        excluded: settings.excluded_apps.clone(),
    }
}

/// Runs on the UI thread; events of a module that stopped meanwhile are dropped.
fn deliver(run: u64, event: PinEvent) {
    if let Some(running) = ACTIVE.with_borrow(Weak::upgrade)
        && running.run == run
    {
        running.guarded(|engine| engine.event(event));
    }
}

/// What the settings page and the module share.
#[derive(Default)]
pub struct Shared {
    running: RefCell<Option<Rc<Running>>>,
}

impl Shared {
    fn current(&self) -> Option<Rc<Running>> {
        self.running.borrow().clone()
    }

    /// The pinned windows; empty while the tool is off.
    pub fn list(&self) -> Vec<PinnedWindow> {
        self.current()
            .map_or_else(Vec::new, |running| running.list())
    }

    pub fn unpin(&self, window: isize) {
        if let Some(running) = self.current() {
            running.guarded(|engine| engine.unpin(window));
        }
    }

    pub fn unpin_all(&self) {
        if let Some(running) = self.current() {
            running.guarded(Engine::unpin_all);
        }
    }
}

/// The Always On Top tool.
pub struct AlwaysOnTopModule {
    /// The app's catalog owns the shortcuts and their labels.
    bindings: fn(&Settings) -> Vec<HotkeyBinding>,
    shared: Rc<Shared>,
}

impl AlwaysOnTopModule {
    pub fn new(shared: Rc<Shared>, bindings: fn(&Settings) -> Vec<HotkeyBinding>) -> Self {
        Self { bindings, shared }
    }

    fn run(&self, work: impl FnOnce(&mut Engine<Live>)) {
        if let Some(running) = self.shared.current() {
            running.run(work);
        }
    }
}

impl Module for AlwaysOnTopModule {
    fn id(&self) -> ModuleId {
        ModuleId::AlwaysOnTop
    }

    fn hotkeys(&self, settings: &Settings) -> Vec<HotkeyBinding> {
        (self.bindings)(settings)
    }

    fn start(&mut self, context: ModuleContext, settings: &Settings) -> Result<(), ModuleError> {
        let run = RUNS.get() + 1;
        RUNS.set(run);
        let options = options(settings, &context);
        let pins = live::start(options.style, move |event| {
            // fails only once the event loop is gone, when nothing is left to show
            drop(slint::invoke_from_event_loop(move || deliver(run, event)));
        })?;
        let running = Rc::new(Running {
            engine: RefCell::new(Engine::new(context.clone(), pins, options)),
            settings: RefCell::new(settings.always_on_top.clone()),
            context,
            run,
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
        self.run(|engine| match action {
            "pin-toggle" => engine.toggle(),
            _ => tracing::warn!("unknown action"),
        });
    }

    fn settings_changed(&mut self, settings: &Settings) {
        if let Some(running) = self.shared.current() {
            *running.settings.borrow_mut() = settings.always_on_top.clone();
            let options = running.options(settings);
            running.run(|engine| engine.set_options(options));
        }
    }

    fn on_system_event(&mut self, event: SystemEvent) {
        if event == SystemEvent::SettingsChanged
            && let Some(running) = self.shared.current()
        {
            let style = border_style(&running.settings.borrow(), &running.context.appearance());
            running.run(|engine| engine.set_style(style));
        }
    }

    fn status(&self) -> String {
        match self.shared.list().len() {
            0 => "No pinned windows".to_owned(),
            count => format!("{count} pinned"),
        }
    }
}

#[cfg(test)]
mod tests;
