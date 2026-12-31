//! The writer thread: the queue into the file, the stop rules, and the file into place.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tt_core::capture::record::recovery::Scan;

use tt_core::capture::record::queue::Item;
use tt_core::capture::record::stop::{StopReason, check, write_failure};

use super::{Controller, Shared, lock};
use crate::record::video::mf::Runtime;
use crate::record::video::muxer::{Muxer, Sink};
use crate::record::video::writer::Format;
use crate::record::video::{Kept, Outcome, Settings, output, seekable};

/// How often disk space, time and size are looked at.
const CHECK: Duration = Duration::from_secs(1);

pub(super) struct Job {
    pub(super) part: PathBuf,
    pub(super) settings: Settings,
    pub(super) format: Format,
    pub(super) controller: Controller,
    /// Dropped when the thread is done, Media Foundation shut down.
    pub(super) done: Sender<()>,
    /// The part file holds the pictures of a GIF: Media Foundation is not used and nothing is
    /// moved.
    pub(super) raw: bool,
}

type Ready = Receiver<windows::core::Result<()>>;

pub(super) fn spawn(
    job: Job,
    sink: impl FnOnce(&Path, &Format) -> windows::core::Result<(Box<dyn Sink>, bool)> + Send + 'static,
    on_end: Box<dyn FnOnce(Outcome) + Send>,
) -> io::Result<(JoinHandle<()>, Ready)> {
    let (opening, ready) = mpsc::sync_channel(1);
    let thread = thread::Builder::new()
        .name("tt-record-writer".into())
        .spawn(move || {
            // Declared first, so that it is shut down after everything that uses it.
            let shared = Arc::clone(&job.controller.shared);
            let runtime = (!job.raw).then(|| shared.busy(Runtime::start));
            let opened = match &runtime {
                Some(Err(error)) => Err(error.clone()),
                _ => shared.busy(|| sink(&job.part, &job.format)),
            };
            match opened {
                Ok((sink, hardware)) => {
                    shared.hardware.store(hardware, SeqCst);
                    let _ = opening.send(Ok(()));
                    run(&job, Muxer::new(sink), on_end);
                }
                Err(error) => {
                    let _ = opening.send(Err(error));
                }
            }
            shared.busy(|| drop(runtime));
            drop(job.done);
        })?;
    Ok((thread, ready))
}

fn run(job: &Job, mut muxer: Muxer, on_end: Box<dyn FnOnce(Outcome) + Send>) {
    let shared = &job.controller.shared;
    let wrote = catch_unwind(AssertUnwindSafe(|| write(job, &mut muxer)));
    let failure = match wrote {
        Ok(Ok(())) => None,
        Ok(Err(error)) => {
            tracing::error!(code = error.code().0, "writing the recording failed");
            Some(write_failure(error.code().0))
        }
        Err(_) => Some(StopReason::Failed),
    };
    if let Some(reason) = failure {
        shared.end(reason);
        job.controller.stop(reason);
    }
    let (ended, time) = shared
        .waiting()
        .end
        .unwrap_or((StopReason::Failed, Duration::ZERO));
    let shortest = Duration::from_secs(1) / job.settings.frame_rate.max(1);
    let finalized = catch_unwind(AssertUnwindSafe(|| {
        shared.busy(|| muxer.finish(time, shortest))
    }));
    let finalized = matches!(finalized, Ok(Ok(())));
    let (written, duration) = (muxer.written, muxer.end);
    let dropped = muxer.dropped + shared.dropped.load(SeqCst);
    // The file is closed before it is moved or deleted.
    shared.busy(|| drop(muxer));
    // A start that did not succeed has nobody to tell.
    let started = lock(&shared.timeline).is_some();
    // Looked at last: a discard holds over every other reason.
    let reason = if shared.discard.load(SeqCst) {
        StopReason::Discard
    } else {
        failure.unwrap_or(ended)
    };
    let kept = keep(job, reason, written > 0, finalized);
    tracing::info!(
        ?reason,
        written,
        dropped,
        millis = duration.as_millis() as u64,
        finalized,
        "recording ended"
    );
    if started {
        on_end(Outcome {
            reason,
            kept,
            duration,
            dropped,
        });
    }
}

/// Takes the queue into the file until the end is reached.
fn write(job: &Job, muxer: &mut Muxer) -> windows::core::Result<()> {
    let shared: &Shared = &job.controller.shared;
    let mut checked = Instant::now();
    loop {
        let left = job.settings.limits.duration.map_or(CHECK, |max| {
            let left = max.saturating_sub(job.controller.status().elapsed);
            left.clamp(Duration::from_millis(50), CHECK)
        });
        match shared.pop(left) {
            Some(Item::Picture(picture)) => shared.busy(|| muxer.picture(picture))?,
            Some(Item::Sound(sound)) => {
                shared.busy(|| muxer.sound(&sound.samples, sound.time))?;
            }
            Some(Item::Cut(at)) => shared.busy(|| muxer.cut(at))?,
            None if shared.waiting().end.is_some() => return Ok(()),
            None => {}
        }
        // A capture thread stuck in the graphics driver cannot end the recording itself.
        if shared.capture_stalled() {
            shared.end(StopReason::Failed);
        }
        // A limit in time is kept to the tick, not to the next look at the disk.
        let over = job.settings.limits.duration;
        let over = over.is_some_and(|max| job.controller.status().elapsed >= max);
        if (over || checked.elapsed() >= CHECK) && shared.waiting().end.is_none() {
            checked = Instant::now();
            let bytes = std::fs::metadata(&job.part).map_or(0, |m| m.len());
            let elapsed = job.controller.status().elapsed;
            let free = output::least_free(&job.part, &job.settings.folder, output::free_space);
            if let Some(reason) = check(job.settings.limits, elapsed, bytes, free) {
                job.controller.stop(reason);
            }
        }
    }
}

/// Moves, keeps or removes the part file. Only a discard, or a file that surely holds nothing,
/// removes it.
fn keep(job: &Job, reason: StopReason, written: bool, finalized: bool) -> Kept {
    if reason == StopReason::Discard {
        return remove(&job.part);
    }
    if job.raw {
        // Pictures are read up to the last whole one, however the writing ended.
        return if written {
            Kept::Part(job.part.clone())
        } else {
            remove(&job.part)
        };
    }
    if !(finalized && written) {
        // A file that was not closed properly is cut back to its complete fragments.
        let looked = output::examine(&job.part).and_then(|scan| {
            if let Scan::Playable(length) = scan {
                output::cut(&job.part, length)?;
            }
            Ok(scan)
        });
        match looked {
            Ok(Scan::Playable(_)) => {}
            Ok(Scan::Empty) => return remove(&job.part),
            Ok(Scan::Unclear) => return Kept::Part(job.part.clone()),
            Err(error) => {
                tracing::error!(%error, "the part file could not be read");
                return Kept::Part(job.part.clone());
            }
        }
    }
    job.controller
        .shared
        .busy(|| seekable::make_seekable(&job.part));
    match output::publish(&job.part, &job.settings.name) {
        Ok(path) => {
            let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
            Kept::Saved { path, bytes }
        }
        Err(error) => {
            tracing::error!(%error, "the recording could not be moved into place");
            Kept::Part(job.part.clone())
        }
    }
}

fn remove(part: &Path) -> Kept {
    if let Err(error) = std::fs::remove_file(part) {
        tracing::warn!(%error, "the part file could not be removed");
    }
    Kept::Nothing
}
