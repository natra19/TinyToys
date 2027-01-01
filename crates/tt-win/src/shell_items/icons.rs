//! Shell icons as straight-alpha RGBA.

use std::path::Path;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::UI::Shell::{IShellItemImageFactory, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY};
use windows::core::Interface;

use super::location::{self, Location};
use super::{Apartment, ShellTarget, links, shell_item};
use crate::lane::Lane;

const TIMEOUT: Duration = Duration::from_secs(3);
/// "The data is not yet available": the shell is still reading the icon.
const E_PENDING: windows::core::HRESULT = windows::core::HRESULT(0x8000_000A_u32 as i32);
/// How long an icon that is not ready yet is asked for again. Under `TIMEOUT`, so that the
/// thread ends by itself and is not counted as stuck.
const PENDING_LIMIT: Duration = Duration::from_millis(2500);
const PENDING_WAIT: Duration = Duration::from_millis(50);
const SIZES: std::ops::RangeInclusive<u32> = 16..=256;
static LANE: Lane = Lane::new("qa-icons");

pub(super) mod pixels;
#[cfg(test)]
mod tests;
pub(crate) mod unframe;

/// Top-down RGBA with straight (not premultiplied) alpha.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Which of the UI's own icons stands for a target whose icon is not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generic {
    Document,
    Folder,
    App,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Icon {
    Image(IconImage),
    Generic(Generic),
}

/// The icon of `target` at `size` physical pixels (kept within 16 to 256). Network targets are
/// not touched and give a generic icon, as does every failure. Blocks for at most three
/// seconds.
pub fn load_icon(target: &ShellTarget, size: u32) -> Icon {
    let generic = Icon::Generic(match target {
        ShellTarget::App(_) => Generic::App,
        ShellTarget::File(_) => Generic::Document,
        ShellTarget::Folder(_) => Generic::Folder,
    });
    let size = size.clamp(*SIZES.start(), *SIZES.end());
    let target = target.clone();
    let loaded = LANE.run(TIMEOUT, move |_| read_icon(&target, size));
    loaded.ok().flatten().map_or(generic, Icon::Image)
}

fn read_icon(target: &ShellTarget, size: u32) -> Option<IconImage> {
    if let ShellTarget::File(path) | ShellTarget::Folder(path) = target
        && location::of(path) != Location::Local
    {
        return None;
    }
    let _apartment = Apartment::enter().ok()?;
    if let ShellTarget::File(path) = target
        && points_away(path)
    {
        return None;
    }
    let started = Instant::now();
    retry_pending(
        || image_of(target, size),
        || {
            let again = started.elapsed() < PENDING_LIMIT;
            if again {
                std::thread::sleep(PENDING_WAIT);
            }
            again
        },
    )
    .inspect_err(|error| tracing::debug!(code = error.code().0, "no icon"))
    .ok()
}

/// The shell answers `E_PENDING` while it is still reading an icon. Asks again for as long as
/// `wait` says there is time.
pub(super) fn retry_pending<T>(
    mut ask: impl FnMut() -> windows::core::Result<T>,
    mut wait: impl FnMut() -> bool,
) -> windows::core::Result<T> {
    loop {
        match ask() {
            Err(error) if error.code() == E_PENDING && wait() => {}
            answer => return answer,
        }
    }
}

/// Whether drawing a shortcut's icon would read a network path.
fn points_away(path: &Path) -> bool {
    if !links::has_extension(path, "lnk") {
        return false;
    }
    let link = links::read(path).unwrap_or_default();
    [link.target, link.icon]
        .into_iter()
        .flatten()
        // relative icon locations are looked up in the system folders
        .filter(|path| path.has_root())
        .any(|path| location::of(&path) != Location::Local)
}

/// The highest native icon size asked from the shell before a single premultiplied resample.
const FETCH_SIZE: u32 = 256;

fn image_of(target: &ShellTarget, size: u32) -> windows::core::Result<IconImage> {
    let ask = size.max(FETCH_SIZE).min(*SIZES.end());
    let raw = pixels::take(bitmap_of(target, ask)?).map(unframe::unframed)?;
    if raw.width == size && raw.height == size {
        return Ok(raw);
    }
    let Some(rgba) =
        tt_core::resample::resize_rgba(&raw.rgba, (raw.width, raw.height), (size, size))
    else {
        return Ok(raw);
    };
    Ok(IconImage {
        width: size,
        height: size,
        rgba,
    })
}

/// The caller owns the bitmap.
fn bitmap_of(target: &ShellTarget, size: u32) -> windows::core::Result<HBITMAP> {
    let factory: IShellItemImageFactory = shell_item(target)?.cast()?;
    let side = size as i32;
    // SAFETY: the returned bitmap is owned by the caller and deleted by `pixels::take`.
    unsafe {
        factory.GetImage(
            SIZE { cx: side, cy: side },
            SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
        )
    }
}
