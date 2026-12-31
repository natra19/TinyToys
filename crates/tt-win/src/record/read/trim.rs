//! A part of a file, copied without encoding again.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use windows::Win32::Media::MediaFoundation::*;
use windows::core::PCWSTR;

use super::source::{self, Index, Sample, Streams, Ticks, time};
use super::{MAX_LENGTH, ReadError, check};
use crate::record::video::available;
use crate::record::video::mf::{Runtime, ticks};
use crate::record::video::output::{free_space, publish};

/// Room left on the drive beside the estimated size of the copy.
const SPARE: u64 = 16 * 1024 * 1024;

/// What to copy.
#[derive(Debug, Clone, Copy)]
pub struct TrimRequest<'a> {
    /// Only read.
    pub source: &'a Path,
    /// The file to write first; it must not exist (see [`super::part_path`]).
    pub part: &'a Path,
    /// The wanted name beside `part`; ` (2)` and so on is added when it is taken.
    pub name: &'a str,
    /// From the first picture. The copy starts at the key frame at or before it.
    pub start: Duration,
    pub end: Duration,
}

/// The copy that was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trimmed {
    pub path: PathBuf,
    /// The part of the original it holds; `start` may be before the one asked for.
    pub start: Duration,
    pub end: Duration,
    pub bytes: u64,
    /// The original has more than one sound track and only the first was copied.
    pub tracks_left_out: bool,
}

/// Copies the part to a new file. `progress` gets values from 0 to 1. Whatever goes wrong, no
/// part file stays behind.
pub fn trim(
    request: &TrimRequest<'_>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(f32),
) -> Result<Trimmed, ReadError> {
    run(request, cancel, &mut progress, None)
}

/// `fail_after` makes a write fail as a full disk does, for the tests.
pub(super) fn run(
    request: &TrimRequest<'_>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
    fail_after: Option<usize>,
) -> Result<Trimmed, ReadError> {
    if request.start >= request.end {
        return Err(ReadError::EmptyRange);
    }
    if !available() {
        return Err(ReadError::NoMediaFoundation);
    }
    let bytes = source::probe(request.source)?;
    let _runtime = Runtime::start()?;
    let (cut, mut streams) = plan(request, bytes, cancel)?;
    // Only one video and one sound stream are copied: the MP4 writer of Windows takes no more.
    let tracks_left_out = streams.sound.len() > 1;
    streams.sound.truncate(1);
    // A sound track that gets no sample makes a file that does not open: leave it out.
    if let Some((stream, _)) = streams.sound.first()
        && !sounds_within(request.source, *stream, cut, cancel)?
    {
        streams.sound.clear();
    }
    let reader = source::open(request.source)?;
    let sound = streams.sound.first().map(|(stream, _)| *stream);
    source::select(&reader, &[Some(streams.video), sound])?;
    // From here on the part file is ours, if it could be created.
    let writer = Output::create(request.part, fail_after)?;
    let done = writer
        .copy(&reader, &streams, cut, cancel, progress)
        .and_then(|end| {
            let path = publish(request.part, request.name)?;
            Ok(Trimmed {
                bytes: std::fs::metadata(&path).map_or(0, |m| m.len()),
                path,
                start: time(cut.start),
                end: time(end),
                tracks_left_out,
            })
        });
    if done.is_err() {
        // The writer is gone by now; the first error is what counts.
        let _ = std::fs::remove_file(request.part);
    }
    done
}

/// Every picture of `source` in an MP4 that is not fragmented, written to `part`, which must
/// not exist. Needs a runtime on this thread. Nothing stays behind on an error.
pub(super) fn plain_copy(source: &Path, part: &Path, cancel: &AtomicBool) -> Result<(), ReadError> {
    let request = TrimRequest {
        source,
        part,
        name: "",
        start: Duration::ZERO,
        end: MAX_LENGTH,
    };
    let bytes = source::probe(source)?;
    let (cut, mut streams) = plan(&request, bytes, cancel)?;
    streams.sound.clear();
    let reader = source::open(source)?;
    source::select(&reader, &[Some(streams.video)])?;
    let writer = Output::create(part, None)?;
    let done = writer.copy(&reader, &streams, cut, cancel, &mut |_| {});
    if done.is_err() {
        // The writer is gone by now; the first error is what counts.
        let _ = std::fs::remove_file(part);
    }
    done.map(drop)
}

/// Times of the part, from the first picture.
#[derive(Debug, Clone, Copy)]
struct Cut {
    start: Ticks,
    end: Ticks,
    /// The file's time of the first picture.
    origin: Ticks,
}

fn plan(
    request: &TrimRequest<'_>,
    bytes: u64,
    cancel: &AtomicBool,
) -> Result<(Cut, Streams), ReadError> {
    let listing = source::open(request.source)?;
    let streams = source::streams(&listing)?;
    source::frame_size(&streams.video_type)?;
    let index = Index::read(&listing, &streams, cancel)?;
    let (start, end) = (ticks(request.start), ticks(request.end).min(index.end()));
    if start >= end {
        return Err(ReadError::EmptyRange);
    }
    let start = index.frames[index.key_before(index.at(start))].time;
    let share = (end - start) as f64 / index.end().max(1) as f64;
    let needed = (bytes as f64 * share) as u64 + SPARE;
    let folder = request.part.parent().unwrap_or(Path::new("."));
    if free_space(folder).is_some_and(|free| free < needed) {
        return Err(ReadError::DiskFull);
    }
    let cut = Cut {
        start,
        end,
        origin: index.origin,
    };
    Ok((cut, streams))
}

/// Whether the cut takes any packet of a sound stream.
fn sounds_within(
    path: &Path,
    stream: u32,
    cut: Cut,
    cancel: &AtomicBool,
) -> Result<bool, ReadError> {
    let reader = source::open(path)?;
    source::select(&reader, &[Some(stream)])?;
    while let Some(found) = source::read(&reader, stream)? {
        check(cancel)?;
        let place = cut.place_of_sound(&found);
        if place >= cut.end {
            break;
        }
        if cut.takes(place) {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Cut {
    /// Sound goes by its middle, which keeps it within half a packet of the picture.
    fn place_of_sound(self, found: &Sample) -> Ticks {
        found.time - self.origin + found.length / 2
    }

    /// Whether something at `place` is not before the cut; half a millisecond for rounding.
    fn takes(self, place: Ticks) -> bool {
        place >= self.start - 5_000
    }
}

struct Output {
    writer: IMFSinkWriter,
    stream: IMFByteStream,
    written: usize,
    fail_after: Option<usize>,
}

/// One stream on its way from the reader to the writer.
struct Track {
    from: u32,
    to: u32,
    video: bool,
    next: Option<Sample>,
}

impl Output {
    fn create(part: &Path, fail_after: Option<usize>) -> Result<Self, ReadError> {
        let path = source::wide(part)?;
        // SAFETY: a terminated path that outlives the call.
        let stream = unsafe {
            MFCreateFile(
                MF_ACCESSMODE_READWRITE,
                MF_OPENMODE_FAIL_IF_EXIST,
                MF_FILEFLAGS_NONE,
                PCWSTR(path.as_ptr()),
            )
        }?;
        let writer = match writer_on(&stream) {
            Ok(writer) => writer,
            Err(error) => {
                // Closed before it is removed.
                drop(stream);
                let _ = std::fs::remove_file(part);
                return Err(error);
            }
        };
        Ok(Self {
            writer,
            stream,
            written: 0,
            fail_after,
        })
    }

    /// The same types in and out: the samples are copied as they are.
    fn add(&self, kind: &IMFMediaType) -> Result<u32, ReadError> {
        // SAFETY: a live writer and media type.
        unsafe {
            let index = self.writer.AddStream(kind)?;
            self.writer.SetInputMediaType(index, kind, None)?;
            Ok(index)
        }
    }

    /// Returns where the copy ends.
    fn copy(
        mut self,
        reader: &IMFSourceReader,
        streams: &Streams,
        cut: Cut,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(f32),
    ) -> Result<Ticks, ReadError> {
        let mut tracks = vec![Track {
            from: streams.video,
            to: self.add(&streams.video_type)?,
            video: true,
            next: None,
        }];
        for (from, kind) in &streams.sound {
            tracks.push(Track {
                from: *from,
                to: self.add(kind)?,
                video: false,
                next: None,
            });
        }
        // SAFETY: all streams are set up.
        unsafe { self.writer.BeginWriting() }?;
        for track in &mut tracks {
            track.next = source::read(reader, track.from)?;
        }
        let mut end = cut.start;
        // The stream that is furthest behind goes next, so that nothing piles up in memory.
        while let Some(at) = (0..tracks.len())
            .filter(|&i| tracks[i].next.is_some())
            .min_by_key(|&i| tracks[i].next.as_ref().map(|s| s.time))
        {
            check(cancel)?;
            let track = &mut tracks[at];
            let Some(found) = track.next.take() else {
                break;
            };
            let time = found.time - cut.origin;
            let place = if track.video {
                time
            } else {
                cut.place_of_sound(&found)
            };
            // A picture decoded before the end may be needed by one shown before it.
            if decoded(&found).map_or(time, |d| d - cut.origin) >= cut.end
                || (!track.video && place >= cut.end)
            {
                continue;
            }
            if cut.takes(place) {
                let reordered = decoded(&found).is_some_and(|d| d != found.time);
                let mut length = found.length;
                if track.video && !reordered {
                    length = length.min((cut.end - time).max(1));
                }
                self.write(track.to, &found, cut.origin + cut.start, length)?;
                if track.video {
                    end = end.max(time + length);
                    progress(((time - cut.start) as f32 / (cut.end - cut.start) as f32).min(1.0));
                }
            }
            tracks[at].next = source::read(reader, tracks[at].from)?;
        }
        if end == cut.start {
            return Err(ReadError::EmptyRange);
        }
        // SAFETY: called once, after the last sample.
        unsafe { self.writer.Finalize() }?;
        // SAFETY: a live byte stream. The sink may have closed it already.
        let _ = unsafe { self.stream.Close() };
        progress(1.0);
        Ok(end)
    }

    /// Writes the sample with its times moved back by `shift`.
    fn write(
        &mut self,
        stream: u32,
        found: &Sample,
        shift: Ticks,
        length: Ticks,
    ) -> Result<(), ReadError> {
        if self.fail_after.is_some_and(|most| self.written >= most) {
            return Err(std::io::Error::from_raw_os_error(112).into());
        }
        let sample = &found.sample;
        // SAFETY: a live sample of this thread and a stream of this writer.
        unsafe {
            sample.SetSampleTime((found.time - shift).max(0))?;
            sample.SetSampleDuration(length)?;
            if let Some(decoded) = decoded(found) {
                let moved = (decoded - shift) as u64;
                sample.SetUINT64(&MFSampleExtension_DecodeTimestamp, moved)?;
            }
            self.writer.WriteSample(stream, sample)?;
        }
        self.written += 1;
        Ok(())
    }
}

/// When the sample is decoded, if the file says.
fn decoded(found: &Sample) -> Option<Ticks> {
    // SAFETY: a live sample and a constant key.
    let value = unsafe { found.sample.GetUINT64(&MFSampleExtension_DecodeTimestamp) };
    value.ok().map(|v| v as Ticks)
}

fn writer_on(stream: &IMFByteStream) -> Result<IMFSinkWriter, ReadError> {
    let mut attributes = None;
    // SAFETY: a valid out pointer.
    unsafe { MFCreateAttributes(&mut attributes, 2) }?;
    let attributes = attributes.ok_or(ReadError::Damaged)?;
    // SAFETY: a live attribute store, constant keys and a live stream.
    unsafe {
        attributes.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
        // The copy loop keeps the streams level itself.
        attributes.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        Ok(MFCreateSinkWriterFromURL(None, stream, &attributes)?)
    }
}
