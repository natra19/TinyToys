//! Puts the user's clipboard back after a test, also while unwinding.

use std::io::Write;
use std::thread;
use std::time::Duration;

use super::session::real_input_in_session;
use crate::clipboard::{self, ClipboardError, READ_TIMEOUT, Restored, Snapshot, Unfaithful};

const RESTORE_TRIES: u32 = 60;

pub struct ClipboardGuard {
    snapshot: Snapshot,
}

impl ClipboardGuard {
    /// On error the test must skip: writing would destroy what cannot be restored.
    /// The message names formats and reasons, never content.
    pub fn save() -> Result<Self, String> {
        let snapshot = clipboard::snapshot(READ_TIMEOUT)
            .map_err(|error: ClipboardError| format!("clipboard cannot be saved: {error}"))?;
        if !snapshot.is_faithful() {
            let reasons: Vec<&Unfaithful> = snapshot.problems.iter().collect();
            return Err(format!("clipboard cannot be saved faithfully: {reasons:?}"));
        }
        Ok(Self { snapshot })
    }
}

/// Once a person has touched the machine, only a clipboard still holding this
/// process' last write may be overwritten: they may have copied by any means.
fn may_restore(real_input: bool, current: u32, last_write: u32) -> bool {
    !real_input || current == last_write
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        let mut out = std::io::stderr();
        for _ in 0..RESTORE_TRIES {
            let current = clipboard::sequence_number();
            if !may_restore(real_input_in_session(), current, clipboard::last_write()) {
                let _ = writeln!(
                    out,
                    "WARNING: someone used the machine and the clipboard changed: left as it is"
                );
                return;
            }
            // `only_if` closes the gap between that decision and the write.
            match clipboard::restore(&self.snapshot, Some(current), READ_TIMEOUT) {
                Ok(Restored::Done(_)) => return,
                Ok(Restored::Changed) => {}
                Err(_) => thread::sleep(Duration::from_millis(500)),
            }
        }
        let _ = writeln!(out, "WARNING: the clipboard could not be restored");
    }
}

#[cfg(test)]
mod tests;
