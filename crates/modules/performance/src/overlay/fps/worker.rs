//! The thread that starts and stops captures, one at a time and in order.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tt_win::fps_capture::{CaptureError, CaptureEvent};

use super::meter::{Meter, lock};
use super::{Capturer, Notify, OnEvent};

/// A stop takes a few seconds at most.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(5);

pub(super) enum Command {
    Start { pid: u32, generation: u64 },
    Stop,
    CleanUp,
}

/// What the thread takes with it when it starts.
type Parts = (Box<dyn Capturer>, Arc<Mutex<Meter>>, Notify);

/// Dropping it ends the thread, which stops its capture, without waiting.
pub(super) struct Worker {
    /// Until the thread starts, with the first command.
    idle: Option<Parts>,
    thread: Option<(Sender<Command>, Receiver<()>)>,
}

impl Worker {
    pub(super) fn new(capturer: Box<dyn Capturer>, meter: Arc<Mutex<Meter>>, n: Notify) -> Self {
        Self {
            idle: Some((capturer, meter, n)),
            thread: None,
        }
    }

    pub(super) fn send(&mut self, command: Command) {
        if let Some((capturer, meter, notify)) = self.idle.take() {
            let (commands, received) = mpsc::channel();
            let (finished, done) = mpsc::channel::<()>();
            let spawned = std::thread::Builder::new()
                .name("performance-fps-capture".to_owned())
                .spawn(move || {
                    let _finished = finished;
                    run(capturer, &received, &meter, &notify);
                });
            match spawned {
                Ok(_) => self.thread = Some((commands, done)),
                Err(error) => tracing::error!(%error, "FPS capture thread not started"),
            }
        }
        if let Some((commands, _)) = &self.thread {
            // fails only if the thread died, which it logged
            let _ = commands.send(command);
        }
    }

    pub(super) fn shutdown(&mut self) {
        self.idle = None;
        let Some((commands, done)) = self.thread.take() else {
            return;
        };
        drop(commands);
        if done.recv_timeout(SHUTDOWN_WAIT) == Err(RecvTimeoutError::Timeout) {
            tracing::warn!("the FPS capture did not stop in time");
        }
    }
}

fn run(
    mut capturer: Box<dyn Capturer>,
    commands: &Receiver<Command>,
    meter: &Arc<Mutex<Meter>>,
    notify: &Notify,
) {
    let mut running: Option<Box<dyn Send>> = None;
    for command in commands {
        if matches!(command, Command::CleanUp) {
            if running.is_none() {
                capturer.clean_up();
            }
            continue;
        }
        // stops the capture before another one takes the session
        drop(running.take());
        let Command::Start { pid, generation } = command else {
            continue;
        };
        // already overtaken, as by a quick hide
        if lock(meter).generation != generation {
            continue;
        }
        let on_event = sink(meter.clone(), generation, notify.clone());
        let started = catch_unwind(AssertUnwindSafe(|| capturer.start(pid, on_event)))
            .unwrap_or(Err(CaptureError::Start));
        match started {
            Ok(capture) => running = Some(capture),
            Err(error) => fail(meter, generation, error, notify),
        }
    }
}

fn sink(meter: Arc<Mutex<Meter>>, generation: u64, notify: Notify) -> OnEvent {
    Box::new(move |event| match event {
        CaptureEvent::Frame(frame) => {
            let mut meter = lock(&meter);
            if meter.generation == generation {
                meter.frame(frame);
            }
        }
        CaptureEvent::Stopped(error) => fail(&meter, generation, error, &notify),
    })
}

fn fail(meter: &Mutex<Meter>, generation: u64, error: CaptureError, notify: &Notify) {
    {
        let mut meter = lock(meter);
        if meter.generation != generation {
            return;
        }
        meter.failure = Some(error);
    }
    notify();
}
