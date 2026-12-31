//! Decoded pictures of a file, at a time or one after the other. Silent.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use tt_core::capture::temp_names::{PREVIEW_PREFIX, PREVIEW_SUFFIX};
use windows::Win32::Media::MediaFoundation::*;

use super::pixels::{Layout, fit, rgba};
use super::source::{self, Index, Sample, Ticks, time};
use super::{Info, ReadError, check, trim};
use crate::record::video::available;
use crate::record::video::mf::{Runtime, clock, ticks};

/// One picture, ready to show.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    /// From the first picture of the file.
    pub time: Duration,
    pub width: u32,
    pub height: u32,
    /// Rows from the top without padding, opaque.
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Picture({}x{} at {:?})",
            self.width, self.height, self.time
        )
    }
}

/// The copy that is decoded in place of a fragmented file, deleted with it.
struct Copy(PathBuf);

impl Copy {
    fn make(source: &Path, temp: &Path, cancel: &AtomicBool) -> Result<Self, ReadError> {
        std::fs::create_dir_all(temp)?;
        let path = temp.join(format!(
            "{PREVIEW_PREFIX}{}-{}{PREVIEW_SUFFIX}",
            std::process::id(),
            clock().as_nanos()
        ));
        trim::plain_copy(source, &path, cancel)?;
        Ok(Self(path))
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        // One that stays is removed at the next start.
        if let Err(error) = std::fs::remove_file(&self.0) {
            tracing::warn!(kind = ?error.kind(), "couldn't delete the preview copy");
        }
    }
}

/// An open file. Dropping it closes it.
pub struct Preview {
    // Released before the runtime below.
    reader: IMFSourceReader,
    native: IMFMediaType,
    video: u32,
    index: Index,
    layout: Layout,
    /// The decoder changed its format and `layout` has not been read again.
    stale: bool,
    info: Info,
    most: (u32, u32),
    /// The frame shown last, and whether the reader stands right after it.
    shown: Option<usize>,
    in_place: bool,
    // Deleted after the reader has let go of it.
    _copy: Option<Copy>,
    _runtime: Runtime,
}

impl Preview {
    /// Opens the file and lists its frames. Pictures are made at most `most` large. A
    /// fragmented file is first copied into `temp` (about its size on disk), because seeking in
    /// it gives wrong times. Blocks for as long as that takes.
    pub fn open(
        path: &Path,
        temp: &Path,
        most: (u32, u32),
        cancel: &AtomicBool,
    ) -> Result<Self, ReadError> {
        if !available() {
            return Err(ReadError::NoMediaFoundation);
        }
        let bytes = source::probe(path)?;
        let runtime = Runtime::start()?;
        let copy = match source::fragmented(path)? {
            true => Some(Copy::make(path, temp, cancel)?),
            false => None,
        };
        // Times and key frames are those of the file that is decoded.
        let decoded = copy.as_ref().map_or(path, |copy| copy.0.as_path());
        let listing = source::open(path)?;
        let sound = !source::streams(&listing)?.sound.is_empty();
        let listing = source::open(decoded)?;
        let streams = source::streams(&listing)?;
        let (width, height) = source::frame_size(&streams.video_type)?;
        let index = Index::read(&listing, &streams, cancel)?;
        drop(listing);
        let reader = source::open(decoded)?;
        source::select(&reader, &[Some(streams.video)])?;
        decode_to_nv12(&reader, streams.video)?;
        let native = streams.video_type;
        let layout = layout(&reader, streams.video, &native)?;
        let turned = source::turns(&native) % 2 == 1;
        let info = Info {
            width: if turned { height } else { width },
            height: if turned { width } else { height },
            duration: time(index.end()),
            key_frames: index.key_times(),
            frames: index.frames.len(),
            sound,
            bytes,
        };
        Ok(Self {
            reader,
            native,
            video: streams.video,
            index,
            layout,
            stale: false,
            info,
            most,
            shown: None,
            in_place: true,
            _copy: copy,
            _runtime: runtime,
        })
    }

    pub fn info(&self) -> &Info {
        &self.info
    }

    /// The picture on screen at `at`; past the end, the last one.
    pub fn at(&mut self, at: Duration, cancel: &AtomicBool) -> Result<Picture, ReadError> {
        self.show(self.index.at(ticks(at)), cancel)
    }

    /// The picture after the one shown last (the first one to begin with); `None` at the end.
    pub fn next(&mut self, cancel: &AtomicBool) -> Result<Option<Picture>, ReadError> {
        let next = self.shown.map_or(0, |shown| shown + 1);
        if next >= self.index.frames.len() {
            return Ok(None);
        }
        self.show(next, cancel).map(Some)
    }

    /// The picture before the one shown last; `None` at the start.
    pub fn previous(&mut self, cancel: &AtomicBool) -> Result<Option<Picture>, ReadError> {
        match self.shown.and_then(|shown| shown.checked_sub(1)) {
            Some(previous) => self.show(previous, cancel).map(Some),
            None => Ok(None),
        }
    }

    fn show(&mut self, wanted: usize, cancel: &AtomicBool) -> Result<Picture, ReadError> {
        check(cancel)?;
        let key = self.index.key_before(wanted);
        // Decoding goes on from where it is, unless that is behind or before the key frame.
        let ahead = self.in_place
            && self
                .shown
                .map_or(key == 0, |shown| shown < wanted && shown + 1 >= key);
        let mut sought = !ahead;
        if sought {
            let at = self.index.frames[key].time + self.index.origin;
            source::seek(&self.reader, at)?;
        }
        // Lost until the picture is here: a cancel or an error leaves the reader anywhere.
        self.in_place = false;
        // Half a millisecond: decoders round the times.
        let target = self.index.frames[wanted].time + self.index.origin - 5_000;
        let mut last: Option<Sample> = None;
        // A damaged file must not be decoded for ever.
        for _ in 0..=self.index.frames.len() {
            check(cancel)?;
            let Some(sample) = source::read(&self.reader, self.video)? else {
                break;
            };
            self.stale |= sample.changed;
            // A seek that landed behind the picture: decode from the very beginning.
            if std::mem::take(&mut sought) && sample.time > target + 10_000 {
                source::seek(&self.reader, self.index.origin)?;
                continue;
            }
            let reached = sample.time >= target;
            last = Some(sample);
            if reached {
                break;
            }
        }
        let sample = last.ok_or(ReadError::Damaged)?;
        if self.stale {
            self.layout = layout(&self.reader, self.video, &self.native)?;
            self.stale = false;
        }
        let picture = self.picture(&sample.sample, self.index.frames[wanted].time)?;
        self.shown = Some(wanted);
        self.in_place = true;
        Ok(picture)
    }

    fn picture(&self, sample: &IMFSample, at: Ticks) -> Result<Picture, ReadError> {
        let (width, height) = fit(self.layout.upright(), self.most);
        let converted = source::with_bytes(sample, |bytes| {
            let mut layout = self.layout;
            // Some buffers come without the padding the type speaks of.
            if bytes.len() < layout.stride * layout.rows * 3 / 2 {
                layout.stride = (layout.area.0 + layout.area.2).next_multiple_of(2);
                layout.rows = bytes.len() * 2 / 3 / layout.stride.max(1);
            }
            rgba(bytes, &layout, (width, height))
        })?;
        Ok(Picture {
            time: time(at),
            width,
            height,
            rgba: converted.ok_or(ReadError::Damaged)?,
        })
    }
}

fn decode_to_nv12(reader: &IMFSourceReader, stream: u32) -> Result<(), ReadError> {
    // SAFETY: a new media type, constant keys and a live reader.
    unsafe {
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        kind.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        reader.SetCurrentMediaType(stream, None, &kind)?;
    }
    Ok(())
}

/// The layout of the decoder's pictures; colour and rotation as the file says.
fn layout(
    reader: &IMFSourceReader,
    stream: u32,
    native: &IMFMediaType,
) -> Result<Layout, ReadError> {
    // SAFETY: a live reader.
    let kind = unsafe { reader.GetCurrentMediaType(stream) }?;
    let coded = source::frame_size(&kind)?;
    let mut area = MFVideoArea::default();
    // SAFETY: the blob is written into a structure of its own size.
    let shown = unsafe {
        let blob =
            std::slice::from_raw_parts_mut((&raw mut area).cast::<u8>(), size_of::<MFVideoArea>());
        kind.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, blob, None)
    };
    let shown = match shown {
        Ok(()) => (
            usize::try_from(area.OffsetX.value).unwrap_or(0),
            usize::try_from(area.OffsetY.value).unwrap_or(0),
            usize::try_from(area.Area.cx).unwrap_or(0),
            usize::try_from(area.Area.cy).unwrap_or(0),
        ),
        Err(_) => (0, 0, coded.0 as usize, coded.1 as usize),
    };
    let value = |key| {
        // SAFETY: live media types and a constant key.
        unsafe { kind.GetUINT32(key).or_else(|_| native.GetUINT32(key)) }.ok()
    };
    // SAFETY: as above.
    let stride = unsafe { kind.GetUINT32(&MF_MT_DEFAULT_STRIDE) }.unwrap_or(coded.0);
    Ok(Layout {
        // A negative stride (bottom up) does not occur with NV12.
        stride: usize::try_from(stride as i32).map_err(|_| ReadError::Damaged)?,
        rows: coded.1 as usize,
        area: shown,
        bt709: value(&MF_MT_YUV_MATRIX).map_or(coded.1 > 576, |matrix| {
            matrix == MFVideoTransferMatrix_BT709.0 as u32
        }),
        full_range: value(&MF_MT_VIDEO_NOMINAL_RANGE) == Some(MFNominalRange_0_255.0 as u32),
        turns: source::turns(native),
    })
}
