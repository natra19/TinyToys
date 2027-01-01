//! The UI-thread side: the [`Module`] the app drives, the popup, and what the engine reports.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;

use tt_core::convert::Format;
use tt_core::{HotkeyBinding, Module, ModuleContext, ModuleError, ModuleId, Settings, TrayItem};
use tt_win::focus::Target;

use crate::engine::convert::Converter;
use crate::engine::messages;
use crate::engine::windows::RealDesktop;
use crate::engine::worker::Worker;
use crate::engine::{CopyKind, Engine, Event, Options, PasteSource, PopupGuard, Status};
use crate::popup::{CloseReason, Popup, PopupEvent, PreviewTarget};
use crate::popup_events::PopupUpdate;

const CLEAR: &str = "clear-collection";
const RESTORE: &str = "restore-previous";
const CLIPBOARD_SETTINGS: &str = "ms-settings:clipboard";

thread_local! {
    /// Where the worker's events end up: set while the module runs.
    static ACTIVE: RefCell<Weak<Running>> = const { RefCell::new(Weak::new()) };
}

/// Everything that exists only while the module is started.
struct Running {
    context: ModuleContext,
    options: RefCell<Options>,
    worker: RefCell<Option<Worker<RealDesktop>>>,
    events: mpsc::Receiver<Event>,
    popup: RefCell<Option<Popup>>,
    status: Cell<Status>,
    /// The guard of the paste chosen last, for Esc to call it off.
    paste: RefCell<PopupGuard>,
    /// Number of the newest preview asked for; older ones are not computed.
    preview: Arc<AtomicU64>,
}

type Shared = Rc<RefCell<Option<Rc<Running>>>>;

/// What the settings page may ask of the module.
#[derive(Clone, Default)]
pub struct Handle(Shared);

impl Handle {
    /// Items in the collection while the clipboard still holds it.
    pub fn collected(&self) -> usize {
        self.0
            .borrow()
            .as_ref()
            .map_or(0, |running| running.collected())
    }

    pub fn clear_collection(&self) {
        let running = self.0.borrow().clone();
        if let Some(running) = running {
            running.post(Engine::clear_collection);
        }
    }
}

/// The Advanced Copy tool.
pub struct AdvancedCopy {
    /// The app's catalog owns the shortcuts and their labels.
    bindings: fn(&Settings) -> Vec<HotkeyBinding>,
    running: Shared,
}

impl AdvancedCopy {
    pub fn new(bindings: fn(&Settings) -> Vec<HotkeyBinding>) -> Self {
        Self {
            bindings,
            running: Shared::default(),
        }
    }

    pub fn handle(&self) -> Handle {
        Handle(self.running.clone())
    }

    fn current(&self) -> Option<Rc<Running>> {
        self.running.borrow().clone()
    }
}

impl Module for AdvancedCopy {
    fn id(&self) -> ModuleId {
        ModuleId::AdvancedCopy
    }

    fn hotkeys(&self, settings: &Settings) -> Vec<HotkeyBinding> {
        (self.bindings)(settings)
    }

    fn start(&mut self, context: ModuleContext, settings: &Settings) -> Result<(), ModuleError> {
        let (sender, events) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let desktop = RealDesktop { stop: stop.clone() };
        let temp = context.paths().temp_dir();
        let worker = Worker::start(stop, move || {
            Engine::new(desktop, temp, Converter::default(), move |event| {
                if sender.send(event).is_ok() {
                    // fails only once the event loop is gone, when nothing is left to show
                    let _ = slint::invoke_from_event_loop(drain);
                }
            })
        })
        .map_err(ModuleError::new)?;
        worker.post(Engine::cleanup_temp);
        let running = Rc::new(Running {
            context,
            options: RefCell::new(Options::from_settings(&settings.advanced_copy)),
            worker: RefCell::new(Some(worker)),
            events,
            popup: RefCell::default(),
            status: Cell::default(),
            paste: RefCell::default(),
            preview: Arc::default(),
        });
        ACTIVE.set(Rc::downgrade(&running));
        *self.running.borrow_mut() = Some(running);
        Ok(())
    }

    fn stop(&mut self) {
        let Some(running) = self.running.borrow_mut().take() else {
            return;
        };
        ACTIVE.set(Weak::new());
        running.popup.borrow_mut().take();
        let worker = running.worker.borrow_mut().take();
        if let Some(worker) = worker {
            worker.stop();
        }
    }

    fn on_action(&mut self, action: &str) {
        if let Some(running) = self.current() {
            running.on_action(action);
        }
    }

    fn settings_changed(&mut self, settings: &Settings) {
        if let Some(running) = self.current() {
            *running.options.borrow_mut() = Options::from_settings(&settings.advanced_copy);
        }
    }

    fn status(&self) -> String {
        match self.current().map_or(0, |running| running.collected()) {
            0 => "Ready".to_owned(),
            1 => "1 item collected".to_owned(),
            count => format!("{count} items collected"),
        }
    }

    fn tray_items(&self) -> Vec<TrayItem> {
        let Some(running) = self.current() else {
            return Vec::new();
        };
        let restorable = running.status.get().restore == Some(tt_win::clipboard::sequence_number());
        tray_entries(running.collected(), restorable)
    }
}

/// Only the entries that apply.
fn tray_entries(collected: usize, restorable: bool) -> Vec<TrayItem> {
    let mut items = Vec::new();
    if collected > 0 {
        let unit = if collected == 1 { "item" } else { "items" };
        let label = format!("Clear collection ({collected} {unit})");
        items.push(TrayItem::new(label, CLEAR));
    }
    if restorable {
        items.push(TrayItem::new("Restore previous clipboard", RESTORE));
    }
    items
}

fn format_of(action: &str) -> Option<Format> {
    Some(match action {
        "paste-plain" => Format::PlainText,
        "paste-markdown" => Format::Markdown,
        "paste-json" => Format::Json,
        "paste-no-line-breaks" => Format::NoLineBreaks,
        "paste-txt-file" => Format::TextFile,
        "paste-html-file" => Format::HtmlFile,
        "paste-png-file" => Format::PngFile,
        _ => return None,
    })
}

/// Handles what the worker reported, on the UI thread.
fn drain() {
    let Some(running) = ACTIVE.with_borrow(Weak::upgrade) else {
        return;
    };
    let context = running.context.clone();
    context.guard(|| {
        while let Ok(event) = running.events.try_recv() {
            running.apply(event);
        }
    });
}

impl Running {
    fn collected(&self) -> usize {
        match self.status.get().collected {
            Some((count, at)) if at == tt_win::clipboard::sequence_number() => count,
            _ => 0,
        }
    }

    fn post(&self, job: impl FnOnce(&mut Engine<RealDesktop>) + Send + 'static) {
        if let Some(worker) = self.worker.borrow().as_ref() {
            worker.post(job);
        }
    }

    fn run(&self, job: impl FnOnce(&mut Engine<RealDesktop>) + Send + 'static) {
        if let Some(worker) = self.worker.borrow().as_ref()
            && !worker.run(job)
        {
            tracing::info!("ignored: a paste or copy is under way");
        }
    }

    /// A direct action: pressed during a run, it follows that run.
    fn run_or_wait(&self, job: impl FnOnce(&mut Engine<RealDesktop>) + Send + 'static) {
        if let Some(worker) = self.worker.borrow().as_ref() {
            worker.run_or_wait(job);
        }
    }

    fn on_action(self: &Rc<Self>, action: &str) {
        match action {
            CLEAR => return self.post(Engine::clear_collection),
            RESTORE => return self.run(Engine::restore_previous),
            _ => {}
        }
        // the popup has the keyboard: a hotkey would act on the popup itself
        if self.popup.borrow().is_some() {
            return;
        }
        let target = Target::foreground();
        let options = self.options.borrow().clone();
        if let Some(format) = format_of(action) {
            return self.run_or_wait(move |engine| {
                engine.paste_direct(target, format, &options);
            });
        }
        match action {
            "paste-popup" => self.run(move |engine| engine.open_popup(target, &options)),
            "append-copy" => {
                self.run_or_wait(move |engine| {
                    engine.copy(target, CopyKind::Append, &options);
                });
            }
            "copy-no-line-breaks" => {
                self.run_or_wait(move |engine| {
                    engine.copy(target, CopyKind::NoLineBreaks, &options);
                });
            }
            _ => tracing::warn!(action, "unknown action"),
        }
    }

    fn apply(self: &Rc<Self>, event: Event) {
        match event {
            Event::Notice(text) => self.context.show_notice(text),
            Event::Status(status) => {
                self.status.set(status);
                self.context.refresh_status();
            }
            Event::ClosePopup => drop(self.popup.borrow_mut().take()),
            Event::Popup(update) => self.update_popup(update),
        }
    }

    fn update_popup(self: &Rc<Self>, update: PopupUpdate) {
        if let PopupUpdate::Open(current) = update {
            let weak = Rc::downgrade(self);
            let on_event = move |event| {
                if let Some(running) = weak.upgrade() {
                    let context = running.context.clone();
                    context.guard(|| running.popup_event(event));
                }
            };
            match Popup::open(*current, &self.context.appearance(), on_event) {
                Ok(popup) => *self.popup.borrow_mut() = Some(popup),
                Err(error) => {
                    tracing::error!(%error, "paste popup not opened");
                    self.context.show_notice(messages::NO_POPUP);
                    self.post(Engine::close_popup);
                }
            }
            return;
        }
        let popup = self.popup.borrow();
        let Some(popup) = popup.as_ref() else {
            return;
        };
        match update {
            PopupUpdate::Open(_) => {}
            PopupUpdate::Preview(target, text) => popup.set_preview(&target, text),
            PopupUpdate::History(state) => popup.set_history(state),
            PopupUpdate::ItemFormats(id, formats) => popup.set_item_formats(&id, formats),
            PopupUpdate::ItemRemoved(id) => popup.item_removed(&id),
            PopupUpdate::ItemFailed(id, history) => popup.item_failed(&id, history),
            PopupUpdate::Collected(count) => popup.set_collected(count),
        }
    }

    fn popup_event(&self, event: PopupEvent) {
        match event {
            PopupEvent::PreviewWanted(target) => self.want_preview(target),
            PopupEvent::Paste(target) => {
                let options = self.options.borrow().clone();
                let choice = match target {
                    PreviewTarget::Current(format) => PasteSource::Current(format),
                    PreviewTarget::Item { id, format } => PasteSource::History { id, format },
                };
                let guard = PopupGuard {
                    window: self.popup.borrow().as_ref().and_then(Popup::window_id),
                    cancelled: Arc::default(),
                };
                self.paste.replace(guard.clone());
                self.run(move |engine| engine.paste_from_popup(choice, guard, &options));
            }
            PopupEvent::HistoryOpened => self.post(Engine::history),
            PopupEvent::ItemOpened(id) => self.post(move |engine| engine.item_formats(&id)),
            PopupEvent::ClearCollection => self.post(Engine::clear_collection),
            PopupEvent::OpenClipboardSettings => {
                open_clipboard_settings();
                self.close_popup();
            }
            PopupEvent::OpenAppSettings => {
                self.call_off_paste();
                self.close_popup();
                self.context.open_settings(ModuleId::AdvancedCopy);
            }
            PopupEvent::Closed(CloseReason::NoFocus) => {
                self.context.show_notice(messages::NO_POPUP);
                self.call_off_paste();
                self.close_popup();
            }
            PopupEvent::Closed(CloseReason::Escape) => {
                self.call_off_paste();
                self.close_popup();
            }
            // whether a pending paste goes ahead depends on where the focus went
            PopupEvent::Closed(CloseReason::FocusLost) => self.close_popup(),
        }
    }

    fn call_off_paste(&self) {
        self.paste.borrow().cancelled.store(true, Ordering::SeqCst);
    }

    /// A paste already posted runs first and takes the session with it.
    fn close_popup(&self) {
        // the popup is calling: it is dropped after this call returns
        let popup = self.popup.borrow_mut().take();
        if let Some(popup) = popup {
            slint::Timer::single_shot(std::time::Duration::ZERO, move || drop(popup));
        }
        self.post(Engine::close_popup);
    }

    fn want_preview(&self, target: PreviewTarget) {
        let number = self.preview.fetch_add(1, Ordering::SeqCst) + 1;
        let newest = self.preview.clone();
        self.post(move |engine| {
            if newest.load(Ordering::SeqCst) == number {
                engine.preview(target);
            }
        });
    }
}

fn open_clipboard_settings() {
    let opened = std::process::Command::new("explorer.exe")
        .arg(CLIPBOARD_SETTINGS)
        .spawn();
    if let Err(error) = opened {
        tracing::warn!(%error, "clipboard settings not opened");
    }
}

#[cfg(test)]
mod tests;
