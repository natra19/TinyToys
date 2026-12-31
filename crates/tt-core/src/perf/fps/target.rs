//! Which process is captured, from what comes to the foreground.

use std::time::{Duration, Instant};

use super::NO_GAME_AFTER;

const SWITCH_AFTER: Duration = Duration::from_secs(2);
/// Never games: TinyToys itself, the shell and the compositor.
const IGNORED: [&str; 3] = ["tinytoys.exe", "explorer.exe", "dwm.exe"];

#[derive(Debug, Default)]
pub struct TargetRule {
    target: Option<u32>,
    /// Another process in front, and since when.
    candidate: Option<(u32, Instant)>,
    /// The last frame of the target.
    last_frame: Option<Instant>,
}

impl TargetRule {
    /// Tells the rule what is in front now. `image_name` is the file name of the process,
    /// empty if unknown. An ignored process leaves the target as it is.
    pub fn foreground(&mut self, pid: u32, image_name: &str, now: Instant) {
        self.settle(now);
        let ignored = pid == 0 || IGNORED.iter().any(|n| image_name.eq_ignore_ascii_case(n));
        if ignored || self.target == Some(pid) {
            self.candidate = None;
        } else if self.candidate.is_none_or(|(waiting, _)| waiting != pid) {
            self.candidate = Some((pid, now));
        }
    }

    /// Takes what is in front at once and forgets any earlier target, as when capture starts
    /// afresh: that one may be long gone. An ignored process leaves no target.
    pub fn take(&mut self, pid: u32, image_name: &str, now: Instant) {
        *self = Self::default();
        self.foreground(pid, image_name, now);
        self.target = self.candidate.take().map(|(pid, _)| pid);
    }

    /// The process to capture.
    pub fn target(&mut self, now: Instant) -> Option<u32> {
        self.settle(now);
        self.target
    }

    /// When [`Self::target`] will change by itself, so that nothing has to poll.
    pub fn switches_at(&self) -> Option<Instant> {
        self.candidate.map(|(_, since)| since + SWITCH_AFTER)
    }

    /// A frame of the target arrived.
    pub fn frame(&mut self, now: Instant) {
        self.last_frame = Some(now);
    }

    /// The target has presented within the last 2 s.
    pub fn has_game(&mut self, now: Instant) -> bool {
        self.settle(now);
        self.last_frame
            .is_some_and(|at| now.saturating_duration_since(at) < NO_GAME_AFTER)
    }

    fn settle(&mut self, now: Instant) {
        if let Some((pid, since)) = self.candidate
            && now.saturating_duration_since(since) >= SWITCH_AFTER
        {
            self.target = Some(pid);
            self.candidate = None;
            self.last_frame = None;
        }
    }
}
