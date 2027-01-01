//! Thumbnails of files and the length of a video, as Windows knows them.

use std::path::Path;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::SIZE;
use windows::Win32::Storage::EnhancedStorage::PKEY_Media_Duration;
use windows::Win32::UI::Shell::{
    IShellItem2, IShellItemImageFactory, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY,
};
use windows::core::Interface;

use super::icons::{IconImage, pixels, retry_pending};
use super::{Apartment, ShellTarget, shell_item};
use crate::lane::Lane;

const TIMEOUT: Duration = Duration::from_secs(5);
const PENDING_LIMIT: Duration = Duration::from_millis(3000);
const PENDING_WAIT: Duration = Duration::from_millis(50);
/// Physical pixels of the longer side.
const SIZES: std::ops::RangeInclusive<u32> = 64..=768;
static LANE: Lane = Lane::new("tt-thumbnail");

/// The picture Windows shows for the file at `path`, fitting a `size` square, as straight-alpha
/// RGBA; never its icon. `None` when there is none. A file that is kept in the cloud would be
/// downloaded: do not ask for one. Blocks for at most five seconds.
pub fn load_thumbnail(path: &Path, size: u32) -> Option<IconImage> {
    let size = size.clamp(*SIZES.start(), *SIZES.end());
    let target = ShellTarget::File(path.to_path_buf());
    let read = LANE.run(TIMEOUT, move |_| read(&target, size));
    read.ok().flatten()
}

/// The length of a video. `None` when Windows cannot tell. Blocks for at most five seconds.
pub fn media_duration(path: &Path) -> Option<Duration> {
    let target = ShellTarget::File(path.to_path_buf());
    let read = LANE.run(TIMEOUT, move |_| duration_of(&target));
    read.ok().flatten()
}

fn read(target: &ShellTarget, size: u32) -> Option<IconImage> {
    let _apartment = Apartment::enter().ok()?;
    let factory: IShellItemImageFactory = shell_item(target).ok()?.cast().ok()?;
    let side = size as i32;
    let started = Instant::now();
    let bitmap = retry_pending(
        // SAFETY: the returned bitmap is owned by the caller and deleted by `pixels::take`.
        || unsafe {
            factory.GetImage(
                SIZE { cx: side, cy: side },
                SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK,
            )
        },
        || {
            let again = started.elapsed() < PENDING_LIMIT;
            if again {
                std::thread::sleep(PENDING_WAIT);
            }
            again
        },
    );
    bitmap
        .and_then(pixels::take)
        .inspect_err(|error| tracing::debug!(code = error.code().0, "no thumbnail"))
        .ok()
}

fn duration_of(target: &ShellTarget) -> Option<Duration> {
    let _apartment = Apartment::enter().ok()?;
    let item: IShellItem2 = shell_item(target).ok()?.cast().ok()?;
    // SAFETY: a documented property key; the item is alive for the call.
    let ticks = unsafe { item.GetUInt64(&PKEY_Media_Duration) }.ok()?;
    // 100 ns units
    Some(Duration::from_nanos(ticks.saturating_mul(100)))
}

#[cfg(test)]
mod tests;
