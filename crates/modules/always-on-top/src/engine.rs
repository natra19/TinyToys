//! The pinned list and what changes it. Runs on the UI thread. Titles and exe names are
//! never logged.

use tt_core::ModuleContext;
use tt_win::pins::{BorderStyle, Candidate, PinEvent, UnpinReason};

use crate::backend::Backend;
use crate::policy::{Decision, Held, decide, is_excluded};

pub(crate) const NO_WINDOW: &str = "No window to pin.";
pub(crate) const ELEVATED: &str = "Can't pin an administrator window.";
pub(crate) const ALREADY_TOPMOST: &str = "This window is already on top.";
pub(crate) const PIN_FAILED: &str = "Couldn't pin this window.";
pub(crate) const NO_BORDER: &str = "Pinned without a border.";
pub(crate) const LEFTOVERS: &str = "Unpinned windows left over from last time.";

/// A pinned window as the tray and the settings page show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedWindow {
    pub window: isize,
    /// The program's file name without `.exe`.
    pub app: String,
    pub title: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// The pin was asked for and not answered yet.
    Pending,
    Pinned,
    /// The unpin was asked for; `repin` when the user wants it back.
    Unpinning {
        repin: bool,
    },
}

struct Entry {
    window: isize,
    exe: String,
    title: String,
    state: State,
}

impl Entry {
    fn held(&self) -> Held {
        match self.state {
            State::Pending | State::Pinned | State::Unpinning { repin: true } => Held::On,
            State::Unpinning { repin: false } => Held::Off,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Options {
    pub(crate) style: BorderStyle,
    /// The "Play sound" switch; the General sounds switch is asked when it matters.
    pub(crate) play_sound: bool,
    pub(crate) excluded: Vec<String>,
}

pub(crate) struct Engine<B: Backend> {
    context: ModuleContext,
    /// `None` once stopped.
    backend: Option<B>,
    options: Options,
    entries: Vec<Entry>,
}

impl<B: Backend> Engine<B> {
    pub(crate) fn new(context: ModuleContext, backend: B, options: Options) -> Self {
        Self {
            context,
            backend: Some(backend),
            options,
            entries: Vec::new(),
        }
    }

    pub(crate) fn toggle(&mut self) {
        let Some(backend) = &self.backend else {
            return;
        };
        let candidate = backend.candidate();
        let held = |window| self.find(window).map(Entry::held);
        match decide(candidate.as_ref(), held, &self.options.excluded) {
            Decision::NoWindow => self.context.show_notice(NO_WINDOW),
            Decision::Unpin(window) => self.unpin(window),
            Decision::Excluded(exe) => self.context.show_notice(format!("{exe} is excluded.")),
            Decision::Elevated => self.context.show_notice(ELEVATED),
            Decision::AlreadyTopmost => self.context.show_notice(ALREADY_TOPMOST),
            Decision::Pin(window) => {
                if let Some(candidate) = candidate.as_ref() {
                    self.pin(window, candidate);
                }
            }
        }
    }

    fn pin(&mut self, window: isize, candidate: &Candidate) {
        // an unpin is on its way: pin again once it is answered
        if let Some(entry) = self.find_mut(window) {
            entry.state = State::Unpinning { repin: true };
            return;
        }
        self.entries.push(Entry {
            window,
            exe: candidate.exe.clone(),
            title: candidate.title.clone(),
            state: State::Pending,
        });
        if let Some(backend) = &self.backend {
            backend.pin(window);
        }
    }

    pub(crate) fn unpin(&mut self, window: isize) {
        let Some(backend) = &self.backend else {
            return;
        };
        let Some(entry) = self.entries.iter_mut().find(|e| e.window == window) else {
            return;
        };
        if !matches!(entry.state, State::Unpinning { .. }) {
            backend.unpin(window);
        }
        entry.state = State::Unpinning { repin: false };
        self.context.refresh_status();
    }

    pub(crate) fn unpin_all(&mut self) {
        let windows: Vec<isize> = self.entries.iter().map(|entry| entry.window).collect();
        for window in windows {
            self.unpin(window);
        }
    }

    pub(crate) fn set_options(&mut self, options: Options) {
        if let Some(backend) = &self.backend {
            backend.set_style(options.style);
        }
        self.options = options;
        let excluded: Vec<isize> = self
            .entries
            .iter()
            .filter(|entry| is_excluded(&entry.exe, &self.options.excluded))
            .map(|entry| entry.window)
            .collect();
        for window in excluded {
            self.unpin(window);
        }
    }

    pub(crate) fn set_style(&mut self, style: BorderStyle) {
        self.options.style = style;
        if let Some(backend) = &self.backend {
            backend.set_style(style);
        }
    }

    pub(crate) fn event(&mut self, event: PinEvent) {
        if self.backend.is_none() {
            return;
        }
        match event {
            PinEvent::Pinned {
                window,
                border,
                title,
            } => self.pinned(window, border, title),
            PinEvent::PinFailed { window } => self.pin_failed(window),
            PinEvent::Unpinned { window, reason } => self.unpinned(window, reason),
            PinEvent::TitleChanged { window, title } => {
                if let Some(entry) = self.find_mut(window) {
                    entry.title = title;
                    self.context.refresh_status();
                }
            }
            PinEvent::LeftoversUnpinned { count } => {
                if count > 0 {
                    self.context.show_notice(LEFTOVERS);
                }
            }
        }
    }

    fn pinned(&mut self, window: isize, border: bool, title: String) {
        let Some(entry) = self.entries.iter_mut().find(|e| e.window == window) else {
            return;
        };
        if entry.state != State::Pending {
            return;
        }
        entry.state = State::Pinned;
        // newer than the title read at the key press
        entry.title = title;
        let name = if entry.title.trim().is_empty() {
            app_name(&entry.exe)
        } else {
            &entry.title
        };
        let text = if self.options.style.show && !border {
            NO_BORDER.to_owned()
        } else {
            format!("Pinned: {name}")
        };
        self.context.show_notice(text);
        if self.options.play_sound
            && self.context.play_sounds()
            && let Some(backend) = &self.backend
        {
            backend.sound();
        }
        self.context.refresh_status();
    }

    fn pin_failed(&mut self, window: isize) {
        let Some(at) = self.entries.iter().position(|e| e.window == window) else {
            return;
        };
        let entry = self.entries.remove(at);
        // nothing to say when the user already took the pin back
        if entry.held() == Held::On {
            self.context.show_notice(PIN_FAILED);
        }
        self.context.refresh_status();
    }

    fn unpinned(&mut self, window: isize, reason: UnpinReason) {
        let Some(at) = self.entries.iter().position(|e| e.window == window) else {
            return;
        };
        let repin = self.entries[at].state == (State::Unpinning { repin: true });
        if repin && reason == UnpinReason::Asked {
            self.entries[at].state = State::Pending;
            if let Some(backend) = &self.backend {
                backend.pin(window);
            }
        } else {
            self.entries.remove(at);
        }
        self.context.refresh_status();
    }

    /// The windows that are pinned now, in the order they were pinned.
    pub(crate) fn list(&self) -> Vec<PinnedWindow> {
        self.entries
            .iter()
            .filter(|entry| entry.state == State::Pinned)
            .map(|entry| PinnedWindow {
                window: entry.window,
                app: app_name(&entry.exe).to_owned(),
                title: entry.title.clone(),
            })
            .collect()
    }

    pub(crate) fn stop(&mut self) {
        self.entries.clear();
        if let Some(backend) = self.backend.take() {
            backend.stop();
        }
    }

    fn find(&self, window: isize) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.window == window)
    }

    fn find_mut(&mut self, window: isize) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|entry| entry.window == window)
    }
}

fn app_name(exe: &str) -> &str {
    let cut = exe.len().saturating_sub(4);
    match exe.get(cut..) {
        Some(end) if cut > 0 && end.eq_ignore_ascii_case(".exe") => &exe[..cut],
        _ => exe,
    }
}

#[cfg(test)]
mod tests;
