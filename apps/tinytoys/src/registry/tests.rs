use std::cell::RefCell;
use std::rc::Rc;

use tt_core::{AppHost, Environment, ModuleError};

use tt_core::SystemEvent;

use super::*;
use crate::host::{HostQueue, Request};

#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) enum Fault {
    #[default]
    None,
    StartFails,
    PanicsOnAction,
    PanicsOnStart,
    PanicsAlways,
    /// Calls the app back from inside `start` and `on_action`.
    CallsBack,
    ObjectsToQuit,
    /// Changes a setting from inside `stop`.
    EditsOnStop,
}

pub(crate) type Log = Rc<RefCell<Vec<String>>>;

pub(crate) struct Fake {
    pub(crate) id: ModuleId,
    pub(crate) fault: Fault,
    pub(crate) log: Log,
    context: Option<ModuleContext>,
}

impl Fake {
    pub(crate) fn boxed(id: ModuleId, fault: Fault, log: &Log) -> Box<dyn Module> {
        Box::new(Self {
            id,
            fault,
            log: log.clone(),
            context: None,
        })
    }

    fn record(&self, what: &str) {
        self.log
            .borrow_mut()
            .push(format!("{} {what}", self.id.id()));
    }

    fn call_back(&self) {
        if let Some(context) = self
            .context
            .as_ref()
            .filter(|_| self.fault == Fault::CallsBack)
        {
            context.show_notice("hello");
            context.refresh_status();
            context.open_settings(self.id);
        }
    }
}

impl Module for Fake {
    fn id(&self) -> ModuleId {
        self.id
    }

    fn hotkeys(&self, settings: &Settings) -> Vec<HotkeyBinding> {
        crate::catalog::bindings(self.id, settings)
    }

    fn start(&mut self, context: ModuleContext, _: &Settings) -> Result<(), ModuleError> {
        assert!(self.fault != Fault::PanicsOnStart, "start");
        if self.fault == Fault::StartFails {
            return Err(ModuleError::new("no"));
        }
        self.context = Some(context);
        self.record("start");
        self.call_back();
        Ok(())
    }

    fn stop(&mut self) {
        assert!(self.fault != Fault::PanicsAlways, "stop");
        let context = self.context.take();
        if let Some(context) = context.filter(|_| self.fault == Fault::EditsOnStop) {
            context.edit_settings(|settings| {
                settings.converter.last_tab = tt_core::settings::ConverterTab::Time;
            });
        }
        self.record("stop");
    }

    fn on_action(&mut self, action: &str) {
        assert!(
            !matches!(self.fault, Fault::PanicsOnAction | Fault::PanicsAlways),
            "action"
        );
        self.record(action);
        self.call_back();
    }

    fn settings_changed(&mut self, _: &Settings) {
        self.record("settings");
    }

    fn on_system_event(&mut self, event: SystemEvent) {
        self.record(&format!("{event:?}"));
    }

    fn status(&self) -> String {
        "fine".to_owned()
    }

    fn quit_objection(&mut self) -> Option<String> {
        (self.fault == Fault::ObjectsToQuit).then(|| "unsaved".to_owned())
    }
}

pub(crate) fn paths() -> Rc<AppPaths> {
    let environment = Environment {
        data_dir: Some("D:/unused".into()),
        ..Environment::default()
    };
    Rc::new(AppPaths::resolve(&environment).expect("resolves"))
}

fn registry(faults: &[(ModuleId, Fault)]) -> (Registry, Log, Rc<HostQueue>) {
    let log = Log::default();
    let host = Rc::new(HostQueue::new(|| {}));
    let modules = faults
        .iter()
        .map(|(id, fault)| Fake::boxed(*id, *fault, &log))
        .collect();
    let registry = Registry::new(modules, host.clone() as Rc<dyn AppHost>, paths());
    (registry, log, host)
}

const AWAKE: ModuleId = ModuleId::Awake;
const COLOR: ModuleId = ModuleId::ColorPicker;

#[test]
fn starts_enabled_modules_and_stops_disabled_ones() {
    let (mut registry, log, _) = registry(&[(AWAKE, Fault::None), (COLOR, Fault::None)]);
    let mut settings = Settings::default();
    settings.set_enabled(COLOR, false);
    registry.sync(&settings);
    assert_eq!(registry.state(AWAKE), ModuleState::Running);
    assert_eq!(registry.state(COLOR), ModuleState::Off);
    assert_eq!(registry.bindings(&settings).len(), 1);

    settings.set_enabled(AWAKE, false);
    registry.sync(&settings);
    assert_eq!(*log.borrow(), ["awake start", "awake stop"]);
    assert_eq!(registry.status(AWAKE), None);
}

#[test]
fn a_panic_fails_only_that_module_and_stops_it() {
    let (mut registry, log, _) = registry(&[(AWAKE, Fault::PanicsOnAction), (COLOR, Fault::None)]);
    registry.sync(&Settings::default());
    registry.on_action(AWAKE, "awake-toggle");
    assert_eq!(registry.state(AWAKE), ModuleState::Failed);
    assert!(registry.take_failed() && !registry.take_failed());
    assert!(log.borrow().contains(&"awake stop".to_owned()));

    registry.on_action(COLOR, "pick-color");
    assert_eq!(registry.state(COLOR), ModuleState::Running);
}

#[test]
fn errors_and_panics_at_start_and_stop_are_contained() {
    for fault in [Fault::StartFails, Fault::PanicsOnStart] {
        let (mut registry, _, _) = registry(&[(AWAKE, fault)]);
        registry.sync(&Settings::default());
        assert_eq!(registry.state(AWAKE), ModuleState::Failed);
    }
    let (mut registry, _, _) = registry(&[(AWAKE, Fault::PanicsAlways)]);
    registry.sync(&Settings::default());
    registry.stop_all();
    assert_eq!(registry.state(AWAKE), ModuleState::Failed);
}

#[test]
fn switching_a_failed_module_off_and_on_retries() {
    let (mut registry, _, _) = registry(&[(AWAKE, Fault::PanicsOnAction)]);
    let mut settings = Settings::default();
    registry.sync(&settings);
    registry.on_action(AWAKE, "awake-toggle");
    registry.sync(&settings);
    assert_eq!(registry.state(AWAKE), ModuleState::Failed);
    settings.set_enabled(AWAKE, false);
    registry.sync(&settings);
    settings.set_enabled(AWAKE, true);
    registry.sync(&settings);
    assert_eq!(registry.state(AWAKE), ModuleState::Running);
}

#[test]
fn calls_back_into_the_app_are_queued() {
    let (mut registry, _, host) = registry(&[(AWAKE, Fault::CallsBack)]);
    registry.sync(&Settings::default());
    assert!(matches!(host.next(), Some(Request::Notice(AWAKE, _))));
    assert!(matches!(host.next(), Some(Request::Refresh)));
    assert!(matches!(host.next(), Some(Request::OpenSettings(AWAKE))));
    assert!(host.next().is_none());
}

#[test]
fn system_events_reach_running_modules_and_a_reported_failure_stops_one() {
    let (mut registry, log, _) = registry(&[(AWAKE, Fault::None), (COLOR, Fault::None)]);
    let settings = Settings::default();
    registry.sync(&settings);
    registry.report_failure(AWAKE);
    assert_eq!(registry.state(AWAKE), ModuleState::Failed);
    registry.system_event(SystemEvent::Resumed);
    let log = log.borrow();
    assert!(log.contains(&"color_picker Resumed".to_owned()));
    assert!(!log.contains(&"awake Resumed".to_owned()));
}

#[test]
fn a_module_that_panicked_while_stopping_can_be_retried() {
    let (mut registry, _, _) = registry(&[(AWAKE, Fault::PanicsAlways)]);
    registry.sync(&Settings::default());
    registry.stop_all();
    registry.retry(AWAKE);
    registry.sync(&Settings::default());
    assert_eq!(registry.state(AWAKE), ModuleState::Running);
}

#[test]
fn a_tool_can_object_to_quitting_even_while_off() {
    let (mut calm, _, _) = registry(&[(ModuleId::Awake, Fault::None)]);
    assert_eq!(calm.quit_objection(), None);

    let (mut registry, _, _) = registry(&[
        (ModuleId::Awake, Fault::None),
        (ModuleId::DeskNotes, Fault::ObjectsToQuit),
    ]);
    assert_eq!(
        registry.quit_objection(),
        Some((ModuleId::DeskNotes, "unsaved".to_owned()))
    );
}
