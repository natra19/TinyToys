//! The [`Module`] the app drives: the engine on the UI thread, its worker and its timer.

mod real;

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use slint::{Timer, TimerMode};
use tt_core::notes::{Document, NoteColor, NoteId};
use tt_core::settings;
use tt_core::{HotkeyBinding, Module, ModuleContext, ModuleError, ModuleId, Settings, SystemEvent};

use crate::clipboard::Windows;
use crate::engine::{Engine, Io, Options};
use crate::store::{recovery_folder, write_recovery};
use crate::worker::{Files, Thread};
use real::RealDesktop;

pub(crate) const UNDO_DELETE: &str = "undo-delete";
/// Quit, disable and session end wait this long for saves. Windows gives 5 seconds at session
/// end.
const FLUSH_WAIT: Duration = Duration::from_secs(3);
const QUIT_QUESTION: &str = "Some notes aren't saved. Quit anyway?";
const KEPT: &str = "Some notes aren't saved. A copy was kept and returns with Desk Notes.";
const NOT_KEPT: &str = "Some notes aren't saved. Keep TinyToys running and free the disk.";

type RealEngine = Engine<RealDesktop, Thread>;

thread_local! {
    /// Where the worker's replies end up: set while the module runs.
    static ACTIVE: RefCell<Weak<Running>> = const { RefCell::new(Weak::new()) };
}

struct Running {
    context: ModuleContext,
    engine: RefCell<RealEngine>,
    /// Fires when the engine has a save due.
    timer: Timer,
}

impl Running {
    /// Runs `work` on the engine, then sets the timer for what comes next.
    fn run(self: &Rc<Self>, work: impl FnOnce(&mut RealEngine)) {
        let Ok(mut engine) = self.engine.try_borrow_mut() else {
            tracing::warn!("Desk Notes was entered twice");
            return;
        };
        work(&mut engine);
        match engine.next_deadline() {
            Some(at) => {
                let weak = Rc::downgrade(self);
                let after = at.saturating_duration_since(Instant::now());
                self.timer.start(TimerMode::SingleShot, after, move || {
                    if let Some(running) = weak.upgrade() {
                        running.guarded(Engine::tick);
                    }
                });
            }
            None => self.timer.stop(),
        }
    }

    /// For entry points the app does not call itself.
    fn guarded(self: &Rc<Self>, work: impl FnOnce(&mut RealEngine)) {
        let context = self.context.clone();
        context.guard(|| self.run(work));
    }
}

/// Runs what one of the module's own windows reported.
fn dispatch(work: impl FnOnce(&mut RealEngine)) {
    if let Some(running) = ACTIVE.with_borrow(Weak::upgrade) {
        running.guarded(work);
    }
}

/// Handles what the worker reported, on the UI thread.
fn drain() {
    let Some(running) = ACTIVE.with_borrow(Weak::upgrade) else {
        return;
    };
    running.guarded(|engine| {
        while let Some(out) = engine.io.wait(Duration::ZERO) {
            engine.receive(out);
        }
    });
}

fn color(setting: settings::NoteColor) -> NoteColor {
    match setting {
        settings::NoteColor::Straw => NoteColor::Straw,
        settings::NoteColor::Clay => NoteColor::Clay,
        settings::NoteColor::Sage => NoteColor::Sage,
        settings::NoteColor::Mist => NoteColor::Mist,
        settings::NoteColor::Lilac => NoteColor::Lilac,
        settings::NoteColor::Paper => NoteColor::Paper,
    }
}

fn options(settings: &Settings) -> Options {
    let notes = &settings.desk_notes;
    Options {
        color: color(notes.default_color),
        text_size: notes.default_text_size,
        trash_days: u32::from(notes.trash_days),
    }
}

/// The Desk Notes tool.
pub struct DeskNotes {
    /// The app's catalog owns the shortcuts and their labels.
    bindings: fn(&Settings) -> Vec<HotkeyBinding>,
    running: Option<Rc<Running>>,
    /// Text that neither a note nor a recovery copy could take; tried again at each stop and
    /// start, and never dropped while the app runs.
    orphans: Vec<(NoteId, Document)>,
}

impl DeskNotes {
    pub fn new(bindings: fn(&Settings) -> Vec<HotkeyBinding>) -> Self {
        DeskNotes {
            bindings,
            running: None,
            orphans: Vec::new(),
        }
    }

    /// Writes recovery copies; what fails stays in memory.
    fn keep(&mut self, context: &ModuleContext, unsaved: Vec<(NoteId, Document)>) {
        let folder = recovery_folder(context.paths());
        self.orphans.extend(unsaved);
        self.orphans.retain(
            |(id, document)| match write_recovery(&folder, *id, document) {
                Ok(()) => false,
                Err(error) => {
                    tracing::error!(%id, %error, "no recovery copy");
                    true
                }
            },
        );
    }

    fn run(&self, work: impl FnOnce(&mut RealEngine)) {
        if let Some(running) = &self.running {
            running.run(work);
        }
    }
}

impl Module for DeskNotes {
    fn id(&self) -> ModuleId {
        ModuleId::DeskNotes
    }

    fn hotkeys(&self, settings: &Settings) -> Vec<HotkeyBinding> {
        (self.bindings)(settings)
    }

    fn start(&mut self, context: ModuleContext, settings: &Settings) -> Result<(), ModuleError> {
        self.keep(&context, Vec::new());
        let files = Files::new(context.paths().clone(), Windows);
        // Fails only once the event loop is gone, when nothing is left to show.
        let worker = Thread::start(files, || drop(slint::invoke_from_event_loop(drain)))
            .map_err(ModuleError::new)?;
        let desktop = RealDesktop {
            context: context.clone(),
        };
        let running = Rc::new(Running {
            context,
            engine: RefCell::new(Engine::new(desktop, worker, options(settings))),
            timer: Timer::default(),
        });
        ACTIVE.set(Rc::downgrade(&running));
        self.running = Some(running);
        Ok(())
    }

    fn stop(&mut self) {
        let Some(running) = self.running.take() else {
            return;
        };
        ACTIVE.set(Weak::new());
        running.timer.stop();
        let unsaved = match running.engine.try_borrow_mut() {
            Ok(mut engine) => engine.shutdown(FLUSH_WAIT),
            Err(_) => {
                tracing::error!("Desk Notes stopped while busy");
                Vec::new()
            }
        };
        let lost = !unsaved.is_empty();
        self.keep(&running.context, unsaved);
        if lost {
            let text = if self.orphans.is_empty() {
                KEPT
            } else {
                NOT_KEPT
            };
            running.context.show_notice(text);
        }
    }

    fn on_action(&mut self, action: &str) {
        self.run(|engine| match action {
            "new-note" => engine.new_note(),
            "new-checklist" => engine.new_checklist(),
            "note-from-clipboard" => engine.note_from_clipboard(),
            "toggle-notes" => engine.toggle_all(),
            "all-notes" => engine.all_notes(),
            UNDO_DELETE => engine.undo_delete(),
            _ => tracing::warn!(action, "unknown action"),
        });
    }

    fn settings_changed(&mut self, settings: &Settings) {
        self.run(|engine| {
            engine.set_options(options(settings));
            engine.appearance_changed();
        });
    }

    fn on_system_event(&mut self, event: SystemEvent) {
        self.run(|engine| match event {
            SystemEvent::DisplayChanged => engine.display_changed(),
            SystemEvent::SettingsChanged => engine.appearance_changed(),
            SystemEvent::Resumed | SystemEvent::TimeChanged => {}
        });
    }

    fn status(&self) -> String {
        let engine = self
            .running
            .as_ref()
            .and_then(|r| r.engine.try_borrow().ok());
        engine.map_or_else(|| "Ready".to_owned(), |engine| engine.status())
    }

    fn quit_objection(&mut self) -> Option<String> {
        let mut unsaved = !self.orphans.is_empty();
        self.run(|engine| unsaved |= !engine.flush(FLUSH_WAIT).is_empty());
        unsaved.then(|| QUIT_QUESTION.to_owned())
    }
}

#[cfg(test)]
mod tests;
