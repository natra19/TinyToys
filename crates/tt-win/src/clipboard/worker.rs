//! The clipboard's lane: `GetClipboardData` on delayed-rendered data waits inside
//! another process. An abandoned read keeps the clipboard open until the owner
//! answers or dies; meanwhile further calls fail with `Busy`.

use std::time::Duration;

use super::ClipboardError;
use crate::lane::{Cancel, Lane, Stall};

static LANE: Lane = Lane::new("tt-clipboard");

pub(crate) fn run<T: Send + 'static>(
    timeout: Duration,
    job: impl FnOnce(&Cancel) -> Result<T, ClipboardError> + Send + 'static,
) -> Result<T, ClipboardError> {
    LANE.run(timeout, job).unwrap_or_else(|stall| {
        Err(match stall {
            Stall::Busy => ClipboardError::Busy,
            Stall::Timeout => ClipboardError::Timeout,
        })
    })
}
