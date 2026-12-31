//! A live DWM thumbnail of another window, drawn by Windows over one of our windows.
//! The app never receives its pixels.

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_VISIBLE,
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties,
};

use tt_core::switcher::PixelRect;

use crate::handle::hwnd;

mod own_window;
#[cfg(test)]
mod tests;

pub use own_window::{announce_pointer, round_corners, set_alpha, set_cloaked};

#[derive(Debug, thiserror::Error)]
pub enum ThumbnailError {
    #[error("window thumbnail: {0}")]
    Os(#[from] windows::core::Error),
}

/// Unregistered on drop. Nothing is shown until [`Thumbnail::show`].
#[derive(Debug)]
pub struct Thumbnail {
    id: isize,
}

impl Thumbnail {
    /// `destination` is a top-level window of this process.
    pub fn register(destination: isize, source: isize) -> Result<Self, ThumbnailError> {
        // SAFETY: stale or foreign handles make the call fail.
        let id = unsafe { DwmRegisterThumbnail(hwnd(destination), hwnd(source)) }?;
        Ok(Self { id })
    }

    /// Width and height of the source in physical px.
    pub fn source_size(&self) -> Result<(i32, i32), ThumbnailError> {
        // SAFETY: `id` is registered until drop.
        let size = unsafe { DwmQueryThumbnailSourceSize(self.id) }?;
        Ok((size.cx, size.cy))
    }

    /// Draws the whole source window into `at`, in the destination's client area.
    pub fn show(&self, at: PixelRect) -> Result<(), ThumbnailError> {
        self.update(DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE,
            rcDestination: RECT {
                left: at.x,
                top: at.y,
                right: at.x + at.width,
                bottom: at.y + at.height,
            },
            fVisible: true.into(),
            ..Default::default()
        })
    }

    /// Draws the whole source window into `at` with an initial DWM `opacity` (`0..=255`).
    pub fn show_with_opacity(&self, at: PixelRect, opacity: u8) -> Result<(), ThumbnailError> {
        self.update(DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
            rcDestination: RECT {
                left: at.x,
                top: at.y,
                right: at.x + at.width,
                bottom: at.y + at.height,
            },
            fVisible: true.into(),
            opacity,
            ..Default::default()
        })
    }

    /// Changes only the DWM thumbnail opacity (`0..=255`) without moving or scaling it.
    pub fn set_opacity(&self, opacity: u8) -> Result<(), ThumbnailError> {
        self.update(DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_OPACITY,
            opacity,
            ..Default::default()
        })
    }

    pub fn hide(&self) -> Result<(), ThumbnailError> {
        self.update(DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_VISIBLE,
            fVisible: false.into(),
            ..Default::default()
        })
    }

    fn update(&self, properties: DWM_THUMBNAIL_PROPERTIES) -> Result<(), ThumbnailError> {
        // SAFETY: `id` is registered until drop; the struct is read during the call only.
        unsafe { DwmUpdateThumbnailProperties(self.id, &properties) }?;
        Ok(())
    }
}

impl Drop for Thumbnail {
    fn drop(&mut self) {
        // SAFETY: this value is the only owner of the registration. Nothing to do on failure.
        let _ = unsafe { DwmUnregisterThumbnail(self.id) };
    }
}
