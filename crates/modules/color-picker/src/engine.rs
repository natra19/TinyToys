//! What a pick, its events and the page's requests do.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::Timer;
use tt_core::color::format;
use tt_core::color::loupe::{DEFAULT_ZOOM, zoom};
use tt_core::settings::{AfterPick, ColorPicker};
use tt_core::{ModuleContext, ModuleId, Rgb};
use tt_win::screen_pick::{Cancel, Fail, PickEvent};
use tt_win::window_style::Point;

use crate::details::{Command, Details};
use crate::history::{Change, History};
use crate::live::{Copier, Pick, cancel_pick};
use crate::loupe::{Frame, Loupe};

pub(crate) const COPY_FAILED: &str = "Clipboard is busy. Try again.";
pub(crate) const NO_CAPTURE: &str = "Couldn't capture the screen.";
pub(crate) const NO_PICKER: &str = "Couldn't start the color picker.";
pub(crate) const DISPLAY_CHANGED: &str = "Display changed. Pick again.";
pub(crate) const NOT_SAVED: &str = "Couldn't save recent colors.";
/// Longer than a notice stays, so that "Copied" is seen before the warning replaces it.
const WARN_AFTER: Duration = Duration::from_millis(3200);

/// Starts the picking thread; its events come back through the module with this number.
pub(crate) type Start = Box<dyn Fn(u64) -> Option<Pick>>;
/// What the Color details window asks for, delivered back through the module.
pub(crate) type DetailsCommands = Rc<dyn Fn(Command)>;

struct Picking {
    serial: u64,
    handle: Pick,
    cells: usize,
    frame: Option<Frame>,
    loupe: Option<Loupe>,
    /// Asked to end: a move already on its way shows nothing.
    cancelling: bool,
}

pub(crate) struct Engine {
    context: ModuleContext,
    history: Rc<RefCell<History>>,
    settings: ColorPicker,
    copier: Copier,
    start: Start,
    commands: DetailsCommands,
    picking: Option<Picking>,
    serial: u64,
    details: Option<Details>,
    /// A save failed and the user was told; told again only after one that worked.
    told_unsaved: bool,
    warning: Timer,
    /// A warning that waits for the pick under way to end.
    warning_held: bool,
}

impl Engine {
    pub(crate) fn new(
        context: ModuleContext,
        history: Rc<RefCell<History>>,
        settings: ColorPicker,
        copier: Copier,
        start: Start,
        commands: DetailsCommands,
    ) -> Self {
        let mut engine = Self {
            context,
            history,
            settings,
            copier,
            start,
            commands,
            picking: None,
            serial: 0,
            details: None,
            told_unsaved: false,
            warning: Timer::default(),
            warning_held: false,
        };
        engine.trim();
        engine
    }

    /// Starts a pick, or cancels the one under way.
    pub(crate) fn toggle(&mut self) {
        if let Some(picking) = &mut self.picking {
            picking.loupe = None;
            picking.cancelling = true;
            cancel_pick(&picking.handle);
            return;
        }
        self.details = None;
        // a notice over the frozen picture would hide pixels and take the click
        if self.warning.running() {
            self.warning.stop();
            self.warning_held = true;
        }
        self.serial += 1;
        match (self.start)(self.serial) {
            Some(handle) => {
                self.picking = Some(Picking {
                    serial: self.serial,
                    handle,
                    cells: DEFAULT_ZOOM,
                    frame: None,
                    loupe: None,
                    cancelling: false,
                });
            }
            None => {
                self.context.show_notice(NO_PICKER);
                self.release_warning();
            }
        }
    }

    /// An event of the pick with this number; those of an older one are dropped.
    pub(crate) fn event(&mut self, serial: u64, event: PickEvent) {
        if self.picking.as_ref().is_none_or(|p| p.serial != serial) {
            return;
        }
        match event {
            PickEvent::Ready { .. } => {}
            PickEvent::Moved {
                at,
                monitor,
                pixels,
            } => self.moved(Frame {
                at,
                monitor,
                pixels,
            }),
            PickEvent::Zoom(steps) => {
                if let Some(picking) = &mut self.picking {
                    picking.cells = zoom(picking.cells, steps);
                    if let Some(frame) = picking.frame {
                        self.moved(frame);
                    }
                }
            }
            PickEvent::Picked { at, color } => {
                self.picking = None;
                self.picked(at, color);
            }
            PickEvent::Cancelled(cancel) => {
                self.picking = None;
                if cancel == Cancel::DisplayChanged {
                    self.context.show_notice(DISPLAY_CHANGED);
                }
            }
            PickEvent::Failed(fail) => {
                self.picking = None;
                self.context.show_notice(match fail {
                    Fail::Capture => NO_CAPTURE,
                    Fail::Overlay => NO_PICKER,
                });
            }
        }
        if self.picking.is_none() {
            self.release_warning();
        }
    }

    fn moved(&mut self, frame: Frame) {
        let format = self.settings.format;
        let Some(picking) = self.picking.as_mut().filter(|p| !p.cancelling) else {
            return;
        };
        picking.frame = Some(frame);
        if picking.loupe.is_none() {
            picking.loupe = Loupe::new(&self.context.appearance())
                .inspect_err(|error| tracing::warn!(%error, "no magnifier"))
                .ok();
        }
        if let Some(loupe) = &picking.loupe
            && let Err(error) = loupe.show(&frame, picking.cells, format)
        {
            tracing::warn!(%error, "magnifier not shown");
        }
    }

    fn picked(&mut self, at: Point, color: Rgb) {
        let limit = usize::from(self.settings.history_size);
        let change = self.history.borrow_mut().add(color, limit);
        if self.worth_telling(change) {
            self.warn_later();
        }
        self.copy(format(color, self.settings.format));
        if self.settings.after_pick == AfterPick::Details {
            self.open_details(at, color);
        }
        self.context.refresh_status();
    }

    fn warn_later(&self) {
        let context = self.context.clone();
        self.warning
            .start(slint::TimerMode::SingleShot, WARN_AFTER, move || {
                context.guard(|| context.show_notice(NOT_SAVED));
            });
    }

    fn release_warning(&mut self) {
        if std::mem::take(&mut self.warning_held) {
            self.warn_later();
        }
    }

    /// True for the first save that fails since one that worked.
    fn worth_telling(&mut self, change: Change) -> bool {
        match change {
            Change::Unchanged => false,
            Change::Saved => {
                self.told_unsaved = false;
                false
            }
            Change::NotSaved => !std::mem::replace(&mut self.told_unsaved, true),
        }
    }

    fn open_details(&mut self, at: Point, color: Rgb) {
        let appearance = self.context.appearance();
        let commands = self.commands.clone();
        let opened = Details::new(color, &appearance, move |command| commands(command))
            .and_then(|mut details| details.show(Some(at), &appearance).map(|()| details));
        match opened {
            Ok(details) => self.details = Some(details),
            Err(error) => tracing::warn!(%error, "Color details not shown"),
        }
    }

    pub(crate) fn command(&mut self, command: Command) {
        match command {
            Command::Copy(code) => self.copy(code),
            Command::OpenSettings => self.context.open_settings(ModuleId::ColorPicker),
            Command::Close => self.details = None,
        }
    }

    pub(crate) fn copy(&mut self, code: String) {
        self.copier.copy(code);
    }

    pub(crate) fn copied(&mut self, code: &str, written: bool) {
        if written {
            self.context.show_notice(format!("Copied {code}"));
        } else {
            self.context.show_notice(COPY_FAILED);
        }
    }

    /// Copies a recent colour in the default format.
    pub(crate) fn copy_color(&mut self, color: Rgb) {
        self.copy(format(color, self.settings.format));
    }

    pub(crate) fn remove(&mut self, color: Rgb) {
        let change = self.history.borrow_mut().remove(color);
        self.changed(change);
    }

    pub(crate) fn clear(&mut self) {
        let change = self.history.borrow_mut().clear();
        self.changed(change);
    }

    fn changed(&mut self, change: Change) {
        if self.worth_telling(change) {
            self.context.show_notice(NOT_SAVED);
        }
        self.context.refresh_status();
    }

    fn trim(&mut self) {
        let limit = usize::from(self.settings.history_size);
        let change = self.history.borrow_mut().trim(limit);
        if change != Change::Unchanged {
            self.changed(change);
        }
    }

    pub(crate) fn set_settings(&mut self, settings: ColorPicker) {
        if settings == self.settings {
            return;
        }
        self.settings = settings;
        if let Some(loupe) = self.picking.as_ref().and_then(|p| p.loupe.as_ref()) {
            loupe.redraw_code(self.settings.format);
        }
        self.trim();
        self.context.refresh_status();
    }

    pub(crate) fn retheme(&mut self) {
        let appearance = self.context.appearance();
        if let Some(loupe) = self.picking.as_ref().and_then(|p| p.loupe.as_ref()) {
            loupe.set_theme(&appearance);
        }
        if let Some(details) = &self.details {
            details.set_theme(&appearance);
        }
    }

    /// Releases the screen and the windows. The threads end when the engine is dropped.
    pub(crate) fn stop(&mut self) {
        self.picking = None;
        self.details = None;
        self.warning.stop();
    }

    #[cfg(test)]
    pub(crate) fn serial(&self) -> u64 {
        self.serial
    }

    #[cfg(test)]
    pub(crate) fn loupe(&self) -> Option<&Loupe> {
        self.picking.as_ref().and_then(|p| p.loupe.as_ref())
    }

    #[cfg(test)]
    pub(crate) fn details(&self) -> Option<&Details> {
        self.details.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn cells(&self) -> Option<usize> {
        self.picking.as_ref().map(|p| p.cells)
    }
}
