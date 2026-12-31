//! Grabbing monitors and windows (GDI and Windows.Graphics.Capture) and listing windows.
//!
//! Places are physical pixels of the virtual desktop. Pictures stay in memory and their
//! content is never logged. The frozen screen for the overlay is [`crate::frozen`].

use std::time::Duration;

use tt_core::capture::{Picture, Point, Rect};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};

use crate::frozen::{self, pixels};
use crate::monitors;

mod colour;
mod device;
mod stream;
#[cfg(test)]
mod tests;
mod window_list;
pub(crate) use window_list::{cloaked, exe_path};

pub use colour::{MonitorColour, monitor_colour};
pub use stream::{Frame, FrameSource, PixelFormat, Source};
pub use window_list::{
    CaptureWindow, all_windows, window_frame, window_icon, window_title, windows,
};

/// Longest a single grab waits for its frame.
const FIRST_FRAME: Duration = Duration::from_secs(1);

#[derive(Debug, thiserror::Error)]
pub enum GrabError {
    /// Also a locked session or the secure desktop.
    #[error("the screen could not be captured: {0}")]
    Os(#[from] windows::core::Error),
    #[error("no monitor could be listed")]
    NoMonitor,
    #[error("the area is empty or on no monitor")]
    Empty,
    #[error("not enough memory for this picture")]
    Memory,
    /// Windows.Graphics.Capture is not there (old build, remote session, policy).
    #[error("this Windows cannot capture windows")]
    Unsupported,
    #[error("the window is gone or minimized")]
    NotCapturable,
    #[error("no frame arrived in time")]
    NoFrame,
    #[error("what was being captured was closed")]
    Closed,
    #[error("the graphics device was lost")]
    DeviceLost,
}

/// The raw pixels of an HDR grab: scRGB (linear, sRGB primaries, 1.0 = 80 nits) as
/// `R16G16B16A16_FLOAT`, so four half floats per pixel in the order red, green, blue, alpha,
/// each in two little-endian bytes. Rows from the top without padding: `data` holds
/// `width * height * 8` bytes. Alpha is premultiplied; a monitor is opaque.
#[derive(Clone, PartialEq, Eq)]
pub struct FloatFrame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl std::fmt::Debug for FloatFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FloatFrame({}x{})", self.width, self.height)
    }
}

/// Makes this thread see physical pixels until dropped.
pub(crate) struct DpiAware(DPI_AWARENESS_CONTEXT);

impl DpiAware {
    pub(crate) fn enter() -> Self {
        // SAFETY: affects this thread only.
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}

impl Drop for DpiAware {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: the context this thread had before.
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
}

/// The screen as it is now, through GDI. Monitors are joined pixel for pixel; what is on no
/// monitor stays transparent. On an HDR monitor the colours may look washed out; see
/// [`monitor_float`].
pub fn region(area: Rect) -> Result<Picture, GrabError> {
    let _dpi = DpiAware::enter();
    let parts: Vec<_> = monitors::displays()
        .map_err(|_| GrabError::NoMonitor)?
        .iter()
        .filter_map(|d| pixels::intersect(area, pixels::to_core(d.monitor.bounds)))
        .collect();
    if parts.is_empty() {
        return Err(GrabError::Empty);
    }
    let areas = parts
        .iter()
        .map(|&part| pixels::to_window(part).ok_or(GrabError::Memory))
        .collect::<Result<Vec<_>, _>>()?;
    let shots = frozen::capture(&areas)?;
    let sources: Vec<_> = parts
        .iter()
        .zip(&shots)
        .map(|(&part, shot)| (part, shot.bgra()))
        .collect();
    pixels::compose(area, &sources)
}

/// The whole monitor under `at`, through GDI.
pub fn monitor(at: Point) -> Result<Picture, GrabError> {
    let _dpi = DpiAware::enter();
    let bounds = monitors::displays()
        .map_err(|_| GrabError::NoMonitor)?
        .iter()
        .map(|d| pixels::to_core(d.monitor.bounds))
        .find(|&b| contains(b, at))
        .ok_or(GrabError::Empty)?;
    region(bounds)
}

/// One Windows.Graphics.Capture frame of the monitor under `at`, without the cursor.
pub fn monitor_float(at: Point) -> Result<FloatFrame, GrabError> {
    let (width, height, data) = one_frame(Source::Monitor(at), PixelFormat::Float16)?;
    Ok(FloatFrame {
        width,
        height,
        data,
    })
}

/// A window by itself, also when covered, with its rounded corners transparent and without
/// shadow or cursor. The size is that of the frame Windows gives. On any error the caller
/// crops the frozen screen to the window's bounds instead.
pub fn window(window: isize) -> Result<Picture, GrabError> {
    let (width, height, mut data) = one_frame(Source::Window(window), PixelFormat::Bgra8)?;
    pixels::unpremultiply(&mut data);
    Picture::new(width, height, data).ok_or(GrabError::Memory)
}

fn contains(area: Rect, at: Point) -> bool {
    pixels::intersect(
        area,
        Rect {
            origin: at,
            width: 1,
            height: 1,
        },
    )
    .is_some()
}

/// A lost device is tried once more with a new one.
fn one_frame(source: Source, format: PixelFormat) -> Result<(u32, u32, Vec<u8>), GrabError> {
    let grab = || {
        let mut frames = FrameSource::start(source, format, false)?;
        let frame = frames.next(FIRST_FRAME)?.ok_or(GrabError::NoFrame)?;
        Ok((frame.width(), frame.height(), frame.read()?))
    };
    match grab() {
        Err(GrabError::DeviceLost) => grab(),
        other => other,
    }
}
