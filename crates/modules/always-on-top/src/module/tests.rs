use std::cell::RefCell;
use std::rc::Rc;

use tt_core::paths::Environment;
use tt_core::{AppHost, AppPaths, Appearance, Notice, Rgb, SettingsEdit};
use tt_win::pins::{BorderStyle, Candidate};

use super::*;

thread_local! {
    /// What the fake pins were asked to do.
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn log(line: String) {
    LOG.with_borrow_mut(|log| log.push(line));
}

fn take() -> Vec<String> {
    LOG.take()
}

pub(super) mod live {
    use tt_core::ModuleError;
    use tt_win::pins::{BorderStyle, PinEvent};

    pub(crate) type Live = super::Fake;

    pub(crate) fn start(
        _: BorderStyle,
        _: impl Fn(PinEvent) + Send + 'static,
    ) -> Result<Live, ModuleError> {
        super::log("start".to_owned());
        Ok(super::Fake)
    }
}

pub(crate) struct Fake;

impl crate::backend::Backend for Fake {
    fn candidate(&self) -> Option<Candidate> {
        Some(Candidate {
            window: 10,
            exe: "editor.exe".to_owned(),
            title: "main.rs".to_owned(),
            topmost: false,
            elevated: false,
            owners: Vec::new(),
        })
    }
    fn pin(&self, window: isize) {
        log(format!("pin {window}"));
    }
    fn unpin(&self, window: isize) {
        log(format!("unpin {window}"));
    }
    fn set_style(&self, style: BorderStyle) {
        log(format!("style {:?}", style.color));
    }
    fn sound(&self) {}
    fn stop(self) {
        log("stop".to_owned());
    }
}

#[derive(Default)]
struct Host {
    dark: Cell<bool>,
}

impl AppHost for Host {
    fn show_notice(&self, _: ModuleId, _: Notice) {}
    fn refresh_status(&self) {}
    fn open_settings(&self, _: ModuleId) {}
    fn edit_settings(&self, _: SettingsEdit) {}
    fn report_failure(&self, _: ModuleId) {}
    fn appearance(&self) -> Appearance {
        Appearance {
            dark: self.dark.get(),
            accent: Rgb(0, 0, 0),
            high_contrast: None,
        }
    }
    fn play_sounds(&self) -> bool {
        false
    }
}

struct Setup {
    module: AlwaysOnTopModule,
    shared: Rc<Shared>,
    host: Rc<Host>,
}

impl Setup {
    fn started() -> Self {
        let shared = Rc::<Shared>::default();
        let module = AlwaysOnTopModule::new(shared.clone(), |_| Vec::new());
        let mut setup = Setup {
            module,
            shared,
            host: Rc::default(),
        };
        setup.start();
        setup
    }

    fn start(&mut self) {
        let environment = Environment {
            data_dir: Some("D:/unused".into()),
            ..Environment::default()
        };
        let paths = AppPaths::resolve(&environment).expect("resolves");
        let context = ModuleContext::new(ModuleId::AlwaysOnTop, self.host.clone(), Rc::new(paths));
        self.module
            .start(context, &Settings::default())
            .expect("starts");
    }
}

fn run_number() -> u64 {
    RUNS.get()
}

fn pinned() -> PinEvent {
    PinEvent::Pinned {
        window: 10,
        border: true,
        title: "main.rs".into(),
    }
}

#[test]
fn events_of_an_earlier_run_are_dropped_after_a_restart() {
    let mut setup = Setup::started();
    let first = run_number();
    setup.module.on_action("pin-toggle");
    setup.module.stop();
    assert_eq!(take(), ["start", "pin 10", "stop"]);
    deliver(first, pinned());
    assert!(setup.shared.list().is_empty());

    setup.start();
    setup.module.on_action("pin-toggle");
    deliver(first, pinned());
    assert!(setup.shared.list().is_empty());
    deliver(run_number(), pinned());
    assert_eq!(setup.shared.list().len(), 1);
    assert_eq!(setup.module.status(), "1 pinned");
    assert_eq!(take(), ["start", "pin 10"]);
}

#[test]
fn a_theme_change_restyles_the_border() {
    let mut setup = Setup::started();
    take();
    setup.host.dark.set(true);
    setup.module.on_system_event(SystemEvent::SettingsChanged);
    setup.module.on_system_event(SystemEvent::DisplayChanged);
    assert_eq!(take(), ["style (216, 157, 151)"]);
}
