//! The frozen screen shared by Color Picker and Screen Capture: one GDI bitmap per monitor,
//! taken before anything of ours appears.
//!
//! Everything is in physical pixels. The pictures stay in memory and their content is never
//! logged.

use tt_core::capture::{Picture, Point, Rect};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC, HGDIOBJ, ROP_CODE,
    ReleaseDC, SRCCOPY, SelectObject,
};

use crate::grab::{self, DpiAware, FloatFrame, GrabError};
use crate::monitors;
use crate::window_style;

pub(crate) mod pixels;
#[cfg(test)]
mod tests;

/// A top-down 32-bit bitmap selected into its own memory DC.
pub(crate) struct Shot {
    bounds: window_style::Rect,
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
}

impl Shot {
    /// A black bitmap of the size of `bounds`.
    pub(crate) fn new(bounds: window_style::Rect) -> windows::core::Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: bounds.width,
                biHeight: -bounds.height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: `info` describes the bitmap and `bits` is a valid out pointer; the
        // DC is deleted again if no bitmap could be made.
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err(windows::core::Error::from_thread());
            }
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
                .inspect_err(|_| {
                    let _ = DeleteDC(dc);
                })?;
            let previous = SelectObject(dc, bitmap.into());
            Ok(Self {
                bounds,
                dc,
                bitmap,
                previous,
                bits: bits.cast(),
            })
        }
    }

    pub(crate) fn bounds(&self) -> window_style::Rect {
        self.bounds
    }

    /// The DC the bitmap is selected into, to paint from.
    pub(crate) fn dc(&self) -> HDC {
        self.dc
    }

    fn size(&self) -> usize {
        self.bounds.width as usize * self.bounds.height as usize * 4
    }

    /// The rows from the top, blue, green, red and a byte GDI leaves undefined.
    pub(crate) fn bgra(&self) -> &[u8] {
        // SAFETY: the DIB section has exactly `size` bytes and lives as long as
        // `self`; GDI was flushed after the only drawing into it.
        unsafe { std::slice::from_raw_parts(self.bits, self.size()) }
    }

    pub(crate) fn bgra_mut(&mut self) -> &mut [u8] {
        // SAFETY: as in `bgra`, and `&mut self` makes this the only view.
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.size()) }
    }
}

impl Drop for Shot {
    fn drop(&mut self) {
        // SAFETY: both were created by this value and are deleted once.
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Copies each area of the screen, layered windows included.
pub(crate) fn capture(areas: &[window_style::Rect]) -> windows::core::Result<Vec<Shot>> {
    // SAFETY: no preconditions. Lets a window that was just closed leave the screen.
    let _ = unsafe { DwmFlush() };
    // SAFETY: the DC of the whole screen, released below.
    let screen = unsafe { GetDC(None) };
    if screen.is_invalid() {
        return Err(windows::core::Error::from_thread());
    }
    let shots = areas.iter().map(|&area| copy(screen, area)).collect();
    // SAFETY: obtained above on this thread.
    unsafe { ReleaseDC(None, screen) };
    shots
}

fn copy(screen: HDC, bounds: window_style::Rect) -> windows::core::Result<Shot> {
    let shot = Shot::new(bounds)?;
    let operation = ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0);
    // SAFETY: both DCs are alive; GDI clips to the bitmap.
    unsafe {
        BitBlt(
            shot.dc,
            0,
            0,
            bounds.width,
            bounds.height,
            Some(screen),
            bounds.x,
            bounds.y,
            operation,
        )?;
        let _ = GdiFlush();
    }
    Ok(shot)
}

/// What an HDR monitor needs besides its GDI bitmap.
pub struct Hdr {
    /// The SDR white level in scRGB units: 1.0 is 80 nits.
    pub sdr_white: f32,
    /// `None` when Windows.Graphics.Capture gave nothing: keep the GDI picture and tell the
    /// user that colours may look washed out.
    pub frame: Option<FloatFrame>,
}

/// One monitor of a [`Frozen`] screen.
pub struct Screen {
    pub bounds: Rect,
    pub work: Rect,
    pub dpi: u32,
    pub primary: bool,
    /// Set for a monitor in HDR mode.
    pub hdr: Option<Hdr>,
    shot: Shot,
}

impl Screen {
    /// The GDI picture of this monitor, or what [`Frozen::replace`] put there.
    fn source(&self) -> (Rect, &[u8]) {
        (self.bounds, self.shot.bgra())
    }
}

/// Every monitor as it looked at one moment. Holds GDI objects: it stays on its thread and
/// is freed when dropped.
pub struct Frozen {
    screens: Vec<Screen>,
}

impl Frozen {
    /// Call before any window of ours appears. HDR monitors are then grabbed again through
    /// Windows.Graphics.Capture, which may take a moment each.
    pub fn take() -> Result<Self, GrabError> {
        let _dpi = DpiAware::enter();
        let displays = monitors::displays().map_err(|_| GrabError::NoMonitor)?;
        let areas: Vec<_> = displays.iter().map(|d| d.monitor.bounds).collect();
        let shots = capture(&areas)?;
        let screens = displays
            .into_iter()
            .zip(shots)
            .map(|(display, shot)| {
                let bounds = pixels::to_core(display.monitor.bounds);
                Screen {
                    bounds,
                    work: pixels::to_core(display.monitor.work),
                    dpi: display.monitor.dpi,
                    primary: display.primary,
                    hdr: hdr_of(bounds),
                    shot,
                }
            })
            .collect();
        Ok(Self { screens })
    }

    pub fn screens(&self) -> &[Screen] {
        &self.screens
    }

    /// The part `area` of the frozen desktop. Monitors are joined pixel for pixel; what is on
    /// no monitor stays transparent.
    pub fn picture(&self, area: Rect) -> Result<Picture, GrabError> {
        let sources: Vec<_> = self.screens.iter().map(Screen::source).collect();
        pixels::compose(area, &sources)
    }

    /// Like [`Frozen::picture`], copying only from monitors whose bounds are listed in
    /// `allowed`. Excluded monitors stay transparent (`[0, 0, 0, 0]`), identical to gaps
    /// between monitors.
    pub fn picture_from(&self, area: Rect, allowed: &[Rect]) -> Result<Picture, GrabError> {
        let sources: Vec<_> = self
            .screens
            .iter()
            .filter(|screen| allowed.contains(&screen.bounds))
            .map(Screen::source)
            .collect();
        pixels::compose(area, &sources)
    }

    /// Puts other pixels (tone mapped ones) on a monitor, for everything read from it later.
    /// `false`, and nothing changes, when the index or the size does not fit.
    pub fn replace(&mut self, screen: usize, picture: &Picture) -> bool {
        let Some(screen) = self.screens.get_mut(screen) else {
            return false;
        };
        let fits =
            (picture.width(), picture.height()) == (screen.bounds.width, screen.bounds.height);
        if fits {
            screen.shot.bgra_mut().copy_from_slice(picture.bgra());
        }
        fits
    }
}

fn hdr_of(bounds: Rect) -> Option<Hdr> {
    let centre = Point {
        x: bounds.origin.x.saturating_add_unsigned(bounds.width / 2),
        y: bounds.origin.y.saturating_add_unsigned(bounds.height / 2),
    };
    let colour = grab::monitor_colour(centre)
        .inspect_err(|error| tracing::warn!(%error, "the colour mode of a monitor is unknown"))
        .ok()?;
    colour.hdr.then(|| Hdr {
        sdr_white: colour.sdr_white,
        frame: grab::monitor_float(centre)
            .inspect_err(|error| tracing::warn!(%error, "no HDR frame"))
            .ok(),
    })
}
