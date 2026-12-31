//! A source reader over a file opened for reading, and the list of its video frames.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use windows::Win32::Media::MediaFoundation::*;
use windows::core::{GUID, PCWSTR};

use super::{MAX_LENGTH, ReadError, check};

/// Frames a file may have: a day at 30 a second.
const MAX_FRAMES: usize = 2_600_000;
/// Largest side of a video that is read.
const MAX_SIDE: u32 = 8192;
const MAX_PIXELS: u64 = 8192 * 4352;
/// Calls in a row without a sample before the file counts as damaged.
const MAX_EMPTY: u32 = 1000;
/// Streams looked at.
const MAX_STREAMS: u32 = 8;

/// Time in units of 100 ns.
pub(super) type Ticks = i64;

pub(super) fn time(ticks: Ticks) -> Duration {
    Duration::from_nanos(u64::try_from(ticks).unwrap_or(0).saturating_mul(100))
}

/// The wide path for Media Foundation.
pub(super) fn wide(path: &Path) -> Result<Vec<u16>, ReadError> {
    let mut units: Vec<u16> = path.as_os_str().encode_wide().collect();
    if units.contains(&0) {
        return Err(ReadError::Io(std::io::ErrorKind::InvalidInput.into()));
    }
    units.push(0);
    Ok(units)
}

/// The size of the file, after a look that it starts as an MP4 does: other formats are not
/// handed to the decoders of Windows.
pub(super) fn probe(path: &Path) -> Result<u64, ReadError> {
    let mut file = File::open(path)?;
    let metadata = file.metadata()?;
    let mut head = [0; 8];
    if !metadata.is_file() || file.read_exact(&mut head).is_err() || head[4..] != *b"ftyp" {
        return Err(ReadError::NotAnMp4);
    }
    Ok(metadata.len())
}

/// Whether the pictures are in fragments, as in a recording that was not made a normal MP4 (see
/// `video::seekable`). Windows gives wrong times after a seek in such a file.
pub(super) fn fragmented(path: &Path) -> Result<bool, ReadError> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    let mut at = 0u64;
    // Top level boxes only: each is skipped by its size.
    while at.saturating_add(8) <= length {
        let mut head = [0; 16];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut head[..8])?;
        if head[4..8] == *b"moof" {
            return Ok(true);
        }
        let mut size = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
        if size == 1 && file.read_exact(&mut head[8..]).is_ok() {
            size = u64::from_be_bytes(std::array::from_fn(|i| head[8 + i]));
        }
        // Zero means up to the end; less than a header is damage, left to the reader.
        if size < 8 {
            break;
        }
        at = at.saturating_add(size);
    }
    Ok(false)
}

/// Needs a [`crate::record::video::mf::Runtime`] on this thread.
pub(super) fn open(path: &Path) -> Result<IMFSourceReader, ReadError> {
    let path = wide(path)?;
    // SAFETY: a terminated path that outlives the call.
    let stream = unsafe {
        MFCreateFile(
            MF_ACCESSMODE_READ,
            MF_OPENMODE_FAIL_IF_NOT_EXIST,
            MF_FILEFLAGS_NONE,
            PCWSTR(path.as_ptr()),
        )
    }?;
    // SAFETY: a live byte stream.
    unsafe { MFCreateSourceReaderFromByteStream(&stream, None) }.map_err(|_| ReadError::Damaged)
}

/// The streams of the file: the first video stream with its type, and the sound streams.
pub(super) struct Streams {
    pub(super) video: u32,
    pub(super) video_type: IMFMediaType,
    pub(super) sound: Vec<(u32, IMFMediaType)>,
}

pub(super) fn streams(reader: &IMFSourceReader) -> Result<Streams, ReadError> {
    let (mut video, mut sound) = (None, Vec::new());
    for index in 0..MAX_STREAMS {
        // SAFETY: a live reader; past the last stream the call fails.
        let Ok(kind) = (unsafe { reader.GetNativeMediaType(index, 0) }) else {
            break;
        };
        // SAFETY: a live media type.
        let major = unsafe { kind.GetGUID(&MF_MT_MAJOR_TYPE) }?;
        if major == MFMediaType_Video && video.is_none() {
            video = Some((index, kind));
        } else if major == MFMediaType_Audio {
            sound.push((index, kind));
        }
    }
    let (video, video_type) = video.ok_or(ReadError::Damaged)?;
    Ok(Streams {
        video,
        video_type,
        sound,
    })
}

/// Width and height as stored, checked.
pub(super) fn frame_size(kind: &IMFMediaType) -> Result<(u32, u32), ReadError> {
    // SAFETY: a live media type.
    let packed = unsafe { kind.GetUINT64(&MF_MT_FRAME_SIZE) }.map_err(|_| ReadError::Damaged)?;
    let (width, height) = ((packed >> 32) as u32, packed as u32);
    if width == 0 || height == 0 {
        return Err(ReadError::Damaged);
    }
    if width > MAX_SIDE || height > MAX_SIDE || u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(ReadError::TooLarge);
    }
    Ok((width, height))
}

/// Quarter turns clockwise that put the stored picture upright.
pub(super) fn turns(kind: &IMFMediaType) -> u32 {
    // The attribute says how far the content has been turned counter-clockwise.
    // SAFETY: a live media type.
    let degrees = unsafe { kind.GetUINT32(&MF_MT_VIDEO_ROTATION) }.unwrap_or(0);
    match degrees {
        90 => 1,
        180 => 2,
        270 => 3,
        _ => 0,
    }
}

/// One sample as the reader gave it.
pub(super) struct Sample {
    pub(super) sample: IMFSample,
    pub(super) time: Ticks,
    pub(super) length: Ticks,
    /// The decoder's picture format changed with this sample.
    pub(super) changed: bool,
}

/// The next sample of a stream; `None` at its end.
pub(super) fn read(reader: &IMFSourceReader, stream: u32) -> Result<Option<Sample>, ReadError> {
    let mut changed = false;
    for _ in 0..MAX_EMPTY {
        let (mut flags, mut time, mut sample) = (0, 0, None);
        // SAFETY: valid out pointers.
        unsafe {
            reader.ReadSample(
                stream,
                0,
                None,
                Some(&mut flags),
                Some(&mut time),
                Some(&mut sample),
            )
        }
        .map_err(|_| ReadError::Damaged)?;
        let has = |flag: MF_SOURCE_READER_FLAG| flags & flag.0 as u32 != 0;
        if has(MF_SOURCE_READERF_ERROR) {
            return Err(ReadError::Damaged);
        }
        changed |= has(MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED);
        if let Some(sample) = sample {
            // SAFETY: a live sample.
            let length = unsafe { sample.GetSampleDuration() }.unwrap_or(0);
            let limit = (MAX_LENGTH.as_nanos() / 100) as Ticks;
            if !(-limit..=limit).contains(&time) || !(0..=limit).contains(&length) {
                return Err(ReadError::Damaged);
            }
            return Ok(Some(Sample {
                sample,
                time,
                length,
                changed,
            }));
        }
        if has(MF_SOURCE_READERF_ENDOFSTREAM) {
            return Ok(None);
        }
    }
    Err(ReadError::Damaged)
}

/// Leaves only these streams to be read.
pub(super) fn select(reader: &IMFSourceReader, streams: &[Option<u32>]) -> Result<(), ReadError> {
    // SAFETY: a live reader; the constant means every stream.
    unsafe {
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        for &stream in streams.iter().flatten() {
            reader.SetStreamSelection(stream, true)?;
        }
    }
    Ok(())
}

pub(super) fn seek(reader: &IMFSourceReader, to: Ticks) -> Result<(), ReadError> {
    let position = windows::Win32::System::Com::StructuredStorage::PROPVARIANT::from(to);
    // SAFETY: the zero id means units of 100 ns; the value outlives the call.
    unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &position) }?;
    Ok(())
}

/// One video frame of the file.
#[derive(Debug, Clone, Copy)]
pub(super) struct Entry {
    /// From the first picture.
    pub(super) time: Ticks,
    pub(super) length: Ticks,
    pub(super) key: bool,
}

/// Calls `look` with the bytes of a sample.
pub(super) fn with_bytes<T>(
    sample: &IMFSample,
    look: impl FnOnce(&[u8]) -> T,
) -> Result<T, ReadError> {
    // SAFETY: a live sample. The locked buffer holds `length` bytes until `Unlock`, and `look`
    // cannot keep the slice.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut data, mut length) = (std::ptr::null_mut(), 0);
        buffer.Lock(&mut data, None, Some(&mut length))?;
        let result = look(std::slice::from_raw_parts(data, length as usize));
        buffer.Unlock()?;
        Ok(result)
    }
}

/// Whether H.264 picture data can be decoded without what came before: it has an IDR slice,
/// or no slice that can be told. The MP4 of Windows also marks some pictures that need
/// earlier ones.
fn starts_afresh(data: &[u8]) -> bool {
    let mut other_slice = false;
    for four in data.windows(4) {
        if four[..3] == [0, 0, 1] {
            match four[3] & 0x1F {
                5 => return true,
                1..=4 => other_slice = true,
                _ => {}
            }
        }
    }
    !other_slice
}

/// The video frames in the order they are shown.
pub(super) struct Index {
    pub(super) frames: Vec<Entry>,
    /// The file's time of the first picture.
    pub(super) origin: Ticks,
}

impl Index {
    /// Reads every video sample, without decoding.
    pub(super) fn read(
        reader: &IMFSourceReader,
        streams: &Streams,
        cancel: &AtomicBool,
    ) -> Result<Self, ReadError> {
        let video = streams.video;
        // SAFETY: a live media type.
        let h264 = unsafe { streams.video_type.GetGUID(&MF_MT_SUBTYPE) }? == MFVideoFormat_H264;
        select(reader, &[Some(video)])?;
        let mut frames = Vec::new();
        while let Some(found) = read(reader, video)? {
            check(cancel)?;
            if frames.len() == MAX_FRAMES {
                return Err(ReadError::TooLarge);
            }
            // SAFETY: a live sample.
            let clean = unsafe { found.sample.GetUINT32(&MFSampleExtension_CleanPoint) };
            let mut key = clean.is_ok_and(|clean| clean != 0);
            if key && h264 {
                key = with_bytes(&found.sample, starts_afresh)?;
            }
            frames.push(Entry {
                time: found.time,
                length: found.length,
                key,
            });
        }
        frames.sort_by_key(|frame| frame.time);
        let origin = frames.first().ok_or(ReadError::Damaged)?.time;
        for frame in &mut frames {
            frame.time -= origin;
        }
        // Whatever the file says, decoding can only start at its beginning.
        frames[0].key = true;
        Ok(Self { frames, origin })
    }

    pub(super) fn end(&self) -> Ticks {
        let ends = self.frames.iter().map(|f| f.time + f.length);
        ends.max().unwrap_or(0)
    }

    /// The frame on screen at `at`.
    pub(super) fn at(&self, at: Ticks) -> usize {
        self.frames
            .partition_point(|f| f.time <= at)
            .saturating_sub(1)
    }

    /// The key frame at or before frame `index`.
    pub(super) fn key_before(&self, index: usize) -> usize {
        self.frames[..=index]
            .iter()
            .rposition(|f| f.key)
            .unwrap_or(0)
    }

    pub(super) fn key_times(&self) -> Vec<Duration> {
        self.frames
            .iter()
            .filter(|f| f.key)
            .map(|f| time(f.time))
            .collect()
    }
}
