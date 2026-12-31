//! Whether the overlay is drawn, from events only. Hidden means no sampling.

use tt_core::settings::OverlayShow;

/// The notice after an exclusive full screen app, and the text the settings page keeps.
pub const NOTICE: &str = "The overlay can't show over exclusive fullscreen. Use borderless \
                          windowed in the game's display settings.";

/// The facts about the foreground window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Foreground {
    /// It covers its whole monitor.
    pub covers_monitor: bool,
    /// The desktop or the shell.
    pub shell: bool,
    /// Windows reports a Direct3D exclusive full screen app.
    pub exclusive: bool,
    /// The device path of its monitor.
    pub monitor: Option<String>,
    /// Its process; 0 without a window.
    pub pid: u32,
}

impl Foreground {
    fn full_screen(&self) -> bool {
        self.covers_monitor && !self.shell
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The hotkey, the tray entry or the switch.
    Toggled(bool),
    Rule(OverlayShow),
    Foreground(Foreground),
    Locked(bool),
    /// The tool was switched off.
    Disabled,
}

#[derive(Debug, Default)]
pub struct Visibility {
    on: bool,
    rule: OverlayShow,
    front: Foreground,
    locked: bool,
    /// An exclusive full screen app hid it and has not been left yet.
    blocked: bool,
    noticed: bool,
    keeps_text: bool,
}

impl Visibility {
    /// `noticed`: the notice was already shown in this app run.
    pub fn new(rule: OverlayShow, noticed: bool) -> Self {
        Self {
            rule,
            noticed,
            ..Self::default()
        }
    }

    /// Returns the notice to show, at most once per app run.
    pub fn handle(&mut self, event: Event) -> Option<&'static str> {
        match event {
            Event::Toggled(on) => self.on = on,
            Event::Rule(rule) => self.rule = rule,
            Event::Foreground(front) => self.front = front,
            Event::Locked(locked) => self.locked = locked,
            Event::Disabled => self.on = false,
        }
        if !self.on {
            self.blocked = false;
            return None;
        }
        let mut notice = None;
        if self.front.exclusive {
            self.blocked = true;
        } else if !self.locked && std::mem::take(&mut self.blocked) {
            // on the lock screen nobody would see the notice
            self.keeps_text = true;
            if !std::mem::replace(&mut self.noticed, true) {
                notice = Some(NOTICE);
            }
        }
        if self.shown() && self.front.full_screen() {
            self.keeps_text = false;
        }
        notice
    }

    /// The user wants it.
    pub fn on(&self) -> bool {
        self.on
    }

    pub fn shown(&self) -> bool {
        self.on
            && !self.locked
            && !self.front.exclusive
            && (self.rule == OverlayShow::Always || self.front.full_screen())
    }

    pub fn noticed(&self) -> bool {
        self.noticed
    }

    /// Kept on the settings page until it is drawn over a full screen app again.
    pub fn settings_text(&self) -> Option<&'static str> {
        self.keeps_text.then_some(NOTICE)
    }
}

#[cfg(test)]
mod tests;
