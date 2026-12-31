//! Frames from Windows.Graphics.Capture: one for a still, many for scrolling and recording.

use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use tt_core::capture::{Point, Rect};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint};
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindow};
use windows::core::{Interface, factory};

use super::device::Device;
use super::{DpiAware, GrabError};
use crate::handle::hwnd;

/// One frame held by us, one being filled.
const BUFFERS: i32 = 2;

/// What to capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The monitor under this point.
    Monitor(Point),
    /// A top-level window by its handle value.
    Window(isize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    /// 8-bit, blue green red alpha, premultiplied.
    Bgra8,
    /// scRGB half floats, as [`super::FloatFrame`].
    Float16,
}

impl PixelFormat {
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Bgra8 => 4,
            Self::Float16 => 8,
        }
    }

    fn directx(self) -> DirectXPixelFormat {
        match self {
            Self::Bgra8 => DirectXPixelFormat::B8G8R8A8UIntNormalized,
            Self::Float16 => DirectXPixelFormat::R16G16B16A16Float,
        }
    }
}

/// A running capture, stopped on drop. It stays on the thread that started it.
///
/// Windows sends a first frame at once and further ones only when something changed.
pub struct FrameSource {
    device: Device,
    winrt: IDirect3DDevice,
    // Kept alive for its `Closed` event.
    _item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
    format: PixelFormat,
    woken: Receiver<()>,
    closed: Arc<AtomicBool>,
    _thread: PhantomData<*const ()>,
}

/// One frame. Its pixels stay on the graphics card until [`Frame::read`].
pub struct Frame {
    device: Device,
    texture: ID3D11Texture2D,
    width: u32,
    height: u32,
    format: PixelFormat,
    time: Duration,
    /// Returns the buffer to the capture when dropped.
    frame: Direct3D11CaptureFrame,
}

impl FrameSource {
    /// `cursor` asks for the mouse pointer in the frames; builds that cannot choose show it.
    /// The yellow border is turned off where Windows allows it.
    pub fn start(source: Source, format: PixelFormat, cursor: bool) -> Result<Self, GrabError> {
        // WinRT needs an apartment; this leaves threads that have one as they are.
        static MTA: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        // SAFETY: no preconditions.
        MTA.get_or_init(|| unsafe { CoIncrementMTAUsage() }.is_ok());
        let _dpi = DpiAware::enter();
        if !GraphicsCaptureSession::IsSupported().unwrap_or(false) {
            return Err(GrabError::Unsupported);
        }
        let item = item(source)?;
        let size = item.Size()?;
        if size.Width <= 0 || size.Height <= 0 {
            return Err(GrabError::NotCapturable);
        }
        let device = Device::new()?;
        let winrt = device.winrt()?;
        let pool =
            Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, format.directx(), BUFFERS, size)
                .map_err(|e| device.explain(e.into()))?;
        let session = pool.CreateCaptureSession(&item)?;
        let (wake, woken) = mpsc::sync_channel(1);
        let closed = Arc::new(AtomicBool::new(false));
        let arrived = wake.clone();
        // A full channel already has a wake-up waiting.
        pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
            let _ = arrived.try_send(());
            Ok(())
        }))?;
        let ended = Arc::clone(&closed);
        item.Closed(&TypedEventHandler::new(move |_, _| {
            ended.store(true, SeqCst);
            let _ = wake.try_send(());
            Ok(())
        }))?;
        // Both are missing on older builds: then the pointer and the border stay.
        let _ = session.SetIsCursorCaptureEnabled(cursor);
        let _ = session.SetIsBorderRequired(false);
        let this = Self {
            device,
            winrt,
            _item: item,
            pool,
            session,
            size,
            format,
            woken,
            closed,
            _thread: PhantomData,
        };
        this.session
            .StartCapture()
            .map_err(|e| this.device.explain(e.into()))?;
        Ok(this)
    }

    /// The newest frame, waiting at most `timeout`; older ones are dropped. `Ok(None)` when
    /// nothing changed in that time.
    pub fn next(&mut self, timeout: Duration) -> Result<Option<Frame>, GrabError> {
        let deadline = Instant::now() + timeout;
        // A frame of a source that grew, kept in case no frame of the new size follows.
        let mut clipped = None;
        loop {
            let mut newest = None;
            // An empty pool is reported as an error too; a lost device is checked below.
            // No more than the pool holds, so that a fast source cannot keep us here.
            for _ in 0..BUFFERS {
                let Ok(frame) = self.pool.TryGetNextFrame() else {
                    break;
                };
                newest = Some(frame);
            }
            if let Some(frame) = newest {
                let content = frame.ContentSize()?;
                let frame = self.wrap(frame, content)?;
                if content == self.size {
                    return Ok(Some(frame));
                }
                let grew = content.Width > self.size.Width || content.Height > self.size.Height;
                self.resize(content)?;
                if !grew {
                    return Ok(Some(frame));
                }
                clipped = Some(frame);
                continue;
            }
            if self.closed.load(SeqCst) {
                return Err(GrabError::Closed);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || self.woken.recv_timeout(left).is_err() {
                return if self.device.lost() {
                    Err(GrabError::DeviceLost)
                } else {
                    Ok(clipped)
                };
            }
        }
    }

    fn resize(&mut self, size: SizeInt32) -> Result<(), GrabError> {
        if size.Width <= 0 || size.Height <= 0 {
            return Ok(());
        }
        self.pool
            .Recreate(&self.winrt, self.format.directx(), BUFFERS, size)
            .map_err(|e| self.device.explain(e.into()))?;
        self.size = size;
        Ok(())
    }

    fn wrap(&self, frame: Direct3D11CaptureFrame, content: SizeInt32) -> Result<Frame, GrabError> {
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
        // SAFETY: the surface of a capture frame is a 2D texture; a failure is reported.
        let texture: ID3D11Texture2D = unsafe { access.GetInterface() }?;
        // 100 ns units since the system started.
        let ticks = frame.SystemRelativeTime()?.duration;
        Ok(Frame {
            device: self.device.clone(),
            texture,
            // The buffer may be smaller than what was drawn into it, or larger.
            width: content.Width.clamp(0, self.size.Width) as u32,
            height: content.Height.clamp(0, self.size.Height) as u32,
            format: self.format,
            time: Duration::from_nanos(ticks.max(0) as u64 * 100),
            frame,
        })
    }
}

impl Drop for FrameSource {
    fn drop(&mut self) {
        // Nothing to do on failure; releasing the objects ends the capture too.
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

impl Frame {
    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn format(&self) -> PixelFormat {
        self.format
    }

    /// When the frame was composed, on the performance counter's clock.
    pub fn time(&self) -> Duration {
        self.time
    }

    /// Copies the pixels of `area` only, in pixels of the frame from its top left corner.
    /// [`GrabError::Empty`] when it is not inside the frame.
    pub fn read_area(&self, area: Rect) -> Result<Vec<u8>, GrabError> {
        let (Ok(left), Ok(top)) = (u32::try_from(area.left()), u32::try_from(area.top())) else {
            return Err(GrabError::Empty);
        };
        if area.right() > i64::from(self.width) || area.bottom() > i64::from(self.height) {
            return Err(GrabError::Empty);
        }
        self.device.read(
            &self.texture,
            (left, top),
            area.width,
            area.height,
            self.format.bytes_per_pixel(),
        )
    }

    /// Copies the pixels to memory, rows from the top without padding.
    pub fn read(&self) -> Result<Vec<u8>, GrabError> {
        self.device.read(
            &self.texture,
            (0, 0),
            self.width,
            self.height,
            self.format.bytes_per_pixel(),
        )
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        let _ = self.frame.Close();
    }
}

fn item(source: Source) -> Result<GraphicsCaptureItem, GrabError> {
    let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    match source {
        Source::Monitor(at) => {
            // SAFETY: no preconditions.
            let monitor =
                unsafe { MonitorFromPoint(POINT { x: at.x, y: at.y }, MONITOR_DEFAULTTONULL) };
            if monitor.is_invalid() {
                return Err(GrabError::Empty);
            }
            // SAFETY: a stale handle makes the call fail.
            Ok(unsafe { interop.CreateForMonitor(monitor) }?)
        }
        Source::Window(window) => {
            let window = hwnd(window);
            // SAFETY: any handle value may be queried.
            let gone = unsafe { !IsWindow(Some(window)).as_bool() || IsIconic(window).as_bool() };
            if gone {
                return Err(GrabError::NotCapturable);
            }
            // SAFETY: a handle that stopped being valid makes the call fail.
            Ok(unsafe { interop.CreateForWindow(window) }?)
        }
    }
}
