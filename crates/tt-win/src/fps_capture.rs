//! Frame times of one process, read from the pinned PresentMon console program.
//!
//! PresentMon is started by full path from the folder of our own executable, in a
//! kill-on-close job. Nothing here opens the captured process, but PresentMon
//! 2.6.1 does: with `PROCESS_QUERY_LIMITED_INFORMATION`, keeping the handle while
//! it captures. The alternative is an own ETW consumer. The trace session
//! has one fixed name because it outlives a killed process.

use std::os::windows::io::{AsHandle, AsRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::WaitForSingleObject;

mod child;
mod csv;
mod reader;
mod session;

/// File name of the bundled program; `apps/tinytoys/build.rs` puts it next to the app.
const PROGRAM: &str = "PresentMon-2.6.1-x64.exe";
const SESSION: &str = "TinyToys-FPS";
/// How long PresentMon gets to leave after its session is stopped.
const STOP_GRACE: Duration = Duration::from_millis(500);
/// How long to wait for the reader after the job is closed.
const JOIN_LIMIT: Duration = Duration::from_secs(2);

/// One presented frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// Time of the present, counted from the start of the capture session.
    pub at: Duration,
    /// Time since the previous present of the same swap chain.
    pub interval_ms: f64,
    /// Which swap chain of the process presented it; 0 if PresentMon did not say.
    pub swap_chain: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CaptureError {
    #[error("access to event tracing was refused")]
    AccessDenied,
    #[error("frame capture could not start")]
    Start,
    #[error("frame capture ended")]
    Ended,
}

/// What a running capture reports, on its own thread.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CaptureEvent {
    Frame(Frame),
    /// The capture ended by itself; nothing follows. Not sent after a stop.
    Stopped(CaptureError),
}

/// Which capture the session belongs to, and whether that one still runs.
#[derive(Default)]
struct Owner {
    latest: u64,
    running: bool,
}

/// The trace session shared by all captures: how to stop it, and which capture
/// started it last, so that dropping an old capture leaves the new session alone.
/// The lock is held over a stop, so that no start comes in between.
#[derive(Clone)]
struct Session {
    stop: Arc<dyn Fn() + Send + Sync>,
    owner: Arc<Mutex<Owner>>,
}

impl Session {
    fn system() -> Self {
        static OWNER: LazyLock<Arc<Mutex<Owner>>> = LazyLock::new(Arc::default);
        Self {
            stop: Arc::new(|| session::stop(SESSION)),
            owner: Arc::clone(&OWNER),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Owner> {
        self.owner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Stops what is left over and returns the number of the new capture.
    fn claim(&self) -> u64 {
        let mut owner = self.lock();
        owner.latest += 1;
        owner.running = true;
        (self.stop)();
        owner.latest
    }

    /// Stops the session unless a newer capture has taken it.
    fn stop_if_latest(&self, generation: u64, ended: bool) {
        let mut owner = self.lock();
        if owner.latest == generation {
            owner.running &= !ended;
            (self.stop)();
        }
    }

    fn stop_leftover(&self) {
        let owner = self.lock();
        if !owner.running {
            (self.stop)();
        }
    }
}

/// Stops a session that a killed run of the app left behind. Does nothing while a
/// capture of this process runs, and Windows refuses it without access.
pub fn stop_leftover_session() {
    Session::system().stop_leftover();
}

/// False if the process still runs after `JOIN_LIMIT`.
fn wait_gone(process: &OwnedHandle) -> bool {
    let handle = HANDLE(process.as_raw_handle());
    let limit = JOIN_LIMIT.as_millis() as u32;
    // SAFETY: the handle is owned by `process`.
    unsafe { WaitForSingleObject(handle, limit) == WAIT_OBJECT_0 }
}

/// A running capture. Dropping it stops it.
pub struct Capture {
    session: Session,
    generation: u64,
    stopping: Arc<AtomicBool>,
    job: Option<child::Job>,
    done: Receiver<()>,
    reader: Option<JoinHandle<()>>,
    /// To know when the process is gone: only then can it not start a session.
    process: Option<OwnedHandle>,
    #[cfg(test)]
    identity: (u32, u64),
}

impl Capture {
    /// Starts capturing the frames of `pid`. A refusal by Windows arrives later
    /// as `Stopped(AccessDenied)`. `on_event` must return quickly: stopping or
    /// dropping the capture from inside it, or blocking in it, makes a stop wait
    /// its full few seconds.
    pub fn start(
        pid: u32,
        on_event: impl FnMut(CaptureEvent) + Send + 'static,
    ) -> Result<Self, CaptureError> {
        // PresentMon reads process 0 as "every process"
        if pid == 0 {
            return Err(CaptureError::Start);
        }
        let mut command = Command::new(program_path()?);
        command
            .args(["--process_id", &pid.to_string()])
            .args(["--output_stdout", "--no_console_stats"])
            .args(["--session_name", SESSION])
            .args(["--stop_existing_session", "--terminate_on_proc_exit"]);
        Self::launch(command, Session::system(), on_event)
    }

    fn launch(
        mut command: Command,
        session: Session,
        on_event: impl FnMut(CaptureEvent) + Send + 'static,
    ) -> Result<Self, CaptureError> {
        let generation = session.claim();
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let failed = |process: Option<&OwnedHandle>| {
            if let Some(process) = process {
                wait_gone(process);
            }
            session.stop_if_latest(generation, true);
            CaptureError::Start
        };
        let (child, job) = child::spawn(&mut command).map_err(|error| {
            tracing::warn!(code = ?error.raw_os_error(), "PresentMon did not start");
            failed(None)
        })?;
        #[cfg(test)]
        let identity = child::identity(&child);
        // without the handle the last stop could come before the process is gone
        let process = child.as_handle().try_clone_to_owned().ok();
        let stopping = Arc::new(AtomicBool::new(false));
        let (finished, done) = channel();
        let reader = match reader::spawn(child, Arc::clone(&stopping), finished, on_event) {
            Ok(reader) => reader,
            Err(_) => {
                drop(job);
                return Err(failed(process.as_ref()));
            }
        };
        Ok(Self {
            session,
            generation,
            stopping,
            job: Some(job),
            done,
            reader: Some(reader),
            process,
            #[cfg(test)]
            identity,
        })
    }

    /// Stops the session and ends PresentMon. Waits a few seconds at most.
    pub fn stop(&mut self) {
        let Some(job) = self.job.take() else {
            return;
        };
        self.stopping.store(true, Ordering::SeqCst);
        // the clean way out for PresentMon
        self.session.stop_if_latest(self.generation, false);
        // a timeout only means the job has to end the process
        let _ = self.done.recv_timeout(STOP_GRACE);
        drop(job);
        if !self.process.as_ref().is_some_and(wait_gone) {
            tracing::warn!("PresentMon was not seen to end");
        }
        // PresentMon may have started the session after the first stop
        self.session.stop_if_latest(self.generation, true);
        // the sender is dropped when the reader thread ends, however it ends
        let ended = loop {
            match self.done.recv_timeout(JOIN_LIMIT) {
                Ok(()) => {}
                Err(error) => break error == RecvTimeoutError::Disconnected,
            }
        };
        match self.reader.take() {
            // a panic was already caught and logged in the thread
            Some(reader) if ended => drop(reader.join()),
            _ => tracing::warn!("the frame reader did not end in time"),
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop();
    }
}

fn program_path() -> Result<PathBuf, CaptureError> {
    let own = std::env::current_exe().map_err(|_| CaptureError::Start)?;
    let path = own.with_file_name(PROGRAM);
    if path.is_file() {
        Ok(path)
    } else {
        tracing::warn!("PresentMon is missing next to the app");
        Err(CaptureError::Start)
    }
}

#[cfg(test)]
mod tests;
