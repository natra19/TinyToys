//! Starts and stops modules, and keeps a failing one from taking the app down.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use tt_core::{
    AppHost, AppPaths, HotkeyBinding, Module, ModuleContext, ModuleId, Settings, SystemEvent,
    TrayItem,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ModuleState {
    Off,
    Running,
    /// Stopped after an error or a panic. Switching the tool off and on retries.
    Failed,
}

struct Slot {
    id: ModuleId,
    module: Box<dyn Module>,
    state: ModuleState,
}

pub(crate) struct Registry {
    slots: Vec<Slot>,
    host: Rc<dyn AppHost>,
    paths: Rc<AppPaths>,
    newly_failed: bool,
}

impl Registry {
    pub(crate) fn new(
        modules: Vec<Box<dyn Module>>,
        host: Rc<dyn AppHost>,
        paths: Rc<AppPaths>,
    ) -> Self {
        let slots = modules
            .into_iter()
            .map(|module| Slot {
                id: module.id(),
                module,
                state: ModuleState::Off,
            })
            .collect();
        Self {
            slots,
            host,
            paths,
            newly_failed: false,
        }
    }

    pub(crate) fn state(&self, id: ModuleId) -> ModuleState {
        self.slots
            .iter()
            .find(|slot| slot.id == id)
            .map_or(ModuleState::Off, |slot| slot.state)
    }

    /// True once after a module failed: its hotkeys must be released.
    pub(crate) fn take_failed(&mut self) -> bool {
        std::mem::take(&mut self.newly_failed)
    }

    /// Lets the next [`Self::sync`] start a failed module again.
    pub(crate) fn retry(&mut self, id: ModuleId) {
        for slot in &mut self.slots {
            if slot.id == id && slot.state == ModuleState::Failed {
                slot.state = ModuleState::Off;
            }
        }
    }

    /// A module's own callback or timer panicked.
    pub(crate) fn report_failure(&mut self, id: ModuleId) {
        if let Some(index) = self.index_of_running(id) {
            self.fail(index);
        }
    }

    pub(crate) fn system_event(&mut self, event: SystemEvent) {
        for (index, _) in self.running() {
            self.call(index, |module| module.on_system_event(event));
        }
    }

    /// Starts enabled modules and stops disabled ones.
    pub(crate) fn sync(&mut self, settings: &Settings) {
        for index in 0..self.slots.len() {
            let (id, state) = (self.slots[index].id, self.slots[index].state);
            match (settings.is_enabled(id), state) {
                (true, ModuleState::Off) => self.start(index, settings),
                (false, ModuleState::Running) => self.stop(index),
                (false, ModuleState::Failed) => self.slots[index].state = ModuleState::Off,
                _ => {}
            }
        }
    }

    pub(crate) fn stop_all(&mut self) {
        for index in 0..self.slots.len() {
            if self.slots[index].state == ModuleState::Running {
                self.stop(index);
            }
        }
    }

    pub(crate) fn bindings(&mut self, settings: &Settings) -> Vec<(ModuleId, Vec<HotkeyBinding>)> {
        self.running()
            .into_iter()
            .filter_map(|(index, id)| {
                let bindings = self.call(index, |module| module.hotkeys(settings))?;
                Some((id, bindings))
            })
            .collect()
    }

    pub(crate) fn on_action(&mut self, id: ModuleId, action: &str) {
        if let Some(index) = self.index_of_running(id) {
            self.call(index, |module| module.on_action(action));
        }
    }

    pub(crate) fn settings_changed(&mut self, settings: &Settings) {
        for (index, _) in self.running() {
            self.call(index, |module| module.settings_changed(settings));
        }
    }

    pub(crate) fn status(&mut self, id: ModuleId) -> Option<String> {
        let index = self.index_of_running(id)?;
        self.call(index, |module| module.status())
    }

    pub(crate) fn tray_items(&mut self) -> Vec<(ModuleId, Vec<TrayItem>)> {
        self.running()
            .into_iter()
            .filter_map(|(index, id)| Some((id, self.call(index, |module| module.tray_items())?)))
            .collect()
    }

    /// The first tool with something to say in the tray tooltip.
    pub(crate) fn tray_tooltip(&mut self) -> Option<String> {
        self.running()
            .into_iter()
            .find_map(|(index, _)| self.call(index, |module| module.tray_tooltip())?)
    }

    /// What one running tool says in the tray tooltip.
    pub(crate) fn tray_tooltip_of(&mut self, id: ModuleId) -> Option<String> {
        let index = self.index_of_running(id)?;
        self.call(index, |module| module.tray_tooltip())?
    }

    pub(crate) fn any_active(&mut self) -> bool {
        self.running()
            .into_iter()
            .any(|(index, _)| self.call(index, |module| module.is_active()) == Some(true))
    }

    /// The first objection to quitting. A stopped tool is asked too: it may hold unsaved work.
    pub(crate) fn quit_objection(&mut self) -> Option<(ModuleId, String)> {
        (0..self.slots.len()).find_map(|index| {
            let text = self.call(index, |module| module.quit_objection())??;
            Some((self.slots[index].id, text))
        })
    }

    fn running(&self) -> Vec<(usize, ModuleId)> {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.state == ModuleState::Running)
            .map(|(index, slot)| (index, slot.id))
            .collect()
    }

    fn index_of_running(&self, id: ModuleId) -> Option<usize> {
        self.running()
            .into_iter()
            .find_map(|(index, running)| (running == id).then_some(index))
    }

    fn start(&mut self, index: usize, settings: &Settings) {
        let context =
            ModuleContext::new(self.slots[index].id, self.host.clone(), self.paths.clone());
        self.slots[index].state = ModuleState::Running;
        match self.call(index, |module| module.start(context, settings)) {
            Some(Ok(())) => {}
            Some(Err(error)) => {
                tracing::error!(module = self.slots[index].id.id(), %error, "module did not start");
                self.fail(index);
            }
            // the panic was handled by `call`
            None => {}
        }
    }

    fn stop(&mut self, index: usize) {
        self.slots[index].state = ModuleState::Off;
        self.call(index, |module| module.stop());
    }

    /// `None` when the call panicked; the module is then failed and stopped.
    fn call<T>(&mut self, index: usize, run: impl FnOnce(&mut dyn Module) -> T) -> Option<T> {
        let module = self.slots[index].module.as_mut();
        let result = catch_unwind(AssertUnwindSafe(|| run(module))).ok();
        if result.is_none() {
            tracing::error!(module = self.slots[index].id.id(), "module panicked");
            self.fail(index);
        }
        result
    }

    fn fail(&mut self, index: usize) {
        self.slots[index].state = ModuleState::Failed;
        self.newly_failed = true;
        let module = self.slots[index].module.as_mut();
        // a module that cannot even stop is left as it is; the app goes on
        if catch_unwind(AssertUnwindSafe(|| module.stop())).is_err() {
            tracing::error!(
                module = self.slots[index].id.id(),
                "module panicked while stopping"
            );
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
