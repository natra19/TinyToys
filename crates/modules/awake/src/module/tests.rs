//! The module with a fake power request, clocks and timer.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use tt_core::paths::Environment;
use tt_core::settings::TimeOfDay;
use tt_core::{AppHost, AppPaths, Appearance, Notice, Rgb, SettingsEdit};

use super::*;

/// 2026-12-26 00:00 UTC, which is also the local zone of the fake.
const MIDNIGHT: u64 = 1_798_243_200;

#[derive(Default)]
struct World {
    log: Vec<String>,
    edits: Vec<SettingsEdit>,
    boot_ms: u64,
    utc: u64,
    requests: u32,
    refuse_system: bool,
    refuse_screen: bool,
    alarm: Option<(Duration, Box<dyn FnMut()>)>,
}

thread_local! {
    static WORLD: RefCell<World> = RefCell::default();
}

fn world<T>(run: impl FnOnce(&mut World) -> T) -> T {
    WORLD.with_borrow_mut(run)
}

fn log(line: impl Into<String>) {
    let line = line.into();
    world(|world| world.log.push(line));
}

fn take() -> Vec<String> {
    world(|world| std::mem::take(&mut world.log))
}

pub(super) mod live {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use tt_core::convert::LocalTime;

    pub(crate) use crate::live::Hold;

    pub(crate) struct Held(u32);

    impl Drop for Held {
        fn drop(&mut self) {
            super::log(format!("release {}", self.0));
        }
    }

    pub(crate) fn hold(screen: bool) -> Hold<Held> {
        let (number, refuse_system, refuse_screen) = super::world(|world| {
            world.requests += 1;
            (world.requests, world.refuse_system, world.refuse_screen)
        });
        if refuse_system {
            return Hold::Failed;
        }
        let kinds = match screen && !refuse_screen {
            true => "system+screen",
            false => "system",
        };
        super::log(format!("hold {number} {kinds}"));
        match screen && refuse_screen {
            true => Hold::NoScreen(Held(number)),
            false => Hold::Full(Held(number)),
        }
    }

    pub(crate) fn boot_ms() -> u64 {
        super::world(|world| world.boot_ms)
    }

    pub(crate) fn utc() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(super::world(|world| world.utc))
    }

    pub(crate) fn local(time: SystemTime) -> Option<LocalTime> {
        let since = time.duration_since(UNIX_EPOCH).ok()?.as_secs();
        // from 1 December: a time of day is also looked up a day before now
        let of = since.checked_sub(super::MIDNIGHT - 25 * 86_400)?;
        Some(LocalTime {
            year: 2026,
            month: 12,
            day: 1 + u8::try_from(of / 86_400).ok()?,
            hour: (of / 3600 % 24) as u8,
            minute: (of / 60 % 60) as u8,
            second: (of % 60) as u8,
        })
    }

    #[derive(Default)]
    pub(crate) struct Alarm(());

    impl Alarm {
        pub(crate) fn set(&self, after: Duration, run: impl FnMut() + 'static) {
            super::world(|world| world.alarm = Some((after, Box::new(run))));
        }

        pub(crate) fn cancel(&self) {
            super::world(|world| world.alarm = None);
        }
    }
}

struct Host;

impl AppHost for Host {
    fn show_notice(&self, _: ModuleId, notice: Notice) {
        log(format!("notice {}", notice.text));
    }
    fn refresh_status(&self) {}
    fn open_settings(&self, _: ModuleId) {}
    fn edit_settings(&self, edit: SettingsEdit) {
        world(|world| world.edits.push(edit));
    }
    fn report_failure(&self, _: ModuleId) {}
    fn appearance(&self) -> Appearance {
        Appearance {
            dark: false,
            accent: Rgb(0, 0, 0),
            high_contrast: None,
        }
    }
    fn play_sounds(&self) -> bool {
        false
    }
}

struct Setup {
    module: AwakeModule,
    shared: Rc<Shared>,
    settings: Settings,
}

impl Setup {
    /// Started at 12:00.
    fn started() -> Self {
        WORLD.set(World {
            boot_ms: 5_000,
            utc: MIDNIGHT + 12 * 3600,
            ..World::default()
        });
        let shared = Rc::<Shared>::default();
        let mut setup = Self {
            module: AwakeModule::new(shared.clone(), |_| Vec::new()),
            shared,
            settings: Settings::default(),
        };
        setup.start();
        setup
    }

    fn start(&mut self) {
        let environment = Environment {
            data_dir: Some("D:/unused".into()),
            ..Environment::default()
        };
        let paths = AppPaths::resolve(&environment).expect("paths");
        let context = ModuleContext::new(ModuleId::Awake, Rc::new(Host), Rc::new(paths));
        self.module.start(context, &self.settings).expect("start");
    }

    fn choose(&mut self, mode: Mode) {
        self.shared.choose(mode);
        self.save();
    }

    fn act(&mut self, action: &str) {
        self.module.on_action(action);
        self.save();
    }

    /// What the app does with the edits, and the settings change that follows.
    fn save(&mut self) {
        for edit in world(|world| std::mem::take(&mut world.edits)) {
            edit(&mut self.settings);
            self.module.settings_changed(&self.settings);
        }
    }

    fn view(&self) -> View {
        self.shared.view()
    }
}

/// Both clocks move on, as they do during sleep too.
fn pass(seconds: u64) {
    world(|world| {
        world.boot_ms += seconds * 1000;
        world.utc += seconds;
    });
}

/// The wall clock is set; the boot clock does not notice.
fn set_clock(seconds_of_day: u64) {
    world(|world| world.utc = MIDNIGHT + seconds_of_day);
}

fn wait() -> Option<Duration> {
    world(|world| world.alarm.as_ref().map(|(after, _)| *after))
}

fn fire() {
    let (_, mut run) = world(|world| world.alarm.take()).expect("an alarm is set");
    run();
}

fn minutes(minutes: u64) -> Option<Duration> {
    Some(Duration::from_secs(minutes * 60))
}

fn until(hour: u8) -> Mode {
    Mode::Until {
        time: TimeOfDay::new(hour, 0).expect("time"),
    }
}

#[test]
fn it_starts_off_and_holds_nothing() {
    let setup = Setup::started();
    assert_eq!(take(), Vec::<String>::new());
    assert_eq!(wait(), None);
    assert_eq!(setup.module.status(), "Off");
    assert!(!setup.module.is_active());
    assert_eq!(setup.module.tray_tooltip(), None);
}

#[test]
fn each_mode_holds_a_request_until_off() {
    let mut setup = Setup::started();
    setup.choose(Mode::Indefinite);
    assert_eq!(take(), ["hold 1 system+screen"]);
    assert_eq!(wait(), None);
    assert_eq!(setup.module.status(), "Keeping awake");
    assert!(setup.module.is_active());

    setup.choose(Mode::For { minutes: 30 });
    assert_eq!(take(), ["hold 2 system+screen", "release 1"]);
    assert_eq!(wait(), minutes(30));
    assert_eq!(setup.module.status(), "Keeping awake, 30 min left");
    assert!(setup.view().counting);

    setup.choose(until(18));
    assert_eq!(take(), ["hold 3 system+screen", "release 2"]);
    assert_eq!(wait(), minutes(360));
    assert_eq!(setup.module.status(), "Keeping awake until 18:00");

    setup.choose(Mode::Off);
    assert_eq!(take(), ["release 3"]);
    assert_eq!(wait(), None);
    assert_eq!(setup.view().line, "Off");
}

#[test]
fn a_duration_ends_with_release_and_then_the_notice() {
    let mut setup = Setup::started();
    setup.choose(Mode::For { minutes: 1 });
    take();
    pass(60);
    fire();
    assert_eq!(take(), ["release 1", "notice Awake ended"]);
    assert_eq!(wait(), None);
    assert_eq!(setup.module.status(), "Off");
}

#[test]
fn an_alarm_that_fires_early_waits_again() {
    let mut setup = Setup::started();
    setup.choose(Mode::For { minutes: 1 });
    take();
    pass(59);
    fire();
    assert_eq!(wait(), Some(Duration::from_secs(1)));
    assert!(take().is_empty() && setup.module.is_active());
}

#[test]
fn resume_sets_the_request_again_or_ends() {
    let mut setup = Setup::started();
    setup.choose(Mode::For { minutes: 30 });
    take();
    pass(600);
    setup.module.on_system_event(SystemEvent::Resumed);
    assert_eq!(take(), ["hold 2 system+screen", "release 1"]);
    assert_eq!(wait(), minutes(20));
    pass(1200);
    setup.module.on_system_event(SystemEvent::Resumed);
    assert_eq!(take(), ["release 2", "notice Awake ended"]);
    setup.module.on_system_event(SystemEvent::Resumed);
    assert!(take().is_empty(), "nothing to set again while off");
}

#[test]
fn a_clock_change_moves_only_the_wait_for_a_time() {
    let mut setup = Setup::started();
    setup.choose(Mode::For { minutes: 30 });
    set_clock(20 * 3600);
    setup.module.on_system_event(SystemEvent::TimeChanged);
    assert_eq!(wait(), minutes(30));

    set_clock(12 * 3600);
    setup.choose(until(13));
    take();
    set_clock(10 * 3600);
    setup.module.on_system_event(SystemEvent::TimeChanged);
    assert_eq!(wait(), minutes(180));
    set_clock(14 * 3600);
    setup.module.on_system_event(SystemEvent::TimeChanged);
    assert_eq!(take(), ["release 2", "notice Awake ended"]);
}

#[test]
fn the_screen_option_replaces_the_request_and_keeps_the_end() {
    let mut setup = Setup::started();
    setup.choose(Mode::For { minutes: 30 });
    take();
    pass(600);
    setup.settings.awake.keep_screen_on = false;
    setup.module.settings_changed(&setup.settings);
    assert_eq!(take(), ["hold 2 system", "release 1"]);
    assert_eq!(wait(), minutes(20));
    pass(60);
    setup.module.settings_changed(&setup.settings);
    assert!(take().is_empty());
    assert_eq!(setup.module.status(), "Keeping awake, 19 min left");
}

#[test]
fn a_refused_request_leaves_it_off_and_says_so() {
    let mut setup = Setup::started();
    setup.choose(Mode::Indefinite);
    take();
    world(|world| world.refuse_system = true);
    setup.choose(Mode::For { minutes: 30 });
    assert_eq!(
        take(),
        ["release 1", "notice Couldn't keep the computer awake."]
    );
    assert_eq!(setup.module.status(), "Off");
    assert_eq!(wait(), None);
}

#[test]
fn a_refused_screen_request_keeps_the_system_request() {
    let mut setup = Setup::started();
    world(|world| world.refuse_screen = true);
    setup.choose(Mode::Indefinite);
    assert_eq!(
        take(),
        ["hold 1 system", "notice Couldn't keep the screen on."]
    );
    assert!(setup.module.is_active());
}

#[test]
fn the_toggle_turns_off_or_on_with_the_last_mode() {
    let mut setup = Setup::started();
    setup.act("awake-toggle");
    assert_eq!(setup.view().mode, Mode::Indefinite);
    setup.act("awake-toggle");
    assert_eq!(setup.view().mode, Mode::Off);
    setup.choose(Mode::For { minutes: 120 });
    setup.choose(Mode::Off);
    setup.act("awake-toggle");
    assert_eq!(setup.view().mode, Mode::For { minutes: 120 });
    setup.choose(until(18));
    setup.act("awake-toggle");
    setup.act("awake-toggle");
    assert_eq!(setup.view().mode, until(18));
}

#[test]
fn the_choices_are_remembered() {
    let mut setup = Setup::started();
    setup.choose(until(17));
    setup.choose(Mode::For { minutes: 45 });
    setup.choose(Mode::Off);
    let awake = &setup.settings.awake;
    assert_eq!(awake.last_mode, AwakeMode::Duration);
    assert_eq!(awake.duration_minutes, 45);
    assert_eq!(awake.until_time.to_string(), "17:00");
}

#[test]
fn stop_releases_and_the_next_start_is_off() {
    let mut setup = Setup::started();
    setup.choose(until(18));
    take();
    setup.module.stop();
    assert_eq!(take(), ["release 1"]);
    assert_eq!(wait(), None);
    setup.shared.choose(Mode::Indefinite);
    assert!(take().is_empty(), "nothing happens while the tool is off");
    setup.start();
    assert_eq!(setup.view().mode, Mode::Off);
    assert!(take().is_empty());
}

#[test]
fn the_tooltip_shows_the_end() {
    let mut setup = Setup::started();
    setup.choose(Mode::For { minutes: 30 });
    assert_eq!(
        setup.module.tray_tooltip().as_deref(),
        Some("Keeping awake until 12:30")
    );
    setup.choose(Mode::Indefinite);
    assert_eq!(
        setup.module.tray_tooltip().as_deref(),
        Some("Keeping awake")
    );
}

#[test]
fn a_refused_screen_is_not_reported_again_after_sleep() {
    let mut setup = Setup::started();
    world(|world| world.refuse_screen = true);
    setup.choose(Mode::Indefinite);
    take();
    setup.module.on_system_event(SystemEvent::Resumed);
    assert_eq!(take(), ["hold 2 system", "release 1"]);
}
