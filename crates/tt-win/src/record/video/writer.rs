//! The Media Foundation sink writer: H.264 and AAC into a fragmented MP4.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::time::Duration;

use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Variant::VARIANT;
use windows::core::{GUID, Interface, PCWSTR};

use tt_core::capture::record::grid::Grid;
use tt_core::capture::record::plan::backlog_limit;

use stretch::FileWatch;

mod stretch;

use super::mf::ticks;
use super::muxer::Sink;
use super::{SOUND_CHANNELS, SOUND_RATE};

/// 160 kbit/s of AAC.
const SOUND_BYTES_PER_SECOND: u32 = 20_000;

/// The shape of the file.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Format {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) frame_rate: u32,
    pub(crate) bit_rate: u32,
    pub(crate) sound: bool,
}

/// Lives on a thread with a [`super::mf::Runtime`]. Dropped without `finish`, the file keeps
/// the fragments already written.
pub(crate) struct Mp4Writer {
    writer: IMFSinkWriter,
    stream: IMFByteStream,
    video: u32,
    sound: Option<u32>,
    codec: Option<ICodecAPI>,
    hardware: bool,
    /// For a hardware encoder: the samples written and what the file made of them.
    grid: Grid,
    watch: Option<FileWatch>,
    /// The last picture written at a constant rate.
    last: Option<IMFMediaBuffer>,
    #[cfg(test)]
    pub(crate) pretend_backlog: Option<u64>,
}

impl Mp4Writer {
    /// Creates the file, which must not exist. A hardware encoder is used when one takes the
    /// format, else Microsoft's software encoder.
    pub(crate) fn create(path: &Path, format: &Format) -> windows::core::Result<Self> {
        Self::open(path, format, true).or_else(|error| {
            tracing::warn!(code = error.code().0, "hardware encoder setup failed");
            Self::open(path, format, false)
        })
    }

    /// Whether the video goes through a hardware encoder.
    pub(crate) fn hardware(&self) -> bool {
        self.hardware
    }

    /// The vendor id and device address of the hardware encoder in use.
    #[cfg(test)]
    pub(crate) fn encoder_name(&self) -> Option<String> {
        let writer = self.writer.cast::<IMFSinkWriterEx>().ok()?;
        let found: Vec<String> = (0..8)
            .filter_map(|index| {
                let mut transform = None;
                // SAFETY: a valid out pointer; past the last transform the call fails.
                unsafe { writer.GetTransformForStream(self.video, index, None, &mut transform) }
                    .ok()?;
                // SAFETY: a live transform.
                let attributes = unsafe { transform?.GetAttributes() }.ok()?;
                let text = |key| {
                    let mut name = [0u16; 256];
                    // SAFETY: the text is written into the given buffer.
                    unsafe { attributes.GetString(key, &mut name, None) }.ok()?;
                    let length = name.iter().position(|&c| c == 0).unwrap_or(name.len());
                    Some(String::from_utf16_lossy(&name[..length]))
                };
                let url = text(&MFT_ENUM_HARDWARE_URL_Attribute)?;
                Some(format!(
                    "{:?} {url}",
                    text(&MFT_ENUM_HARDWARE_VENDOR_ID_Attribute)
                ))
            })
            .collect();
        (!found.is_empty()).then(|| found.join(", "))
    }

    /// Creates the file, which must not exist, and removes it again if the rest fails.
    pub(crate) fn open(
        path: &Path,
        format: &Format,
        hardware: bool,
    ) -> windows::core::Result<Self> {
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        wide.push(0);
        // SAFETY: a terminated path that outlives the call.
        let stream = unsafe {
            MFCreateFile(
                MF_ACCESSMODE_READWRITE,
                MF_OPENMODE_FAIL_IF_EXIST,
                MF_FILEFLAGS_NONE,
                PCWSTR(wide.as_ptr()),
            )
        }?;
        // From here on the file is ours. The stream is released before it is removed.
        Self::set_up(path, stream, format, hardware).inspect_err(|_| {
            let _ = std::fs::remove_file(path);
        })
    }

    fn set_up(
        path: &Path,
        stream: IMFByteStream,
        format: &Format,
        hardware: bool,
    ) -> windows::core::Result<Self> {
        let attributes = attributes(4)?;
        // SAFETY: live attribute store, constant keys.
        let writer = unsafe {
            attributes.SetGUID(
                &MF_TRANSCODE_CONTAINERTYPE,
                &MFTranscodeContainerType_FMPEG4,
            )?;
            attributes.SetUINT32(
                &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
                u32::from(hardware),
            )?;
            // The writer thread bounds the backlog itself; a blocking write could wait for
            // sound that the same thread has to deliver.
            attributes.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
            // Without it the software encoder writes wrong composition offsets for pictures of
            // uneven length, and the first one does not start at zero.
            attributes.SetUINT32(&MF_LOW_LATENCY, 1)?;
            MFCreateSinkWriterFromURL(None, &stream, &attributes)?
        };
        let video = add_video(&writer, format)?;
        let sound = format.sound.then(|| add_sound(&writer)).transpose()?;
        // SAFETY: all streams are set up.
        unsafe { writer.BeginWriting() }?;
        let codec = codec(&writer, video);
        let hardware = uses_hardware(&writer, video);
        Ok(Self {
            writer,
            stream,
            video,
            sound,
            codec,
            hardware,
            grid: Grid::new(format.frame_rate),
            // Without it a slow encoder would shorten the video a little.
            watch: hardware.then(|| FileWatch::open(path)).flatten(),
            last: None,
            #[cfg(test)]
            pretend_backlog: None,
        })
    }

    /// Makes the video go the way of a hardware encoder, also without one.
    #[cfg(test)]
    pub(crate) fn constant_rate(&mut self, path: &Path) {
        self.hardware = true;
        self.watch = FileWatch::open(path);
    }

    /// Writes samples of one picture at the given places of the grid.
    fn samples(&self, buffer: &IMFMediaBuffer, at: &[(u64, u32)]) -> windows::core::Result<()> {
        let rate = u128::from(self.grid.rate());
        let time =
            |slot: u64| Duration::from_nanos((u128::from(slot) * 1_000_000_000 / rate) as u64);
        for &(start, length) in at {
            let (from, until) = (time(start), time(start + u64::from(length)));
            self.write(self.video, buffer, from, until - from)?;
        }
        Ok(())
    }

    fn write(
        &self,
        index: u32,
        buffer: &IMFMediaBuffer,
        time: Duration,
        duration: Duration,
    ) -> windows::core::Result<()> {
        // SAFETY: a new sample, a live buffer and a stream of this writer.
        unsafe {
            let sample = MFCreateSample()?;
            sample.AddBuffer(buffer)?;
            sample.SetSampleTime(ticks(time))?;
            sample.SetSampleDuration(ticks(duration))?;
            self.writer.WriteSample(index, &sample)
        }
    }
}

fn buffer(bytes: &[u8]) -> windows::core::Result<IMFMediaBuffer> {
    let length =
        u32::try_from(bytes.len()).map_err(|_| windows::core::Error::from(MF_E_BUFFERTOOSMALL))?;
    // SAFETY: the buffer is `length` long; it is written only between `Lock` and `Unlock`,
    // within that length.
    unsafe {
        let buffer = MFCreateMemoryBuffer(length)?;
        let mut data = std::ptr::null_mut();
        buffer.Lock(&mut data, None, None)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
        buffer.Unlock()?;
        buffer.SetCurrentLength(length)?;
        Ok(buffer)
    }
}

impl Sink for Mp4Writer {
    fn picture(
        &mut self,
        nv12: &[u8],
        time: Duration,
        duration: Duration,
        key: bool,
    ) -> windows::core::Result<()> {
        if key && let Some(codec) = &self.codec {
            // An encoder that cannot do it keeps its own key frame spacing.
            // SAFETY: live interface, constant property and a value that outlives the call.
            let _ =
                unsafe { codec.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32)) };
        }
        let buffer = buffer(nv12)?;
        if !self.hardware {
            return self.write(self.video, &buffer, time, duration);
        }
        // A hardware encoder gives every picture the length of one frame, and the file sink
        // takes that length for the last one of each fragment: so it gets a constant rate,
        // the picture repeated over its time, and fewer repeats while it is behind.
        if let Some(watch) = &mut self.watch {
            watch.report(&mut self.grid);
        }
        let high = backlog_limit(nv12.len()) / 2;
        self.grid.adapt(self.backlog(), high);
        let samples = self.grid.fill(time + duration);
        self.samples(&buffer, &samples)?;
        self.last = Some(buffer);
        Ok(())
    }

    fn sound(&mut self, samples: &[i16], time: Duration) -> windows::core::Result<()> {
        let Some(index) = self.sound else {
            return Ok(());
        };
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let frames = samples.len() as u64 / u64::from(SOUND_CHANNELS);
        let duration = Duration::from_nanos(frames * 1_000_000_000 / u64::from(SOUND_RATE));
        self.write(index, &buffer(&bytes)?, time, duration)
    }

    fn sound_track(&self) -> bool {
        self.sound.is_some()
    }

    fn backlog(&self) -> u64 {
        #[cfg(test)]
        if let Some(backlog) = self.pretend_backlog {
            return backlog;
        }
        let mut statistics = MF_SINK_WRITER_STATISTICS {
            cb: size_of::<MF_SINK_WRITER_STATISTICS>() as u32,
            ..Default::default()
        };
        // SAFETY: a structure that states its size.
        match unsafe { self.writer.GetStatistics(self.video, &mut statistics) } {
            Ok(()) => statistics
                .qwNumSamplesReceived
                .saturating_sub(statistics.qwNumSamplesEncoded),
            Err(_) => 0,
        }
    }

    fn finish(&mut self) -> windows::core::Result<()> {
        if let Some(buffer) = self.last.take() {
            let closing = self.grid.closing();
            // Without them only the very end is a little short.
            let _ = self.samples(&buffer, &closing);
        }
        // SAFETY: called once, after the last sample.
        let finished = unsafe { self.writer.Finalize() };
        // Closes the file for the move. The sink may have closed it already, which is reported
        // as an error: what counts is `Finalize`.
        // SAFETY: a live byte stream.
        let _ = unsafe { self.stream.Close() };
        finished
    }
}

fn attributes(count: u32) -> windows::core::Result<IMFAttributes> {
    let mut attributes = None;
    // SAFETY: a valid out pointer.
    unsafe { MFCreateAttributes(&mut attributes, count) }?;
    attributes.ok_or_else(|| MF_E_NOT_INITIALIZED.into())
}

fn pair(high: u32, low: u32) -> u64 {
    u64::from(high) << 32 | u64::from(low)
}

/// A video type with what input and output share.
fn video_type(subtype: &GUID, format: &Format) -> windows::core::Result<IMFMediaType> {
    // SAFETY: a new media type and constant keys.
    unsafe {
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        kind.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        kind.SetUINT64(&MF_MT_FRAME_SIZE, pair(format.width, format.height))?;
        kind.SetUINT64(&MF_MT_FRAME_RATE, pair(format.frame_rate, 1))?;
        kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        kind.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        kind.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
        kind.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
        kind.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        kind.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        Ok(kind)
    }
}

fn add_video(writer: &IMFSinkWriter, format: &Format) -> windows::core::Result<u32> {
    let output = video_type(&MFVideoFormat_H264, format)?;
    let input = video_type(&MFVideoFormat_NV12, format)?;
    let settings = attributes(1)?;
    // SAFETY: live objects and constant keys.
    unsafe {
        output.SetUINT32(&MF_MT_AVG_BITRATE, format.bit_rate)?;
        output.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
        input.SetUINT32(&MF_MT_DEFAULT_STRIDE, format.width)?;
        settings.SetUINT32(&CODECAPI_AVEncMPVGOPSize, format.frame_rate)?;
        let index = writer.AddStream(&output)?;
        // An encoder that refuses the setting still encodes without it.
        if writer.SetInputMediaType(index, &input, &settings).is_err() {
            writer.SetInputMediaType(index, &input, None)?;
        }
        Ok(index)
    }
}

fn sound_type(subtype: &GUID, bytes_per_second: u32) -> windows::core::Result<IMFMediaType> {
    // SAFETY: a new media type and constant keys.
    unsafe {
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        kind.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        kind.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        kind.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, SOUND_RATE)?;
        kind.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, SOUND_CHANNELS)?;
        kind.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes_per_second)?;
        Ok(kind)
    }
}

fn add_sound(writer: &IMFSinkWriter) -> windows::core::Result<u32> {
    let block = SOUND_CHANNELS * 2;
    let output = sound_type(&MFAudioFormat_AAC, SOUND_BYTES_PER_SECOND)?;
    let input = sound_type(&MFAudioFormat_PCM, SOUND_RATE * block)?;
    // SAFETY: live objects and constant keys.
    unsafe {
        input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, block)?;
        let index = writer.AddStream(&output)?;
        writer.SetInputMediaType(index, &input, None)?;
        Ok(index)
    }
}

/// The encoder's settings interface, to ask for key frames.
fn codec(writer: &IMFSinkWriter, stream: u32) -> Option<ICodecAPI> {
    let mut codec = std::ptr::null_mut();
    // SAFETY: a valid out pointer for the interface named by the id.
    unsafe { writer.GetServiceForStream(stream, &GUID::zeroed(), &ICodecAPI::IID, &mut codec) }
        .ok()?;
    // SAFETY: on success the pointer is an `ICodecAPI` whose reference is now ours.
    (!codec.is_null()).then(|| unsafe { ICodecAPI::from_raw(codec) })
}

fn uses_hardware(writer: &IMFSinkWriter, stream: u32) -> bool {
    let Ok(writer) = writer.cast::<IMFSinkWriterEx>() else {
        return false;
    };
    (0..8).any(|index| {
        let mut transform = None;
        // SAFETY: a valid out pointer; past the last transform the call fails.
        let found = unsafe { writer.GetTransformForStream(stream, index, None, &mut transform) };
        found.is_ok()
            && transform.is_some_and(|transform| {
                // SAFETY: a live transform; the attribute is read for its presence only.
                unsafe {
                    transform
                        .GetAttributes()
                        .is_ok_and(|a| a.GetStringLength(&MFT_ENUM_HARDWARE_URL_Attribute).is_ok())
                }
            })
    })
}
