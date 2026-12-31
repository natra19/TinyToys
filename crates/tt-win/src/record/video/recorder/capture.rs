//! The capture thread: frames in, pictures into the queue.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use tt_core::capture::Rect;
use tt_core::capture::record::plan::Sizes;
use tt_core::capture::record::queue::Item;
use tt_core::capture::record::stop::StopReason;
use tt_core::capture::record::timeline::Timeline;

use super::{Command, Controller, Plan, Shared, clock, lock};
use crate::grab::GrabError;
use crate::record::video::convert::Render;
use crate::record::video::feed::{Feed, Shot};
use crate::record::video::mouse::ClickListener;
use crate::record::video::muxer::Picture;
use crate::record::video::producer::{Broken, Producer};

/// Longest a command waits while nothing changes on the screen.
const TICK: Duration = Duration::from_millis(20);
const FIRST_FRAME: Duration = Duration::from_secs(2);

pub(super) struct Job {
    pub(super) plan: Plan,
    pub(super) sizes: Sizes,
    pub(super) frame_rate: u32,
    /// Where button presses go, when they are to be drawn.
    pub(super) clicks: Option<Controller>,
    pub(super) shared: Arc<Shared>,
    pub(super) commands: Receiver<Command>,
}

type Ready = Receiver<Result<bool, GrabError>>;

/// The receiver tells whether the first frame came, and then whether colours are washed out.
pub(super) fn spawn<F: Feed + 'static, R: Render + 'static>(
    job: Job,
    open: impl FnOnce(Sizes) -> Result<(F, R, bool), GrabError> + Send + 'static,
) -> io::Result<(JoinHandle<()>, Ready)> {
    let (report, ready) = mpsc::sync_channel(1);
    let thread = thread::Builder::new()
        .name("tt-record-capture".into())
        .spawn(move || {
            let shared = Arc::clone(&job.shared);
            let ran = catch_unwind(AssertUnwindSafe(|| match begin(&job, open) {
                Ok((feed, producer, washed_out)) => {
                    // Listens until this arm is left, also by a panic.
                    let _listener = job.clicks.clone().and_then(|controller| {
                        ClickListener::start(move |at| controller.click(at))
                            .inspect_err(|error| {
                                tracing::warn!(%error, "clicks cannot be drawn");
                            })
                            .ok()
                    });
                    let _ = report.send(Ok(washed_out));
                    run(&job, feed, producer)
                }
                Err(error) => {
                    let _ = report.send(Err(error));
                    StopReason::Discard
                }
            }));
            // Whatever happened, the writer must learn that no more pictures come.
            shared.end(ran.unwrap_or(StopReason::Failed));
        })?;
    Ok((thread, ready))
}

/// The screen, what makes pictures of it, and whether colours are washed out.
type Begun<F, R> = (F, Producer<<F as Feed>::Shot, R>, bool);

fn begin<F: Feed, R: Render>(
    job: &Job,
    open: impl FnOnce(Sizes) -> Result<(F, R, bool), GrabError>,
) -> Result<Begun<F, R>, GrabError> {
    let (mut feed, converter, washed_out) = open(job.sizes)?;
    let first = feed.next(FIRST_FRAME)?.ok_or(GrabError::NoFrame)?;
    // Media time begins with the first picture.
    let start = first.time();
    let area = Rect {
        origin: job.plan.origin,
        width: job.sizes.crop.0,
        height: job.sizes.crop.1,
    };
    let mut producer = Producer::new(converter, job.frame_rate, job.plan.frame, area);
    producer.offer(first).map_err(|broken| match broken {
        Broken::Display => GrabError::NotCapturable,
        Broken::Capture(error) => error,
    })?;
    let line = Timeline::new(start);
    let picture = producer
        .tick(&line, clock().max(start))
        .map_err(|_| GrabError::NoFrame)?;
    *lock(&job.shared.timeline) = Some(line);
    if let Some(picture) = picture {
        job.shared.push(Item::Picture(picture));
    }
    Ok((feed, producer, washed_out))
}

/// Until told to stop or nothing more can be captured.
fn run<F: Feed, R: Render>(
    job: &Job,
    mut feed: F,
    mut producer: Producer<F::Shot, R>,
) -> StopReason {
    loop {
        job.shared.beat();
        loop {
            match job.commands.try_recv() {
                Ok(Command::Stop(reason)) => return reason,
                Ok(command) => obey(job, &mut producer, command),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return StopReason::Quit,
            }
        }
        let media = lock(&job.shared.timeline)
            .as_ref()
            .and_then(|line| line.stamp(clock()));
        let taken = feed
            .next(producer.idle(media, TICK))
            .map_err(Broken::Capture)
            .and_then(|shot| shot.map_or(Ok(()), |shot| producer.offer(shot)));
        let made = taken.and_then(|()| {
            let line = lock(&job.shared.timeline).clone();
            line.map_or(Ok(None), |line| producer.tick(&line, clock()))
        });
        match made {
            Ok(Some(picture)) => push(job, picture),
            Ok(None) => {}
            // The monitor is gone or has another size.
            Err(Broken::Display | Broken::Capture(GrabError::Closed)) => {
                return StopReason::DisplayChanged;
            }
            Err(Broken::Capture(error)) => {
                tracing::error!(%error, "capture failed during a recording");
                return StopReason::Failed;
            }
        }
    }
}

/// A picture made just before a pause took hold must not go in after it.
fn push(job: &Job, picture: Picture) {
    let now = clock();
    let past_the_pause = lock(&job.shared.timeline)
        .as_ref()
        .is_some_and(|line| line.is_paused() && picture.time >= line.elapsed(now));
    if !past_the_pause {
        job.shared.push(Item::Picture(picture));
    }
}

fn obey<S: Shot, R: Render>(job: &Job, producer: &mut Producer<S, R>, command: Command) {
    match command {
        Command::Pause(cut) => job.shared.push(Item::Cut(cut)),
        Command::Resume => producer.resume(),
        Command::Click(point, at) => producer.clicks.add(
            point.x - job.plan.region_origin.x,
            point.y - job.plan.region_origin.y,
            at,
        ),
        Command::Stop(_) => {}
    }
}
