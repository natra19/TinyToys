//! System sound and microphone capture (WASAPI) for a recording.
//!
//! [`SoundCapture::open`] starts a thread that owns the devices. [`SoundCapture::begin`] connects
//! it to a recorder's [`SoundInput`]; from then on it delivers one continuous stream, silence
//! included, until [`SoundCapture::finish`] or drop closes the devices. The thread sleeps until a
//! device or a command wakes it, and at least every [`TICK`] to lay down silence, because a
//! loopback stream sends nothing while nothing plays.
//!
//! A device that is removed, disabled or no longer the default becomes silence and is reported
//! as lost; nothing switches to another device. Nothing of the sound or of device names is logged.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use tt_core::capture::audio::Source;

use crate::record::video::{SoundInput, clock};

mod devices;
mod pump;
mod signal;
mod wasapi;

#[cfg(test)]
mod tests;

pub use devices::{Microphone, microphones};
pub use pump::{SoundStatus, SourceState};

use pump::{Endpoint, Output, Pump};
use signal::Signal;

/// The longest the thread sleeps while recording.
const TICK: Duration = Duration::from_millis(50);
/// Longest a device is waited for, at the start and at the end.
const LIMIT: Duration = Duration::from_secs(10);

/// What the setup bar says when the microphone cannot be used.
pub const MICROPHONE_UNAVAILABLE: &str =
    "Microphone isn’t available. Check Windows privacy settings.";

/// Which sources a recording has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sources {
    pub system: bool,
    pub microphone: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MicrophoneProblem {
    #[error("Windows privacy settings refuse access")]
    Denied,
    #[error("there is no microphone")]
    Missing,
    #[error("the device failed with code {0:#010x}")]
    Failed(i32),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SoundError {
    /// Recording goes ahead without it only after the user turned it off.
    #[error("the microphone cannot be used: {0}")]
    Microphone(MicrophoneProblem),
    #[error("the sound thread did not start")]
    Thread,
}

/// What the sound thread tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundEvent {
    /// A source was lost.
    Changed(SoundStatus),
    /// The thread ended unexpectedly and the devices are closed: the recording should be
    /// finished.
    Failed,
}

enum Command {
    Begin(Output),
    Finish(Duration),
}

/// Opened devices, as the thread gets them.
struct Opened {
    endpoints: Vec<(Source, Box<dyn Endpoint>)>,
    /// Asked for and not there.
    lost: Vec<Source>,
    /// Kept alive as long as the devices are open.
    _keep: Box<dyn std::any::Any>,
}

/// The sound of one recording. Dropping it closes the devices.
pub struct SoundCapture {
    commands: Sender<Command>,
    signal: Arc<Signal>,
    status: Arc<pump::Board>,
    done: Receiver<()>,
    thread: Option<JoinHandle<()>>,
}

impl SoundCapture {
    /// Opens and starts the devices; blocks until they run, so call it off the UI thread. The
    /// microphone is opened only when asked for. A system sound that cannot be opened is
    /// reported as lost; a microphone that cannot be opened is an error. `on_event` is called
    /// on the sound thread; it must not finish or drop this value.
    pub fn open(
        sources: Sources,
        on_event: impl Fn(SoundEvent) + Send + 'static,
    ) -> Result<Self, SoundError> {
        let open = move |signal: &Arc<Signal>| devices::open(sources, signal);
        Self::launch(sources, open, on_event)
    }

    fn launch(
        sources: Sources,
        open: impl FnOnce(&Arc<Signal>) -> Result<Opened, SoundError> + Send + 'static,
        on_event: impl Fn(SoundEvent) + Send + 'static,
    ) -> Result<Self, SoundError> {
        let signal = Arc::new(Signal::new().map_err(|_| SoundError::Thread)?);
        let status = Arc::new(pump::Board::default());
        let (commands, received) = mpsc::channel();
        let (opening, ready) = mpsc::sync_channel(1);
        let (finished, done) = mpsc::channel::<()>();
        let shared = (Arc::clone(&signal), Arc::clone(&status));
        let thread = thread::Builder::new()
            .name("tt-record-audio".into())
            .spawn(move || {
                let (signal, status) = shared;
                let ran = catch_unwind(AssertUnwindSafe(|| {
                    // Declared first: COM outlives every device.
                    let _com = devices::Com::start();
                    let opened = match open(&signal) {
                        Ok(opened) => opened,
                        Err(error) => {
                            let _ = opening.send(Err(error));
                            return;
                        }
                    };
                    let mut pump = Pump::new(clock(), sources, &status);
                    for (source, endpoint) in opened.endpoints {
                        pump.add(source, endpoint);
                    }
                    for source in opened.lost {
                        pump.lose(source);
                    }
                    if opening.send(Ok(())).is_ok() {
                        run(&mut pump, &signal, &received, &on_event);
                    }
                }));
                if ran.is_err() {
                    tracing::error!("the recording's sound thread failed");
                    on_event(SoundEvent::Failed);
                }
                drop(finished);
            })
            .map_err(|_| SoundError::Thread)?;
        let mut this = Self {
            commands,
            signal,
            status,
            done,
            thread: Some(thread),
        };
        match ready.recv_timeout(LIMIT) {
            Ok(Ok(())) => Ok(this),
            Ok(Err(error)) => Err(error),
            Err(RecvTimeoutError::Disconnected) => Err(SoundError::Thread),
            Err(RecvTimeoutError::Timeout) => {
                // Stuck in a driver: it cannot be joined.
                this.thread = None;
                Err(SoundError::Thread)
            }
        }
    }

    pub fn status(&self) -> SoundStatus {
        self.status.read()
    }

    /// Starts delivering, beginning with what was captured since the devices were opened; the
    /// recorder leaves out what is from before its first picture.
    pub fn begin(&self, input: SoundInput) {
        self.deliver(Box::new(move |at, samples| input.push(at, samples)));
    }

    fn deliver(&self, output: Output) {
        // The thread is gone only after it reported its failure.
        let _ = self.commands.send(Command::Begin(output));
        self.signal.wake();
    }

    /// Delivers the rest up to now, closes the devices and joins the thread. Call it before
    /// stopping the recorder, which takes no sound afterwards. Dropping does the same.
    pub fn finish(self) {}
}

impl Drop for SoundCapture {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Finish(clock()));
        self.signal.wake();
        if self.done.recv_timeout(LIMIT) != Err(RecvTimeoutError::Timeout)
            && let Some(thread) = self.thread.take()
        {
            // A panic was caught and reported inside the thread.
            let _ = thread.join();
        }
    }
}

fn run(
    pump: &mut Pump<'_>,
    signal: &Signal,
    commands: &Receiver<Command>,
    on_event: &dyn Fn(SoundEvent),
) {
    loop {
        signal.wait(&pump.events(), TICK);
        for source in signal.take_lost() {
            pump.lose(source);
        }
        loop {
            match commands.try_recv() {
                Ok(Command::Begin(output)) => pump.begin(output),
                Ok(Command::Finish(at)) => return pump.finish(at),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        pump.turn(clock());
        if let Some(status) = pump.changed() {
            on_event(SoundEvent::Changed(status));
        }
    }
}
