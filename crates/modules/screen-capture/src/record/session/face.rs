//! What the recording bar shows. Pure.

use std::time::Duration;

use tt_win::record::audio::{SoundStatus, SourceState};

use super::Taken;
use crate::record::tape::Status;
use crate::record::text;

const PAUSE_KEY: &str = "Alt+Shift+E";
const DISCARD_KEY: &str = "Ctrl+Alt+Shift+D";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Counting,
    Starting,
    Recording,
    Paused,
    Saving,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Face {
    pub phase: Phase,
    /// The question whether to throw the recording away.
    pub asking: bool,
    pub time: String,
    /// The source is in the recording and delivering.
    pub system: bool,
    pub microphone: bool,
    /// `System sound on, microphone off`.
    pub sound_label: String,
    pub hint: String,
    /// The line under the buttons while there is nothing else to say there.
    pub footer: String,
    pub pause_tip: String,
    pub stop_tip: String,
    pub discard_tip: String,
}

/// What the bar keeps between two looks at the recording.
pub(super) struct Bar {
    pub(super) paused: bool,
    pub(super) asking: bool,
    pub(super) washed_out: bool,
    wants_system: bool,
    wants_microphone: bool,
    pub(super) system_lost: bool,
    pub(super) microphone_lost: bool,
    pub(super) taken: Taken,
    stop_key: String,
    /// Where a GIF stops by itself.
    pub(super) limit: Option<Duration>,
}

fn tip(label: &str, key: &str, taken: bool) -> String {
    if taken {
        format!("{label}. {key} is in use.")
    } else if key.is_empty() {
        label.to_owned()
    } else {
        format!("{label}  {key}")
    }
}

impl Bar {
    pub(super) fn new(system: bool, microphone: bool, stop_key: String) -> Self {
        Self {
            paused: false,
            asking: false,
            washed_out: false,
            wants_system: system,
            wants_microphone: microphone,
            system_lost: false,
            microphone_lost: false,
            taken: Taken::default(),
            stop_key,
            limit: None,
        }
    }

    /// A lost source stays lost: nothing switches to another device.
    pub(super) fn sound(&mut self, status: SoundStatus) {
        self.system_lost |= status.system == SourceState::Lost;
        self.microphone_lost |= status.microphone == SourceState::Lost;
    }

    /// How to stop, or what the question means. Nothing while starting or saving.
    fn footer(&self, phase: Phase) -> String {
        match phase {
            Phase::Recording if self.asking => "The recording goes on until you choose.".to_owned(),
            Phase::Paused if self.asking => {
                "The recording stays paused until you choose.".to_owned()
            }
            Phase::Recording | Phase::Paused if self.stop_key.is_empty() => {
                "Click Stop to finish.".to_owned()
            }
            Phase::Recording | Phase::Paused => format!("Stop  {}", self.stop_key),
            Phase::Counting | Phase::Starting | Phase::Saving => String::new(),
        }
    }

    pub(super) fn face(&self, phase: Phase, status: Status) -> Face {
        let system = self.wants_system && !self.system_lost;
        let microphone = self.wants_microphone && !self.microphone_lost;
        let state = |on: bool, lost: bool| match (on, lost) {
            (_, true) => "lost",
            (true, false) => "on",
            (false, false) => "off",
        };
        let sound_label = match self.limit {
            Some(_) => "A GIF has no sound".to_owned(),
            None => format!(
                "System sound {}, microphone {}",
                state(system, self.system_lost),
                state(microphone, self.microphone_lost)
            ),
        };
        let time = match self.limit {
            Some(limit) => format!(
                "{} / {}",
                text::clock(status.elapsed.min(limit)),
                text::clock(limit)
            ),
            None => text::clock(status.elapsed),
        };
        let hints = [
            (self.system_lost, text::SYSTEM_LOST),
            (self.microphone_lost, text::MICROPHONE_LOST),
            (self.washed_out, text::WASHED_OUT),
            (status.dropped > 0, text::DROPPED),
            (status.saving_slowly, text::SAVING_SLOWLY),
        ];
        let hint: Vec<&str> = hints
            .into_iter()
            .filter_map(|(on, hint)| on.then_some(hint))
            .collect();
        let pause = if phase == Phase::Paused {
            "Resume"
        } else {
            "Pause"
        };
        Face {
            phase,
            asking: self.asking,
            time,
            system,
            microphone,
            sound_label,
            hint: hint.join(" \u{b7} "),
            footer: self.footer(phase),
            pause_tip: tip(pause, PAUSE_KEY, self.taken.pause),
            stop_tip: tip("Stop", &self.stop_key, false),
            discard_tip: tip("Discard recording", DISCARD_KEY, self.taken.discard),
        }
    }
}
