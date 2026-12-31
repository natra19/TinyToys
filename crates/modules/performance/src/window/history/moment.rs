//! The process list of the pointed moment, for loads that keep none. One question is out at
//! a time; what is pointed at when its answer arrives is asked next, so the newest wins.

use crate::record::ProcessUse;

#[derive(Default)]
pub(super) struct Moment {
    /// The last answer, and the time of its record.
    held: Option<(i64, Vec<ProcessUse>)>,
    /// The question out: its number and the record's time.
    asking: Option<(u64, i64)>,
    requests: u64,
}

impl Moment {
    pub(super) fn held(&self, time_ms: i64) -> Option<&[ProcessUse]> {
        let (held, processes) = self.held.as_ref()?;
        (*held == time_ms).then_some(processes.as_slice())
    }

    /// The number to ask with, unless a question is out.
    pub(super) fn ask(&mut self, time_ms: i64) -> Option<u64> {
        if self.asking.is_some() {
            return None;
        }
        self.requests += 1;
        self.asking = Some((self.requests, time_ms));
        Some(self.requests)
    }

    /// `false` for an answer nobody waits for.
    pub(super) fn take(&mut self, request: u64, processes: Vec<ProcessUse>) -> bool {
        match self.asking {
            Some((number, time_ms)) if number == request => {
                self.asking = None;
                self.held = Some((time_ms, processes));
                true
            }
            _ => false,
        }
    }

    /// Lets go; an answer still on its way is not taken.
    pub(super) fn clear(&mut self) {
        self.held = None;
        self.asking = None;
    }
}
