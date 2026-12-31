use std::cell::RefCell;
use std::rc::Rc;

use tt_core::paths::Environment;
use tt_core::{AppHost, AppPaths, Appearance, ModuleId, Notice, Rgb, SettingsEdit};

use super::*;

/// What the app and Windows were asked to do, in order.
type Log = Rc<RefCell<Vec<String>>>;

struct Host {
    log: Log,
    sounds: bool,
}

impl AppHost for Host {
    fn show_notice(&self, _: ModuleId, notice: Notice) {
        self.log
            .borrow_mut()
            .push(format!("notice {}", notice.text));
    }
    fn refresh_status(&self) {}
    fn open_settings(&self, _: ModuleId) {}
    fn edit_settings(&self, _: SettingsEdit) {}
    fn report_failure(&self, _: ModuleId) {}
    fn appearance(&self) -> Appearance {
        Appearance {
            dark: false,
            accent: Rgb(0, 0, 0),
            high_contrast: None,
        }
    }
    fn play_sounds(&self) -> bool {
        self.sounds
    }
}

struct Fake {
    log: Log,
    candidate: Rc<RefCell<Option<Candidate>>>,
}

impl Backend for Fake {
    fn candidate(&self) -> Option<Candidate> {
        self.candidate.borrow().as_ref().map(|c| Candidate {
            window: c.window,
            exe: c.exe.clone(),
            title: c.title.clone(),
            topmost: c.topmost,
            elevated: c.elevated,
            owners: c.owners.clone(),
        })
    }
    fn pin(&self, window: isize) {
        self.log.borrow_mut().push(format!("pin {window}"));
    }
    fn unpin(&self, window: isize) {
        self.log.borrow_mut().push(format!("unpin {window}"));
    }
    fn set_style(&self, style: BorderStyle) {
        self.log
            .borrow_mut()
            .push(format!("style {}", style.thickness));
    }
    fn sound(&self) {
        self.log.borrow_mut().push("sound".to_owned());
    }
    fn stop(self) {
        self.log.borrow_mut().push("stop".to_owned());
    }
}

struct Setup {
    engine: Engine<Fake>,
    log: Log,
    candidate: Rc<RefCell<Option<Candidate>>>,
}

impl Setup {
    fn new(general_sounds: bool) -> Self {
        let log = Log::default();
        let host = Host {
            log: log.clone(),
            sounds: general_sounds,
        };
        let environment = Environment {
            data_dir: Some("D:/unused".into()),
            ..Environment::default()
        };
        let paths = AppPaths::resolve(&environment).expect("resolves");
        let context = ModuleContext::new(ModuleId::AlwaysOnTop, Rc::new(host), Rc::new(paths));
        let candidate = Rc::new(RefCell::new(Some(window(10, "editor.exe", "main.rs"))));
        let backend = Fake {
            log: log.clone(),
            candidate: candidate.clone(),
        };
        Setup {
            engine: Engine::new(context, backend, options(&[])),
            log,
            candidate,
        }
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.borrow_mut())
    }

    /// Presses the hotkey and confirms the pin.
    fn pin(&mut self) {
        self.engine.toggle();
        let window = self.candidate.borrow().as_ref().expect("window").window;
        self.engine.event(PinEvent::Pinned {
            window,
            border: true,
            title: "main.rs".into(),
        });
        self.take();
    }

    fn unpinned(&mut self, window: isize) {
        self.engine.event(PinEvent::Unpinned {
            window,
            reason: UnpinReason::Asked,
        });
    }
}

fn window(window: isize, exe: &str, title: &str) -> Candidate {
    Candidate {
        window,
        exe: exe.to_owned(),
        title: title.to_owned(),
        topmost: false,
        elevated: false,
        owners: Vec::new(),
    }
}

fn options(excluded: &[&str]) -> Options {
    Options {
        style: BorderStyle {
            show: true,
            color: (1, 2, 3),
            thickness: 2,
        },
        play_sound: true,
        excluded: excluded.iter().map(|name| (*name).to_owned()).collect(),
    }
}

#[test]
fn a_pin_is_announced_and_listed_once_confirmed() {
    let mut setup = Setup::new(true);
    setup.engine.toggle();
    assert_eq!(setup.take(), ["pin 10"]);
    assert!(setup.engine.list().is_empty());
    setup.engine.event(PinEvent::Pinned {
        window: 10,
        border: true,
        title: "main.rs".into(),
    });
    assert_eq!(setup.take(), ["notice Pinned: main.rs", "sound"]);
    let listed = setup.engine.list();
    assert_eq!((listed[0].app.as_str(), listed[0].window), ("editor", 10));
}

#[test]
fn no_sound_when_general_sounds_or_the_switch_are_off() {
    let mut setup = Setup::new(false);
    setup.engine.toggle();
    setup.take();
    setup.engine.event(PinEvent::Pinned {
        window: 10,
        border: true,
        title: "main.rs".into(),
    });
    assert_eq!(setup.take(), ["notice Pinned: main.rs"]);

    let mut setup = Setup::new(true);
    setup.engine.set_options(Options {
        play_sound: false,
        ..options(&[])
    });
    setup.engine.toggle();
    setup.take();
    setup.engine.event(PinEvent::Pinned {
        window: 10,
        border: false,
        title: "main.rs".into(),
    });
    assert_eq!(setup.take(), ["notice Pinned without a border."]);
}

#[test]
fn refusals_say_why_and_touch_nothing() {
    let cases = [
        (None, "No window to pin."),
        (
            Some(window(1, "Taskmgr.exe", "t")),
            "Taskmgr.exe is excluded.",
        ),
        (
            Some(Candidate {
                elevated: true,
                ..window(1, "a.exe", "t")
            }),
            "Can't pin an administrator window.",
        ),
        (
            Some(Candidate {
                topmost: true,
                ..window(1, "a.exe", "t")
            }),
            "This window is already on top.",
        ),
    ];
    for (candidate, message) in cases {
        let mut setup = Setup::new(true);
        setup.engine.set_options(options(&["taskmgr.exe"]));
        setup.take();
        *setup.candidate.borrow_mut() = candidate;
        setup.engine.toggle();
        assert_eq!(setup.take(), [format!("notice {message}")]);
    }
}

#[test]
fn a_second_press_while_pending_takes_the_pin_back() {
    let mut setup = Setup::new(true);
    setup.engine.toggle();
    setup.engine.toggle();
    assert_eq!(setup.take(), ["pin 10", "unpin 10"]);
    setup.engine.event(PinEvent::Pinned {
        window: 10,
        border: true,
        title: "main.rs".into(),
    });
    setup.unpinned(10);
    assert!(setup.take().is_empty());
    assert!(setup.engine.list().is_empty());
}

#[test]
fn a_third_press_pins_again_after_the_unpin_is_answered() {
    let mut setup = Setup::new(true);
    setup.pin();
    setup.engine.toggle();
    setup.engine.toggle();
    assert_eq!(setup.take(), ["unpin 10"]);
    setup.unpinned(10);
    assert_eq!(setup.take(), ["pin 10"]);
}

#[test]
fn a_failed_pin_is_reported_unless_taken_back() {
    let mut setup = Setup::new(true);
    setup.engine.toggle();
    setup.take();
    setup.engine.event(PinEvent::PinFailed { window: 10 });
    assert_eq!(setup.take(), ["notice Couldn't pin this window."]);

    setup.engine.toggle();
    setup.engine.toggle();
    setup.take();
    setup.engine.event(PinEvent::PinFailed { window: 10 });
    assert!(setup.take().is_empty());
}

#[test]
fn the_title_of_the_answer_wins_over_the_one_at_the_key_press() {
    let mut setup = Setup::new(true);
    setup.engine.toggle();
    setup.engine.event(PinEvent::Pinned {
        window: 10,
        border: true,
        title: "lib.rs".into(),
    });
    assert_eq!(setup.engine.list()[0].title, "lib.rs");
    assert!(setup.take().contains(&"notice Pinned: lib.rs".to_owned()));
}

#[test]
fn the_list_follows_titles_and_windows_that_go_away() {
    let mut setup = Setup::new(true);
    setup.pin();
    setup.engine.event(PinEvent::TitleChanged {
        window: 10,
        title: "lib.rs".to_owned(),
    });
    assert_eq!(setup.engine.list()[0].title, "lib.rs");
    setup.engine.event(PinEvent::Unpinned {
        window: 10,
        reason: UnpinReason::Gone,
    });
    assert!(setup.engine.list().is_empty());
    assert!(setup.take().is_empty());
}

#[test]
fn unpin_all_and_new_exclusions_unpin() {
    let mut setup = Setup::new(true);
    setup.pin();
    *setup.candidate.borrow_mut() = Some(window(20, "other.exe", "o"));
    setup.pin();
    setup.engine.set_options(options(&["OTHER.EXE"]));
    assert_eq!(setup.take(), ["style 2", "unpin 20"]);
    setup.engine.unpin_all();
    assert_eq!(setup.take(), ["unpin 10"]);
}

#[test]
fn leftovers_are_reported_only_when_there_were_some() {
    let mut setup = Setup::new(true);
    setup.engine.event(PinEvent::LeftoversUnpinned { count: 0 });
    assert!(setup.take().is_empty());
    setup.engine.event(PinEvent::LeftoversUnpinned { count: 2 });
    assert_eq!(
        setup.take(),
        ["notice Unpinned windows left over from last time."]
    );
}

#[test]
fn nothing_happens_after_stop() {
    let mut setup = Setup::new(true);
    setup.pin();
    setup.engine.stop();
    assert_eq!(setup.take(), ["stop"]);
    setup.engine.toggle();
    setup.engine.event(PinEvent::LeftoversUnpinned { count: 1 });
    assert!(setup.take().is_empty());
    assert!(setup.engine.list().is_empty());
}
