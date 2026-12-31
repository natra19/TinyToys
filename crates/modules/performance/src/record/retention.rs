//! Which day files are deleted: those older than the kept days, then the oldest while the
//! folder is above the size cap. The time is a parameter.

use std::io;
use std::time::Duration;

use super::day::Day;
use super::store::{DayFile, DeleteReport, Store};

pub(crate) const SIZE_CAP_BYTES: u64 = 100 << 20;
const DAY_MS: i64 = 86_400_000;

/// Lives as long as the app: a forward clock jump stops deletion for age until a restart.
#[derive(Debug, Default)]
pub(crate) struct Retention {
    /// The wall and monotonic time of the last look.
    last: Option<(i64, Duration)>,
    jumped: bool,
}

impl Retention {
    /// Notices a wall clock that ran more than a day ahead of the monotonic clock. The
    /// monotonic clock must go on during sleep, as `Instant` does on Windows.
    pub(crate) fn observe(&mut self, wall_ms: i64, monotonic: Duration) {
        if let Some((wall_then, monotonic_then)) = self.last {
            let elapsed = monotonic.saturating_sub(monotonic_then).as_millis();
            let elapsed = i64::try_from(elapsed).unwrap_or(i64::MAX);
            self.jumped |= wall_ms.saturating_sub(wall_then).saturating_sub(elapsed) > DAY_MS;
        }
        self.last = Some((wall_ms, monotonic));
    }

    pub(crate) fn apply(
        &mut self,
        store: &mut Store,
        wall_ms: i64,
        monotonic: Duration,
        keep_days: u32,
    ) -> io::Result<DeleteReport> {
        self.observe(wall_ms, monotonic);
        let keep_days = (!self.jumped).then_some(keep_days);
        let doomed = plan(&store.files()?, Day::of(wall_ms), keep_days, SIZE_CAP_BYTES);
        Ok(store.delete(&doomed))
    }
}

/// `files` is oldest first. `keep_days` of `None` deletes nothing for age. A file is too old
/// when all of its day lies more than `keep_days` back.
fn plan(files: &[DayFile], today: Day, keep_days: Option<u32>, cap: u64) -> Vec<Day> {
    let oldest_kept = keep_days.map(|days| Day(today.0 - i64::from(days)));
    let mut total: u64 = files.iter().map(|file| file.size).sum();
    let mut doomed = Vec::new();
    for file in files {
        let old = oldest_kept.is_some_and(|oldest| file.day < oldest);
        if old || total > cap {
            doomed.push(file.day);
            total -= file.size;
        }
    }
    doomed
}

#[cfg(test)]
mod tests;
