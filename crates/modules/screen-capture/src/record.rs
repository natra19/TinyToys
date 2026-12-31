//! Screen recording: the choices of the setup bar, one recording from its countdown to its
//! file, the bar and frame beside it, the card and the recovery of interrupted files.
//!
//! The recorder and the sound capture of `tt-win` sit behind [`tape`], so that everything
//! here is tested without a screen or a sound device.

pub(crate) mod card;
pub(crate) mod gif;
pub(crate) mod ledger;
pub(crate) mod making;
pub(crate) mod place;
pub(crate) mod session;
pub(crate) mod tape;
pub(crate) mod text;
pub(crate) mod windows;

use std::path::Path;

use tt_core::settings::{RecordFormat, ScreenCapture as Stored};

/// The list of half made GIFs and trimmed copies, beside `temp`, the capture folder of the
/// app's own data.
pub(crate) fn scraps(temp: &Path) -> ledger::Ledger {
    ledger::Ledger::new(temp.with_file_name("recordings-scraps.txt"))
}

/// What the setup bar chooses; remembered in the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Choices {
    /// MP4 or GIF. A GIF has no sound, whatever the two toggles say.
    pub format: RecordFormat,
    pub system: bool,
    pub microphone: bool,
    /// The cursor and the click rings.
    pub clicks: bool,
    /// Seconds: 0, 3 or 5.
    pub countdown: u32,
}

impl Default for Choices {
    fn default() -> Self {
        Self::of(&Stored::default())
    }
}

impl Choices {
    pub(crate) fn of(stored: &Stored) -> Self {
        Self {
            format: stored.record_format,
            system: stored.record_system_audio,
            microphone: stored.record_microphone,
            clicks: stored.record_clicks,
            countdown: u32::from(u8::from(stored.record_countdown)),
        }
    }

    pub(crate) fn store(self, stored: &mut Stored) {
        use tt_core::settings::Countdown;
        stored.record_format = self.format;
        stored.record_system_audio = self.system;
        stored.record_microphone = self.microphone;
        stored.record_clicks = self.clicks;
        stored.record_countdown = u8::try_from(self.countdown)
            .ok()
            .and_then(|seconds| Countdown::try_from(seconds).ok())
            .unwrap_or_default();
    }

    pub(crate) fn gif(self) -> bool {
        self.format == RecordFormat::Gif
    }

    /// The other format.
    pub(crate) fn other_format(self) -> Self {
        let format = match self.format {
            RecordFormat::Mp4 => RecordFormat::Gif,
            RecordFormat::Gif => RecordFormat::Mp4,
        };
        Self { format, ..self }
    }

    /// 0, 3, 5 and round again.
    pub(crate) fn next_countdown(self) -> Self {
        let countdown = match self.countdown {
            0 => 3,
            3 => 5,
            _ => 0,
        };
        Self { countdown, ..self }
    }
}

/// The settings a recording uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Settings {
    pub choices: Choices,
    pub frame_rate: u32,
    /// `recordings_folder`; empty for the default.
    pub folder: String,
    /// The record shortcut as text, for tooltips; empty when unassigned.
    pub stop_key: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self::of(&Stored::default())
    }
}

impl Settings {
    pub(crate) fn of(stored: &Stored) -> Self {
        Self {
            choices: Choices::of(stored),
            frame_rate: u32::from(u8::from(stored.frame_rate)),
            folder: stored.recordings_folder.clone(),
            stop_key: stored
                .record_hotkey
                .map(|key| key.to_string())
                .unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests;
