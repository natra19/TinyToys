//! A desktop with a virtual clock, one clipboard and one target window.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use tt_win::clipboard::{
    ClipboardError, Content, Item, Privacy, Restored, Retention, Snapshot, SnapshotFormat,
    Unfaithful,
};
use tt_win::clipboard_history::{HistoryContent, HistoryEntry, HistoryError};
use tt_win::input::{InputError, PASTE_SETTLE};

use super::super::desktop::{Chord, Desktop};

/// What the fake clipboard holds.
#[derive(Clone, Default, PartialEq, Debug)]
pub(crate) struct Clip {
    pub(crate) text: Option<String>,
    pub(crate) html: Option<String>,
    pub(crate) files: Vec<PathBuf>,
    pub(crate) private: bool,
    pub(crate) unfaithful: bool,
    /// `HTML Format` bytes as they are, instead of `html` wrapped in a header.
    pub(crate) raw_html: Option<String>,
    /// Names of the other formats a write put there.
    pub(crate) extra: Vec<&'static str>,
}

impl Clip {
    pub(crate) fn text(text: &str) -> Self {
        Self {
            text: Some(text.to_owned()),
            ..Self::default()
        }
    }

    fn privacy(&self) -> Privacy {
        if self.private {
            Privacy::excluded()
        } else {
            Privacy::default()
        }
    }

    fn is_empty(&self) -> bool {
        self.text.is_none()
            && self.html.is_none()
            && self.raw_html.is_none()
            && self.files.is_empty()
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Step {
    Snapshot,
    Read,
    Write(Retention),
    Restore,
    Settle,
    Send(Chord),
    Activate,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Fault {
    Busy,
    Timeout,
    TooLarge,
    Modified,
}

impl Fault {
    fn error(self, sequence: u32) -> ClipboardError {
        match self {
            Self::Busy => ClipboardError::Busy,
            Self::Timeout => ClipboardError::Timeout,
            Self::TooLarge => ClipboardError::TooLarge,
            Self::Modified => ClipboardError::Modified { sequence },
        }
    }
}

/// Something that happens at a time of the virtual clock.
#[derive(Clone)]
pub(crate) enum Happening {
    ForeignCopy(&'static str),
    Stop,
    ReleaseKeys,
    PressKeys,
    Switch,
    /// Esc in the popup.
    Cancel(Arc<AtomicBool>),
    RestoreWorksAgain,
}

pub(crate) struct Fake {
    pub(crate) clip: Clip,
    pub(crate) sequence: u32,
    pub(crate) steps: Vec<Step>,
    pub(crate) clock: Duration,
    pub(crate) later: Vec<(Duration, Happening)>,
    pub(crate) keys_held: bool,
    pub(crate) stop: bool,
    pub(crate) valid: bool,
    pub(crate) foreground: bool,
    pub(crate) popup_front: bool,
    pub(crate) elevated: bool,
    pub(crate) console: bool,
    pub(crate) snapshot_fault: Option<Fault>,
    pub(crate) read_fault: Option<Fault>,
    pub(crate) write_fault: Option<Fault>,
    pub(crate) restore_fault: Option<Fault>,
    /// The next write is reported as failed although it happens.
    pub(crate) writes_despite_timeout: bool,
    pub(crate) send_fault: bool,
    /// A modifier goes down while the snapshot is taken.
    pub(crate) keys_at_snapshot: bool,
    /// The chord sends another window to the front.
    pub(crate) send_switches: bool,
    /// What Ctrl+C in the target produces, and after how long; `None` copies nothing.
    pub(crate) selection: Option<(Clip, Duration)>,
    pub(crate) history: Vec<(String, Clip)>,
    pub(crate) history_fault: Option<fn() -> HistoryError>,
    pub(crate) sent_at: Option<Duration>,
    pub(crate) restored_at: Option<Duration>,
    saved: HashMap<u32, Clip>,
    pending_copy: Option<(Duration, Clip)>,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            clip: Clip::default(),
            sequence: 10,
            steps: Vec::new(),
            clock: Duration::ZERO,
            later: Vec::new(),
            keys_held: false,
            stop: false,
            valid: true,
            foreground: true,
            popup_front: false,
            elevated: false,
            console: false,
            snapshot_fault: None,
            read_fault: None,
            write_fault: None,
            restore_fault: None,
            writes_despite_timeout: false,
            send_fault: false,
            keys_at_snapshot: false,
            send_switches: false,
            selection: None,
            history: Vec::new(),
            history_fault: None,
            sent_at: None,
            restored_at: None,
            saved: HashMap::new(),
            pending_copy: None,
        }
    }
}

impl Fake {
    /// Someone else puts `clip` on the clipboard.
    pub(crate) fn put(&mut self, clip: Clip) {
        self.clip = clip;
        self.sequence += 1;
    }

    pub(crate) fn count(&self, step: Step) -> usize {
        self.steps.iter().filter(|&&s| s == step).count()
    }

    fn tick(&mut self) {
        while let Some(at) = self.later.iter().position(|(at, _)| *at <= self.clock) {
            match self.later.remove(at).1 {
                Happening::ForeignCopy(text) => self.put(Clip::text(text)),
                Happening::Stop => self.stop = true,
                Happening::ReleaseKeys => self.keys_held = false,
                Happening::PressKeys => self.keys_held = true,
                Happening::Switch => self.foreground = false,
                Happening::Cancel(flag) => flag.store(true, Ordering::SeqCst),
                Happening::RestoreWorksAgain => self.restore_fault = None,
            }
        }
        if let Some((at, _)) = &self.pending_copy
            && *at <= self.clock
            && let Some((_, clip)) = self.pending_copy.take()
        {
            self.put(clip);
        }
    }

    fn history_error(&self) -> Result<(), HistoryError> {
        self.history_fault.map_or(Ok(()), |fault| Err(fault()))
    }
}

impl Desktop for Fake {
    type Target = u8;

    fn sequence(&mut self) -> u32 {
        self.sequence
    }

    fn snapshot(&mut self) -> Result<Snapshot, ClipboardError> {
        self.steps.push(Step::Snapshot);
        self.keys_held |= self.keys_at_snapshot;
        if let Some(fault) = self.snapshot_fault {
            return Err(fault.error(self.sequence));
        }
        self.saved.insert(self.sequence, self.clip.clone());
        Ok(Snapshot {
            formats: self
                .clip
                .text
                .iter()
                .map(|text| SnapshotFormat {
                    id: 13,
                    data: text.clone().into_bytes(),
                })
                .collect(),
            privacy: self.clip.privacy(),
            sequence: self.sequence,
            problems: if self.clip.unfaithful {
                vec![Unfaithful::Metafile]
            } else {
                Vec::new()
            },
        })
    }

    fn read(&mut self) -> Result<Content, ClipboardError> {
        self.steps.push(Step::Read);
        if let Some(fault) = self.read_fault {
            return Err(fault.error(self.sequence));
        }
        Ok(Content {
            sequence: self.sequence,
            formats: if self.clip.is_empty() {
                Vec::new()
            } else {
                vec![13]
            },
            privacy: self.clip.privacy(),
            text: self.clip.text.clone(),
            html: self
                .clip
                .raw_html
                .clone()
                .map(String::into_bytes)
                .or_else(|| {
                    let html = self.clip.html.as_ref();
                    html.map(|html| tt_win::clipboard::cf_html(html))
                }),
            image: None,
            files: self.clip.files.clone(),
        })
    }

    fn write(
        &mut self,
        items: Vec<Item>,
        retention: Retention,
        privacy: &Privacy,
        only_if: Option<u32>,
    ) -> Result<u32, ClipboardError> {
        self.steps.push(Step::Write(retention));
        if only_if.is_some_and(|expected| expected != self.sequence) {
            return Err(ClipboardError::Changed);
        }
        if !self.writes_despite_timeout
            && let Some(fault) = self.write_fault.take()
        {
            if fault == Fault::Modified {
                self.put(Clip::default());
            }
            return Err(fault.error(self.sequence));
        }
        let mut clip = Clip {
            private: privacy.is_private(),
            ..Clip::default()
        };
        for item in items {
            match item {
                Item::Text(text) => clip.text = Some(text),
                Item::Files(paths) => clip.files = paths,
                Item::Html(_) => clip.extra.push("html"),
                Item::Rtf(_) => clip.extra.push("rtf"),
                Item::Png(_) => clip.extra.push("png"),
                Item::Dib(_) => clip.extra.push("dib"),
                Item::Raw { .. } => clip.extra.push("raw"),
            }
        }
        self.put(clip);
        if std::mem::take(&mut self.writes_despite_timeout) {
            self.write_fault = None;
            return Err(ClipboardError::Timeout);
        }
        Ok(self.sequence)
    }

    fn restore(
        &mut self,
        snapshot: &Snapshot,
        only_if: Option<u32>,
    ) -> Result<Restored, ClipboardError> {
        self.steps.push(Step::Restore);
        if let Some(fault) = self.restore_fault {
            return Err(fault.error(self.sequence));
        }
        if only_if.is_some_and(|expected| expected != self.sequence) {
            return Ok(Restored::Changed);
        }
        let original = self.saved[&snapshot.sequence].clone();
        self.put(original);
        self.restored_at = Some(self.clock);
        Ok(Restored::Done(self.sequence))
    }

    fn modifiers_held(&mut self) -> bool {
        self.keys_held
    }

    fn send(&mut self, chord: Chord) -> Result<(), InputError> {
        if self.keys_held {
            return Err(InputError::ModifiersHeld);
        }
        self.steps.push(Step::Send(chord));
        if self.send_fault {
            return Err(InputError::Partial { sent: 1, total: 4 });
        }
        self.sent_at = Some(self.clock);
        self.foreground &= !self.send_switches;
        if chord == Chord::Copy
            && let Some((clip, after)) = self.selection.clone()
        {
            self.pending_copy = Some((self.clock + after, clip));
            self.tick();
        }
        Ok(())
    }

    fn activate(&mut self, _: u8) -> bool {
        self.steps.push(Step::Activate);
        // taking the focus back from the popup works
        if self.popup_front {
            (self.foreground, self.popup_front) = (true, false);
        }
        true
    }

    fn is_valid(&mut self, _: u8) -> bool {
        self.valid
    }

    fn is_foreground(&mut self, _: u8) -> bool {
        self.foreground
    }

    fn is_above_us(&mut self, _: u8) -> bool {
        self.elevated
    }

    fn is_console(&mut self, _: u8) -> bool {
        self.console
    }

    fn popup_in_front(&mut self, _: isize) -> bool {
        self.popup_front
    }

    fn sleep(&mut self, time: Duration) {
        if time == PASTE_SETTLE {
            self.steps.push(Step::Settle);
        }
        self.clock += time;
        self.tick();
    }

    fn stopping(&self) -> bool {
        self.stop
    }

    fn now(&mut self) -> SystemTime {
        SystemTime::now()
    }

    fn history(&mut self) -> Result<Vec<HistoryEntry>, HistoryError> {
        self.history_error()?;
        Ok(self
            .history
            .iter()
            .map(|(id, clip)| HistoryEntry {
                id: id.clone(),
                copied: SystemTime::now(),
                kind: tt_win::clipboard_history::ItemKind::Text,
                preview: clip.text.clone(),
                bitmap: None,
            })
            .collect())
    }

    fn history_item(&mut self, id: &str) -> Result<HistoryContent, HistoryError> {
        self.history_error()?;
        let (_, clip) = self
            .history
            .iter()
            .find(|(item, _)| item == id)
            .ok_or(HistoryError::Removed)?;
        Ok(HistoryContent {
            text: clip.text.clone(),
            html: clip.html.as_ref().map(|html| {
                String::from_utf8_lossy(&tt_win::clipboard::cf_html(html)).into_owned()
            }),
            rtf: None,
            bitmap: None,
        })
    }
}
