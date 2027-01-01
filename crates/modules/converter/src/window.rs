//! The Converter window: tabs, keyboard, toast, the minute timer. Each tab's state is in
//! `units`, `time` and `zones`. Everything outside the window is behind [`Desktop`].
//! Typed input is never saved or logged.

mod desktop;
#[cfg(test)]
pub(crate) mod fake;
mod host;
mod time;
mod units;
mod wiring;
mod zones;

#[cfg(test)]
mod query_tests;
#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod units_tests;
#[cfg(test)]
mod view_tests;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use jiff::Timestamp;
use slint::{ComponentHandle, Timer};
use tt_core::settings::{self, ConverterTab, TimeMode};
use tt_core::units::Category;
use tt_core::{Appearance, ModuleContext, ModuleId};
use tt_ui::{apply_theme, release_modifiers};

use crate::ui::{ConverterWindow, FocusRequest, TimeData, Tokens};
pub(crate) use desktop::Desktop;
use host::Host;
use time::Time;
use units::Units;
use wiring::Run;
use zones::{ZonesHost, ZonesPanel};

/// What the module lends the window.
#[derive(Clone)]
pub(crate) struct Services {
    pub(crate) desktop: Rc<dyn Desktop>,
    pub(crate) context: ModuleContext,
    /// Asks the module to close the window; called later, never from inside a callback.
    pub(crate) close: Rc<dyn Fn()>,
}

/// What is remembered when the window closes.
pub(crate) struct Remembered {
    pub(crate) tab: ConverterTab,
    pub(crate) time_mode: TimeMode,
    pub(crate) category: Category,
    pub(crate) units: BTreeMap<String, [String; 2]>,
}

const TABS: [ConverterTab; 3] = [ConverterTab::Units, ConverterTab::Time, ConverterTab::Zones];
const MODES: [TimeMode; 4] = [
    TimeMode::Instant,
    TimeMode::Duration,
    TimeMode::Difference,
    TimeMode::Add,
];
const MINUTE: i128 = 60_000_000_000;
/// Past the boundary, so that a timer that fires a little early does not read the old minute.
const AFTER_BOUNDARY: Duration = Duration::from_millis(20);
const COPY_FAILED: &str = "Couldn't copy.";

/// The open window. Dropping it closes and destroys it.
pub(crate) struct Converter {
    inner: Rc<Inner>,
}

struct Inner {
    ui: ConverterWindow,
    services: Services,
    units: RefCell<Units>,
    time: RefCell<Time>,
    zones: RefCell<Option<ZonesPanel>>,
    serial: Cell<i32>,
    toasts: Cell<i32>,
    minimized: Cell<bool>,
}

impl Converter {
    pub(crate) fn open(
        services: Services,
        stored: &settings::Converter,
        appearance: &Appearance,
    ) -> Result<Self, slint::PlatformError> {
        let ui = ConverterWindow::new()?;
        apply_theme!(&ui, appearance);
        let separators = services.desktop.separators();
        let mode = MODES.iter().position(|&mode| mode == stored.time_mode);
        let inner = Rc::new(Inner {
            units: RefCell::new(Units::new(stored, separators)),
            time: RefCell::new(Time::default()),
            zones: RefCell::new(None),
            serial: Cell::new(0),
            toasts: Cell::new(0),
            minimized: Cell::new(false),
            ui,
            services,
        });
        inner.wire();
        let host: Rc<dyn ZonesHost> = Rc::new(Host(Rc::downgrade(&inner)));
        *inner.zones.borrow_mut() = Some(ZonesPanel::new(&inner.ui, stored, host));
        inner
            .ui
            .global::<TimeData<'_>>()
            .set_mode(mode.unwrap_or(0) as i32);
        inner.units.borrow_mut().render(&inner.ui, true);
        inner.render_time();
        let tab = TABS.iter().position(|&tab| tab == stored.last_tab);
        inner.set_tab(tab.unwrap_or(0) as i32, false);
        inner.ui.show()?;
        inner.services.desktop.present(&inner.ui, appearance.dark);
        Ok(Self { inner })
    }

    pub(crate) fn has_keyboard(&self) -> bool {
        self.inner
            .services
            .desktop
            .has_keyboard(self.inner.ui.window())
    }

    pub(crate) fn bring_forward(&self) {
        let window = self.inner.ui.window();
        window.set_minimized(false);
        self.inner.services.desktop.activate(window);
        if let Some(zones) = self.inner.zones.borrow_mut().as_mut() {
            zones.close_overlays();
        }
        self.inner.focus_input();
        self.inner.visibility_changed();
    }

    pub(crate) fn set_appearance(&self, appearance: &Appearance) {
        apply_theme!(&self.inner.ui, appearance);
        self.inner
            .services
            .desktop
            .retheme(&self.inner.ui, appearance.dark);
    }

    pub(crate) fn settings_changed(&self, stored: &settings::Converter) {
        if let Some(zones) = self.inner.zones.borrow_mut().as_mut() {
            zones.settings_changed(stored);
        }
        self.inner.retime();
    }

    /// The clock or the time zone changed, or the machine woke up.
    pub(crate) fn clock_changed(&self) {
        self.inner.tick();
    }

    /// The answer of [`Desktop::copy`].
    pub(crate) fn copied(&self, text: &str, written: bool) {
        self.inner.copied(text, written);
    }

    pub(crate) fn remembered(&self) -> Remembered {
        let units = self.inner.units.borrow();
        Remembered {
            tab: self.inner.tab(),
            time_mode: self.inner.mode(),
            category: units.category(),
            units: units.pairs().clone(),
        }
    }

    #[cfg(test)]
    pub(crate) fn ui(&self) -> &ConverterWindow {
        &self.inner.ui
    }

    #[cfg(test)]
    pub(crate) fn minimized_changed(&self) {
        self.inner.visibility_changed();
    }
}

impl Drop for Converter {
    fn drop(&mut self) {
        let desktop = &self.inner.services.desktop;
        desktop.disarm();
        let had_keyboard = desktop.has_keyboard(self.inner.ui.window());
        release_modifiers(self.inner.ui.window());
        if let Err(error) = self.inner.ui.hide() {
            tracing::warn!(%error, "Converter not hidden");
        }
        // closed by a focus change: the keyboard stays where the user put it
        if had_keyboard {
            desktop.return_focus();
        }
    }
}

impl Inner {
    fn tab(&self) -> ConverterTab {
        let index = usize::try_from(self.ui.get_tab()).unwrap_or(0);
        TABS.get(index).copied().unwrap_or_default()
    }

    fn mode(&self) -> TimeMode {
        let index = usize::try_from(self.ui.global::<TimeData<'_>>().get_mode()).unwrap_or(0);
        MODES.get(index).copied().unwrap_or_default()
    }

    /// `on_strip`: the keyboard is on the tab strip and stays there.
    fn set_tab(&self, tab: i32, on_strip: bool) {
        let before = self.tab();
        self.ui.global::<FocusRequest<'_>>().set_follow(!on_strip);
        if !on_strip {
            self.ui.invoke_hold_keyboard();
        }
        self.ui.set_tab(tab);
        let after = self.tab();
        if (before != after || after == ConverterTab::Zones)
            && let Some(zones) = self.zones.borrow_mut().as_mut()
        {
            match after {
                ConverterTab::Zones => zones.shown(),
                _ => zones.hidden(),
            }
        }
        if after == ConverterTab::Time {
            self.render_time();
        }
        if !on_strip && before == after {
            self.focus_input();
        }
        self.retime();
    }

    fn set_mode(&self, mode: i32, on_control: bool) {
        self.ui.global::<FocusRequest<'_>>().set_follow(!on_control);
        if !on_control {
            self.ui.invoke_hold_keyboard();
        }
        let before = self.mode();
        self.ui.global::<TimeData<'_>>().set_mode(mode);
        self.time.borrow_mut().restart();
        self.render_time();
        // chosen again: the input is not remade, so it is asked to take the keyboard
        if !on_control && before == self.mode() {
            self.focus_input();
        }

        self.retime();
    }

    fn focus_input(&self) {
        let request = self.ui.global::<FocusRequest<'_>>();
        request.set_follow(true);
        self.serial.set(self.serial.get() + 1);
        request.set_serial(self.serial.get());
    }

    fn focus_results(&self) {
        self.serial.set(self.serial.get() + 1);
        self.ui
            .global::<FocusRequest<'_>>()
            .set_results(self.serial.get());
    }

    /// Esc: an open list of the Time zones tab takes it first.
    fn dismiss(&self) {
        let taken = self.tab() == ConverterTab::Zones
            && self.zones.borrow_mut().as_mut().is_some_and(|z| z.escape());
        if !taken {
            later(self.services.close.clone());
        }
    }

    /// The settings button: opens this tool's own page in the TinyToys window.
    fn open_tool_settings(&self) {
        self.services.context.open_settings(ModuleId::Converter);
    }

    fn render_time(&self) {
        let desktop = &self.services.desktop;
        self.time
            .borrow_mut()
            .render(&self.ui, self.mode(), desktop.now(), &desktop.local_zone());
    }

    fn copy(&self, text: String) {
        self.services.desktop.copy(text);
    }

    fn copied(&self, text: &str, written: bool) {
        let message = match text.lines().count() {
            _ if !written => COPY_FAILED.to_owned(),
            0 | 1 => format!("Copied {text}"),
            lines => format!("Copied {lines} lines"),
        };
        self.toast(&message, "");
    }

    fn toast(&self, text: &str, action: &str) {
        self.toasts.set(self.toasts.get().wrapping_add(1));
        self.ui.set_toast_action(action.into());
        self.ui.set_toast(text.into());
        self.ui.set_toast_serial(self.toasts.get());
    }

    fn clear_toast(&self) {
        self.ui.set_toast("".into());
        self.ui.set_toast_action("".into());
    }

    fn visibility_changed(self: &Rc<Self>) {
        let minimized = self.ui.window().is_minimized();
        if self.minimized.replace(minimized) && !minimized {
            // what is shown may be minutes old
            self.tick();
        } else {
            self.retime();
        }
    }

    /// Updates what follows the clock.
    fn tick(&self) {
        match self.tab() {
            ConverterTab::Time => self.render_time(),
            ConverterTab::Zones => {
                if let Some(zones) = self.zones.borrow_mut().as_mut() {
                    zones.tick();
                }
            }
            ConverterTab::Units => {}
        }
        self.retime();
    }

    /// One timer to the next minute, only while something that follows the clock is shown.
    fn retime(&self) {
        let wanted = !self.ui.window().is_minimized()
            && match self.tab() {
                ConverterTab::Units => false,
                ConverterTab::Time => self.time.borrow().follows_clock(),
                ConverterTab::Zones => self
                    .zones
                    .borrow()
                    .as_ref()
                    .is_some_and(|z| z.wants_ticks()),
            };
        let desktop = &self.services.desktop;
        if !wanted {
            desktop.disarm();
            return;
        }
        let weak = self.ui.as_weak();
        desktop.arm(
            until_next_minute(desktop.now()),
            Box::new(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.invoke_minute();
                }
            }),
        );
    }
}

fn later(run: Rc<dyn Fn()>) {
    Timer::single_shot(Duration::ZERO, move || run());
}

fn until_next_minute(now: Timestamp) -> Duration {
    let left = MINUTE - now.as_nanosecond().rem_euclid(MINUTE);
    Duration::from_nanos(u64::try_from(left).unwrap_or(0)) + AFTER_BOUNDARY
}
