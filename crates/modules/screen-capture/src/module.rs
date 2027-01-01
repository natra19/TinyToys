//! The [`Module`] the app drives.

mod chrome;
mod engine;
mod front;
mod live;
mod recording;
mod scrolling;
#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::thread::JoinHandle;

use tt_core::settings::ScreenCapture as Stored;
use tt_core::{
    AppPaths, HotkeyBinding, Module, ModuleContext, ModuleError, ModuleId, NoticeAction, Settings,
    SystemEvent, TrayItem,
};

use crate::ocr::Hooks;
use crate::output::{After, Finish, Options};
use crate::overlay::Event;
use crate::record::card::Clip;
use crate::record::ledger::{Ledger, Recovered};
use crate::record::session::{self, Command, Phase};
use crate::record::{self, text};
use crate::scroll::Message;
use crate::shot::Shot;
use engine::{Engine, Output};
use live::Live;

/// The main action: hotkey, tray entry and the page's button.
pub const CAPTURE: &str = "capture-screen";
/// Starts a recording, or stops the one that runs.
pub const RECORD: &str = "record-screen";
/// Takes the window in front at once, without the frozen screen.
pub const CAPTURE_WINDOW: &str = "capture-window";
/// The same from the tray or Quick Access: the window that was in front before them.
pub const CAPTURE_ACTIVE_WINDOW: &str = "capture-active-window";
/// The `Captures` window.
pub const OPEN_LIBRARY: &str = "open-library";
/// In the tray while a recording runs; the app shows its red icon while this is there.
pub const STOP_RECORDING: &str = "stop-recording";
const PAUSE_RECORDING: &str = "pause-recording";
/// The button of the notice about an interrupted recording.
const SHOW_RECOVERED: &str = "show-recovered-recording";
pub const CAPTURE_LAST_REGION: &str = "capture-last-region";
pub const OPEN_CARD: &str = "open-capture-card";
/// The settings page's `Text recognition` rows.
pub const DOWNLOAD_TEXT_ENGINE: &str = "download-text-engine";
pub const REMOVE_TEXT_ENGINE: &str = "remove-text-engine";
pub const SHOW_TEXT_LICENCES: &str = "show-text-engine-licences";
pub const OPEN_LANGUAGE_SETTINGS: &str = "open-language-settings";
const STATUS: &str = "Ready";

thread_local! {
    /// Where events of the threads end up: set while the module runs.
    static ACTIVE: RefCell<Weak<Running>> = const { RefCell::new(Weak::new()) };
    /// Tells the events of one run from those of the run before it.
    static RUNS: Cell<u64> = const { Cell::new(0) };
}

impl Output for After {
    fn finish(&mut self, shot: Shot, finish: Finish) {
        After::finish(self, shot, finish);
    }

    fn open_card(&mut self) {
        After::open_card(self);
    }

    fn set_options(&mut self, options: Options) {
        After::set_options(self, options);
    }

    fn set_appearance(&mut self, appearance: tt_core::Appearance) {
        After::set_appearance(self, appearance);
    }

    fn recorded(&mut self, clip: Clip) {
        After::recorded(self, &clip);
    }

    fn close_trim(&mut self) -> Option<&'static str> {
        After::close_trim(self)
    }

    fn download_text_engine(&mut self) {
        After::download_engine(self);
    }

    fn remove_text_engine(&mut self) -> Result<(), &'static str> {
        After::remove_engine(self)
    }

    fn show_text_licences(&mut self) {
        After::show_licences(self);
    }

    fn open_library(&mut self) {
        After::open_library(self);
    }
}

struct Running {
    context: ModuleContext,
    run: u64,
    engine: RefCell<Engine<Live>>,
    /// What the tray and the Overview show of a recording.
    shown: Cell<Option<Phase>>,
    /// The thread that saves what interrupted recordings left.
    recovery: RefCell<Option<JoinHandle<()>>>,
    /// An interrupted recording that was saved, for its notice's button.
    recovered: RefCell<Option<PathBuf>>,
}

impl Running {
    /// A panic drops what the engine holds on the stack, the frozen screen first of all.
    fn run(&self, work: impl FnOnce(&mut Engine<Live>)) {
        self.context.guard(|| match self.engine.try_borrow_mut() {
            Ok(mut engine) => {
                work(&mut engine);
                let phase = engine.record_phase();
                if self.shown.replace(phase) != phase {
                    self.context.refresh_status();
                }
            }
            Err(_) => tracing::warn!("screen capture was entered twice"),
        });
    }
}

/// Runs on the UI thread; what comes for a run that ended is dropped.
fn deliver(run: u64, capture: u64, event: Event) {
    if let Some(running) = ACTIVE.with_borrow(Weak::upgrade)
        && running.run == run
    {
        running.run(|engine| engine.event(capture, event));
    }
}

/// The captures window, once the windows of the capture are gone.
fn deliver_library(run: u64) {
    if let Some(running) = ACTIVE.with_borrow(Weak::upgrade)
        && running.run == run
    {
        running.run(|engine| engine.output().open_library());
    }
}

/// `Capture now` of the captures window: once that window has left the screen.
fn capture_later(run: u64) {
    slint::Timer::single_shot(std::time::Duration::ZERO, move || {
        if !tt_win::compose::flush(std::time::Duration::from_millis(250)) {
            tracing::debug!("the compositor did not confirm in time");
        }
        if let Some(running) = ACTIVE.with_borrow(Weak::upgrade)
            && running.run == run
        {
            running.run(|engine| {
                if !engine.busy() {
                    engine.capture();
                }
            });
        }
    });
}

/// As [`deliver`], for a recording.
fn deliver_record(run: u64, id: u64, message: session::Message) {
    if let Some(running) = ACTIVE.with_borrow(Weak::upgrade)
        && running.run == run
    {
        running.run(|engine| engine.record_message(id, message));
    }
}

/// What recovering interrupted recordings found, on the UI thread.
fn deliver_recovered(run: u64, found: Recovered) {
    let Some(running) = ACTIVE.with_borrow(Weak::upgrade).filter(|r| r.run == run) else {
        return;
    };
    if let Some(path) = found.kept.into_iter().next_back() {
        *running.recovered.borrow_mut() = Some(path);
        running.context.show_notice_with_action(
            text::INTERRUPTED_KEPT,
            NoticeAction {
                label: "Show folder".to_owned(),
                id: SHOW_RECOVERED,
            },
        );
    }
    if found.unclear {
        running.context.show_notice(text::INTERRUPTED_UNCLEAR);
    }
}

fn recover(run: u64, ledger: Ledger, scraps: Ledger) -> Option<JoinHandle<()>> {
    if ledger.parts().is_empty() && scraps.parts().is_empty() {
        return None;
    }
    let spawned = std::thread::Builder::new()
        .name("tt-record-recover".into())
        .spawn(move || {
            scraps.sweep();
            let found = ledger.recover(tt_win::record::video::recover);
            // Fails only once the event loop is gone: the file is saved all the same.
            drop(slint::invoke_from_event_loop(move || {
                deliver_recovered(run, found);
            }));
        });
    spawned
        .map_err(|error| tracing::warn!(%error, "interrupted recordings wait"))
        .ok()
}

/// As [`deliver`], for a scrolling capture.
fn deliver_scroll(run: u64, capture: u64, message: Message) {
    if let Some(running) = ACTIVE.with_borrow(Weak::upgrade)
        && running.run == run
    {
        running.run(|engine| engine.scroll_message(capture, message));
    }
}

/// `ocr` beside the folder of drag files: under `%LOCALAPPDATA%\TinyToys`, or the data folder.
fn ocr_root(paths: &AppPaths) -> PathBuf {
    paths.capture_temp_dir().with_file_name("ocr")
}

/// What the panel tells the app.
fn hooks(context: &ModuleContext) -> Hooks {
    let remember = context.clone();
    let changed = context.clone();
    Hooks {
        remember: Rc::new(move |tag| {
            remember.edit_settings(move |settings| settings.screen_capture.ocr_language = tag);
        }),
        changed: Rc::new(move || {
            crate::text_state::engine_changed();
            changed.refresh_status();
        }),
    }
}

fn options(stored: &Stored, paths: &AppPaths) -> Options {
    Options {
        screenshots_folder: stored.screenshots_folder.clone(),
        recordings_folder: stored.recordings_folder.clone(),
        show_card: stored.show_card,
        auto_save: stored.auto_save,
        temp: paths.capture_temp_dir(),
        ocr_language: stored.ocr_language.clone(),
        ocr_root: ocr_root(paths),
    }
}

/// The entries of the tray menu in this state of a recording.
fn tray(phase: Option<Phase>) -> Vec<TrayItem> {
    let mut items = Vec::new();
    if let Some(phase @ (Phase::Starting | Phase::Recording | Phase::Paused | Phase::Saving)) =
        phase
    {
        let mut stop = TrayItem::new("Stop recording", STOP_RECORDING);
        stop.enabled = phase != Phase::Saving;
        items.push(stop);
        if matches!(phase, Phase::Recording | Phase::Paused) {
            let label = if phase == Phase::Paused {
                "Resume recording"
            } else {
                "Pause recording"
            };
            items.push(TrayItem::new(label, PAUSE_RECORDING));
        }
    }
    items
}

/// The Screen Capture tool.
pub struct ScreenCaptureModule {
    /// The app's catalog owns the shortcuts and their labels.
    bindings: fn(&Settings) -> Vec<HotkeyBinding>,
    running: Option<Rc<Running>>,
}

impl ScreenCaptureModule {
    pub fn new(bindings: fn(&Settings) -> Vec<HotkeyBinding>) -> Self {
        Self {
            bindings,
            running: None,
        }
    }
}

impl ScreenCaptureModule {
    fn phase(&self) -> Option<Phase> {
        self.running.as_ref().and_then(|r| r.shown.get())
    }
}

impl Module for ScreenCaptureModule {
    fn id(&self) -> ModuleId {
        ModuleId::ScreenCapture
    }

    fn hotkeys(&self, settings: &Settings) -> Vec<HotkeyBinding> {
        (self.bindings)(settings)
    }

    fn start(&mut self, context: ModuleContext, settings: &Settings) -> Result<(), ModuleError> {
        let run = RUNS.get() + 1;
        RUNS.set(run);
        let options = options(&settings.screen_capture, context.paths());
        let output = After::new(options, context.appearance());
        output.set_hooks(hooks(&context));
        let open = context.clone();
        output.on_open_settings(move || open.open_settings(ModuleId::ScreenCapture));
        output.on_capture_now(move || capture_later(run));
        let list = context.paths().capture_temp_dir();
        let ledger = Ledger::new(list.with_file_name("recordings-unfinished.txt"));
        let scraps = record::scraps(&list);
        let env = Live {
            context: context.clone(),
            ledger: ledger.clone(),
            scraps: scraps.clone(),
            run,
            post: deliver,
        };
        let mut engine = Engine::new(env, Box::new(output));
        engine.set_record_settings(record::Settings::of(&settings.screen_capture));
        let running = Rc::new(Running {
            context,
            run,
            engine: RefCell::new(engine),
            shown: Cell::new(None),
            recovery: RefCell::new(recover(run, ledger, scraps)),
            recovered: RefCell::default(),
        });
        ACTIVE.set(Rc::downgrade(&running));
        self.running = Some(running);
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(running) = self.running.take() {
            running.run(|engine| {
                engine.end();
                engine.finish_recording();
            });
            if let Some(thread) = running.recovery.take() {
                // A panic there left nothing to clean up.
                let _ = thread.join();
            }
        }
        ACTIVE.set(Weak::new());
    }

    fn on_action(&mut self, action: &str) {
        let Some(running) = &self.running else {
            return;
        };
        match action {
            CAPTURE => running.run(Engine::capture),
            CAPTURE_LAST_REGION => running.run(Engine::capture_last_region),
            CAPTURE_WINDOW => running.run(|engine| engine.capture_window(false)),
            CAPTURE_ACTIVE_WINDOW => running.run(|engine| engine.capture_window(true)),
            OPEN_CARD => running.run(Engine::open_card),
            OPEN_LIBRARY => running.run(Engine::library),
            DOWNLOAD_TEXT_ENGINE => running.run(|engine| engine.output().download_text_engine()),
            REMOVE_TEXT_ENGINE => {
                let mut failed = None;
                running.run(|engine| failed = engine.output().remove_text_engine().err());
                if let Some(text) = failed {
                    running.context.show_notice(text);
                }
            }
            SHOW_TEXT_LICENCES => running.run(|engine| engine.output().show_text_licences()),
            OPEN_LANGUAGE_SETTINGS => {
                if let Err(error) = tt_win::shell::open_language_settings() {
                    tracing::warn!(%error, "Windows language settings did not open");
                }
            }
            RECORD => running.run(Engine::record),
            STOP_RECORDING => running.run(|engine| engine.record_command(Command::Stop)),
            PAUSE_RECORDING => running.run(|engine| engine.record_command(Command::Pause)),
            SHOW_RECOVERED => {
                if let Some(path) = running.recovered.borrow().as_ref()
                    && let Err(error) = tt_win::shell::reveal_in_explorer(path)
                {
                    tracing::warn!(%error, "the folder was not shown");
                }
            }
            _ => tracing::warn!("unknown screen capture action"),
        }
    }

    fn settings_changed(&mut self, settings: &Settings) {
        if let Some(running) = &self.running {
            let options = options(&settings.screen_capture, running.context.paths());
            let record = record::Settings::of(&settings.screen_capture);
            running.run(|engine| {
                engine.output().set_options(options);
                engine.set_record_settings(record);
            });
        }
    }

    fn on_system_event(&mut self, event: SystemEvent) {
        let Some(running) = &self.running else {
            return;
        };
        match event {
            SystemEvent::DisplayChanged => running.run(Engine::display_changed),
            SystemEvent::SettingsChanged => {
                let appearance = running.context.appearance();
                running.run(|engine| engine.output().set_appearance(appearance));
            }
            SystemEvent::Resumed | SystemEvent::TimeChanged => {}
        }
    }

    fn status(&self) -> String {
        match self.phase() {
            Some(Phase::Paused) => "Recording paused".to_owned(),
            Some(Phase::Counting) | None => STATUS.to_owned(),
            Some(_) => "Recording".to_owned(),
        }
    }

    fn tray_tooltip(&self) -> Option<String> {
        match self.phase()? {
            Phase::Counting => None,
            Phase::Paused => Some("TinyToys: recording paused".to_owned()),
            Phase::Starting | Phase::Recording | Phase::Saving => {
                Some("TinyToys: recording".to_owned())
            }
        }
    }

    fn tray_items(&self) -> Vec<TrayItem> {
        tray(self.phase())
    }
}
