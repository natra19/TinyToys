//! The threads that drain PresentMon's two pipes.

use std::io::{self, BufReader, Read};
use std::os::windows::io::AsRawHandle;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::{Child, ChildStderr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{Builder, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::WaitForSingleObject;

use super::csv::{Columns, Lines};
use super::{CaptureError, CaptureEvent};

/// How much of the error output is kept to find the reason of a failure.
const ERROR_LIMIT: u64 = 8 * 1024;
/// How long a process that closed its output gets to exit.
const EXIT_WAIT_MS: u32 = 1000;
const ERRORS_WAIT: Duration = Duration::from_millis(500);

/// `finished` is dropped when the thread ends, which tells the owner.
pub(super) fn spawn(
    mut child: Child,
    stopping: Arc<AtomicBool>,
    finished: Sender<()>,
    mut on_event: impl FnMut(CaptureEvent) + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    let errors = child.stderr.take().map(drain).transpose()?;
    Builder::new().name("fps-capture".into()).spawn(move || {
        let _finished = finished;
        let run = AssertUnwindSafe(|| read(child, errors, &stopping, &mut on_event));
        if catch_unwind(run).is_err() {
            tracing::error!("the frame reader panicked");
        }
    })
}

/// Keeps the start of the error output and throws the rest away, so the pipe never fills.
fn drain(mut pipe: ChildStderr) -> io::Result<Receiver<Vec<u8>>> {
    let (sender, receiver) = channel();
    Builder::new()
        .name("fps-capture-errors".into())
        .spawn(move || {
            let mut kept = Vec::new();
            // a broken pipe leaves what was read so far
            let _ = (&mut pipe).take(ERROR_LIMIT).read_to_end(&mut kept);
            let _ = io::copy(&mut pipe, &mut io::sink());
            // nobody listens after a stop
            let _ = sender.send(kept);
        })?;
    Ok(receiver)
}

fn read(
    mut child: Child,
    errors: Option<Receiver<Vec<u8>>>,
    stopping: &AtomicBool,
    on_event: &mut impl FnMut(CaptureEvent),
) {
    let mut columns = None;
    if let Some(output) = child.stdout.take() {
        let mut lines = Lines::new(BufReader::new(output));
        while let Some(line) = lines.next_line() {
            match &columns {
                None => columns = Columns::from_header(&line),
                Some(columns) => {
                    if let Some(frame) = columns.frame(&line)
                        && !stopping.load(Ordering::SeqCst)
                    {
                        on_event(CaptureEvent::Frame(frame));
                    }
                }
            }
        }
    }
    let code = exit_code(&mut child);
    if stopping.load(Ordering::SeqCst) {
        return;
    }
    let errors = errors.and_then(|errors| errors.recv_timeout(ERRORS_WAIT).ok());
    let reason = classify(code, &errors.unwrap_or_default(), columns.is_some());
    tracing::warn!(?code, %reason, "PresentMon ended");
    on_event(CaptureEvent::Stopped(reason));
}

/// `None` if it had to be ended here.
fn exit_code(child: &mut Child) -> Option<i32> {
    // SAFETY: the handle is owned by `child`.
    let _ = unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), EXIT_WAIT_MS) };
    if let Ok(Some(status)) = child.try_wait() {
        return status.code();
    }
    // our own child, by its handle
    let _ = child.kill();
    let _ = child.wait();
    None
}

/// PresentMon 2.6.1 exits with 6 and writes `access denied` when the account may
/// not start a session. It writes UTF-16 to a file and bytes to a pipe.
fn classify(code: Option<i32>, errors: &[u8], captured: bool) -> CaptureError {
    let text: Vec<u8> = errors.iter().copied().filter(|&byte| byte != 0).collect();
    let text = String::from_utf8_lossy(&text).to_ascii_lowercase();
    if code != Some(0) && text.contains("access denied") {
        CaptureError::AccessDenied
    } else if captured || code == Some(0) {
        CaptureError::Ended
    } else {
        CaptureError::Start
    }
}
