//! The stream in a fragmented MP4, and a sound track that gets nothing. The file is written by
//! a copy of the recorder's sink writer setup (its writer is private to the video module).

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use tt_core::capture::audio::Source;
use tt_core::capture::record::timeline::Timeline;
use windows::Win32::Media::MediaFoundation::*;
use windows::core::{GUID, PCWSTR};

use super::{Fake, Open, ms};
use crate::record::audio::Sources;
use crate::record::audio::devices::Com;
use crate::record::audio::pump::{Board, Pump};
use crate::record::video::{SOUND_CHANNELS, SOUND_RATE};

const PICTURE: Duration = Duration::from_millis(100);

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// COM and Media Foundation on this thread.
struct Runtime {
    _com: Com,
}

impl Runtime {
    fn start() -> Self {
        let com = Com::start();
        // SAFETY: balanced by `drop`.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) }.unwrap();
        Self { _com: com }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: the start succeeded.
        let _ = unsafe { MFShutdown() };
    }
}

fn kind(major: GUID, subtype: GUID, numbers: &[(GUID, u32)]) -> IMFMediaType {
    // SAFETY: a new media type and constant keys.
    unsafe {
        let kind = MFCreateMediaType().unwrap();
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &major).unwrap();
        kind.SetGUID(&MF_MT_SUBTYPE, &subtype).unwrap();
        for (key, value) in numbers {
            kind.SetUINT32(key, *value).unwrap();
        }
        kind
    }
}

struct Writer(IMFSinkWriter);

impl Writer {
    /// Video stream 0 and sound stream 1, as the recorder sets them up.
    fn create(path: &Path) -> Self {
        let path = wide(path);
        let video = |subtype| {
            let numbers = [
                (MF_MT_AVG_BITRATE, 1_000_000),
                (MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32),
            ];
            let kind = kind(MFMediaType_Video, subtype, &numbers);
            // SAFETY: a live media type and constant keys.
            unsafe {
                kind.SetUINT64(&MF_MT_FRAME_SIZE, 320 << 32 | 192).unwrap();
                kind.SetUINT64(&MF_MT_FRAME_RATE, 30 << 32 | 1).unwrap();
            }
            kind
        };
        let sound = |subtype, bytes_per_second| {
            let numbers = [
                (MF_MT_AUDIO_BITS_PER_SAMPLE, 16),
                (MF_MT_AUDIO_SAMPLES_PER_SECOND, SOUND_RATE),
                (MF_MT_AUDIO_NUM_CHANNELS, SOUND_CHANNELS),
                (MF_MT_AUDIO_BLOCK_ALIGNMENT, SOUND_CHANNELS * 2),
                (MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes_per_second),
            ];
            kind(MFMediaType_Audio, subtype, &numbers)
        };
        // SAFETY: a terminated path, live objects and constant keys.
        unsafe {
            let stream = MFCreateFile(
                MF_ACCESSMODE_READWRITE,
                MF_OPENMODE_FAIL_IF_EXIST,
                MF_FILEFLAGS_NONE,
                PCWSTR(path.as_ptr()),
            )
            .unwrap();
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 3).unwrap();
            let attributes = attributes.unwrap();
            attributes
                .SetGUID(
                    &MF_TRANSCODE_CONTAINERTYPE,
                    &MFTranscodeContainerType_FMPEG4,
                )
                .unwrap();
            attributes
                .SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)
                .unwrap();
            attributes.SetUINT32(&MF_LOW_LATENCY, 1).unwrap();
            let writer = MFCreateSinkWriterFromURL(None, &stream, &attributes).unwrap();
            assert_eq!(writer.AddStream(&video(MFVideoFormat_H264)).unwrap(), 0);
            writer
                .SetInputMediaType(0, &video(MFVideoFormat_NV12), None)
                .unwrap();
            assert_eq!(
                writer.AddStream(&sound(MFAudioFormat_AAC, 20_000)).unwrap(),
                1
            );
            let input = sound(MFAudioFormat_PCM, SOUND_RATE * SOUND_CHANNELS * 2);
            writer.SetInputMediaType(1, &input, None).unwrap();
            writer.BeginWriting().unwrap();
            Self(writer)
        }
    }

    fn write(&self, stream: u32, bytes: &[u8], time: Duration, duration: Duration) {
        let ticks = |time: Duration| (time.as_nanos() / 100) as i64;
        // SAFETY: the buffer is as long as the bytes and written between lock and unlock.
        unsafe {
            let buffer = MFCreateMemoryBuffer(bytes.len() as u32).unwrap();
            let mut data = std::ptr::null_mut();
            buffer.Lock(&mut data, None, None).unwrap();
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
            buffer.Unlock().unwrap();
            buffer.SetCurrentLength(bytes.len() as u32).unwrap();
            let sample = MFCreateSample().unwrap();
            sample.AddBuffer(&buffer).unwrap();
            sample.SetSampleTime(ticks(time)).unwrap();
            sample.SetSampleDuration(ticks(duration)).unwrap();
            self.0.WriteSample(stream, &sample).unwrap();
        }
    }

    fn sound(&self, samples: &[i16], time: Duration) {
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let frames = samples.len() as u64 / u64::from(SOUND_CHANNELS);
        let length = Duration::from_nanos(frames * 1_000_000_000 / u64::from(SOUND_RATE));
        self.write(1, &bytes, time, length);
    }
}

/// Ends the process when Media Foundation hangs.
fn time_limit() -> mpsc::Sender<()> {
    let (guard, dropped) = mpsc::channel();
    std::thread::spawn(move || {
        if dropped.recv_timeout(Duration::from_secs(40)) == Err(mpsc::RecvTimeoutError::Timeout) {
            std::process::abort();
        }
    });
    guard
}

/// Writes `length` of video with what `sound` adds, and reads back the decoded sound frames and
/// the number of pictures.
fn write(path: &Path, length: Duration, sound: impl FnOnce(&Writer)) -> (usize, usize) {
    let _runtime = Runtime::start();
    let writer = Writer::create(path);
    let mut nv12 = vec![128u8; 320 * 192 * 3 / 2];
    nv12[..320 * 192].fill(80);
    let mut time = Duration::ZERO;
    while time < length {
        writer.write(0, &nv12, time, PICTURE);
        time += PICTURE;
    }
    sound(&writer);
    // SAFETY: called once, after the last sample.
    unsafe { writer.0.Finalize() }.expect("finalize");
    drop(writer);
    read(path)
}

fn read(path: &Path) -> (usize, usize) {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    // SAFETY: a terminated path.
    let reader = unsafe { MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), None) }.unwrap();
    let count = |stream: u32, mut take: Box<dyn FnMut(u32) + '_>| loop {
        let (mut flags, mut sample) = (0, None);
        // SAFETY: valid out pointers.
        unsafe {
            if reader
                .ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))
                .is_err()
            {
                return;
            }
            if let Some(sample) = sample {
                take(sample.GetTotalLength().unwrap());
            }
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            return;
        }
    };
    let mut bytes = 0;
    let audio = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    // SAFETY: a new media type, constant keys and a live reader.
    let has_sound = unsafe {
        let pcm = MFCreateMediaType().unwrap();
        pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).unwrap();
        pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).unwrap();
        reader.SetCurrentMediaType(audio, None, &pcm).is_ok()
    };
    if has_sound {
        count(audio, Box::new(|length| bytes += length as usize));
    }
    let mut pictures = 0;
    let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    count(video, Box::new(|_| pictures += 1));
    (bytes / 4, pictures)
}

/// SR-01 and SR-02 for sound: two seconds with a pause, from a device with gaps.
#[test]
fn the_stream_fills_the_video_and_a_pause_takes_its_time_out() {
    let _limit = time_limit();
    let folder = tempfile::tempdir().unwrap();
    let board = Board::default();
    let sources = Sources {
        system: true,
        microphone: false,
    };
    let mut pump = Pump::new(ms(5_000), sources, &board);
    let device = Fake::default();
    pump.add(Source::System, Box::new(Open(device.clone())));
    let (send, blocks) = mpsc::channel();
    pump.begin(Box::new(move |at, samples| {
        send.send((at, samples.to_vec())).unwrap();
    }));
    // sound for the first 100 ms of every half second only
    for turn in 0..300u64 {
        let now = 5_000 + turn * 10;
        if turn % 50 < 10 {
            device.put(ms(now - 10), 480);
        }
        pump.turn(ms(now));
    }
    pump.finish(ms(8_000));
    // the video starts at 5 s, is paused from 6 s to 6.5 s and ends at 7.5 s
    let mut line = Timeline::new(ms(5_000));
    line.pause(ms(6_000));
    line.resume(ms(6_500));
    let (frames, pictures) = write(&folder.path().join("a.mp4"), ms(2_000), |writer| {
        let mut end = Duration::ZERO;
        for (at, samples) in blocks.try_iter() {
            // as `SoundInput::push` does, up to the stop
            let Some((skip, take, time)) = line.clip(at, samples.len() / 2, 48_000) else {
                continue;
            };
            if time >= ms(2_000) {
                break;
            }
            assert!(time.abs_diff(end) < ms(1), "{time:?} {end:?}");
            end = time + Duration::from_micros(take as u64 * 1_000_000 / 48_000);
            writer.sound(&samples[skip * 2..(skip + take) * 2], time);
        }
        assert!(end.abs_diff(ms(2_000)) <= ms(10), "{end:?}");
    });
    // AAC pads to whole blocks of 1024.
    assert!((95_000..=100_000).contains(&frames), "{frames}");
    assert!(pictures > 0);
}

/// The names of the top-level boxes of a file.
fn boxes(path: &Path) -> Vec<String> {
    let data = std::fs::read(path).unwrap();
    let (mut at, mut names) = (0, Vec::new());
    while at + 8 <= data.len() {
        let size = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        names.push(String::from_utf8_lossy(&data[at + 4..at + 8]).into_owned());
        at += size.max(8);
    }
    names
}

/// What the media sink does when a recording ends before the first block of sound: probed here.
#[test]
fn a_sound_track_without_samples_needs_one_block_of_silence() {
    let _limit = time_limit();
    let folder = tempfile::tempdir().unwrap();
    let _runtime = Runtime::start();
    for (name, frames) in [("none", 0usize), ("one", 1), ("ten-ms", 480)] {
        let path = folder.path().join(format!("{name}.mp4"));
        let writer = Writer::create(&path);
        let nv12 = vec![128u8; 320 * 192 * 3 / 2];
        for n in 0..10 {
            writer.write(0, &nv12, PICTURE * n, PICTURE);
        }
        if frames > 0 {
            writer.sound(&vec![0; frames * 2], Duration::ZERO);
        }
        // SAFETY: called once, after the last sample.
        let finalized = unsafe { writer.0.Finalize() };
        drop(writer);
        let path_wide = wide(&path);
        // SAFETY: a terminated path.
        let opens = unsafe { MFCreateSourceReaderFromURL(PCWSTR(path_wide.as_ptr()), None) };
        println!(
            "{name}: finalize {:?}, readable {}, {} bytes, {:?}",
            finalized.map_err(|e| e.code()),
            opens.is_ok(),
            std::fs::metadata(&path).unwrap().len(),
            boxes(&path),
        );
        assert_eq!(opens.is_ok(), frames > 0, "{name}");
    }
}
