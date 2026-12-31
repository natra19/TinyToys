//! Reading a written file back through Media Foundation.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::time::Duration;

use windows::Win32::Media::MediaFoundation::*;
use windows::core::PCWSTR;

use crate::record::video::mf::Runtime;

pub(crate) struct Video {
    pub(super) size: (u32, u32),
    /// Rows of the decoder's buffer before the chroma plane, and bytes in a row.
    coded: (u32, u32),
    pub(super) times: Vec<Duration>,
    /// Time of the last picture plus its duration.
    pub(super) end: Duration,
    pictures: Vec<Vec<u8>>,
    /// Decoded sound samples per channel.
    pub(super) sound_frames: usize,
}

impl Video {
    pub(crate) fn sound_length(&self) -> Duration {
        Duration::from_secs(self.sound_frames as u64) / 48_000
    }

    /// Y, U and V of a pixel.
    pub(super) fn pixel(&self, index: usize, x: u32, y: u32) -> (u8, u8, u8) {
        let data = &self.pictures[index];
        let (stride, rows) = (self.coded.0 as usize, self.coded.1 as usize);
        let (x, y) = (x as usize, y as usize);
        let chroma = stride * rows + (y / 2) * stride + (x / 2) * 2;
        (data[y * stride + x], data[chroma], data[chroma + 1])
    }

    /// The picture shown at `at`.
    pub(super) fn at(&self, at: Duration) -> usize {
        self.times.iter().rposition(|&t| t <= at).unwrap_or(0)
    }
}

fn set_output(
    reader: &IMFSourceReader,
    stream: u32,
    major: &windows::core::GUID,
    subtype: &windows::core::GUID,
) -> bool {
    // SAFETY: a new media type, constant keys and a live reader.
    unsafe {
        let kind = MFCreateMediaType().unwrap();
        kind.SetGUID(&MF_MT_MAJOR_TYPE, major).unwrap();
        kind.SetGUID(&MF_MT_SUBTYPE, subtype).unwrap();
        reader.SetCurrentMediaType(stream, None, &kind).is_ok()
    }
}

/// Calls `take` for every sample of a stream.
fn samples(reader: &IMFSourceReader, stream: u32, mut take: impl FnMut(Duration, Duration, &[u8])) {
    loop {
        let (mut flags, mut time, mut sample) = (0, 0, None);
        // SAFETY: valid out pointers. A locked buffer holds `length` bytes until `Unlock`.
        unsafe {
            reader
                .ReadSample(
                    stream,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut sample),
                )
                .unwrap();
            if let Some(sample) = sample {
                let duration = sample.GetSampleDuration().unwrap_or(0);
                let buffer = sample.ConvertToContiguousBuffer().unwrap();
                let (mut data, mut length) = (std::ptr::null_mut(), 0);
                buffer.Lock(&mut data, None, Some(&mut length)).unwrap();
                let bytes = std::slice::from_raw_parts(data, length as usize);
                let ns = |ticks: i64| Duration::from_nanos(ticks as u64 * 100);
                take(ns(time), ns(duration), bytes);
                buffer.Unlock().unwrap();
            }
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            return;
        }
    }
}

pub(crate) fn read(path: &Path) -> Video {
    let _runtime = Runtime::start().unwrap();
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    // SAFETY: a terminated path.
    let reader = unsafe { MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), None) }.unwrap();
    let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    assert!(set_output(
        &reader,
        video,
        &MFMediaType_Video,
        &MFVideoFormat_NV12
    ));
    let (mut times, mut pictures, mut end) = (Vec::new(), Vec::new(), Duration::ZERO);
    samples(&reader, video, |time, duration, bytes| {
        times.push(time);
        end = end.max(time + duration);
        pictures.push(bytes.to_vec());
    });
    // SAFETY: a live reader.
    let kind = unsafe { reader.GetCurrentMediaType(video) }.unwrap();
    // SAFETY: constant keys; the aperture blob is written into a structure of its size.
    let (coded, size, stride) = unsafe {
        let frame = kind.GetUINT64(&MF_MT_FRAME_SIZE).unwrap();
        let coded = ((frame >> 32) as u32, frame as u32);
        let mut area = MFVideoArea::default();
        let blob =
            std::slice::from_raw_parts_mut((&raw mut area).cast::<u8>(), size_of::<MFVideoArea>());
        let size = match kind.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, blob, None) {
            Ok(()) => (area.Area.cx as u32, area.Area.cy as u32),
            Err(_) => coded,
        };
        let stride = kind.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(coded.0);
        (coded, size, stride)
    };
    let mut sound_frames = 0;
    let sound = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    if set_output(&reader, sound, &MFMediaType_Audio, &MFAudioFormat_PCM) {
        samples(&reader, sound, |_, _, bytes| {
            sound_frames += bytes.len() / 4
        });
    }
    Video {
        size,
        coded: (stride, coded.1),
        times,
        end,
        pictures,
        sound_frames,
    }
}
