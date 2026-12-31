//! Key frames of whole recordings of generated frames, with the hardware and the software
//! encoder; run by hand, as it uses the graphics card's encoder for about a minute.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use tt_core::capture::record::stop::{Limits, StopReason};
use tt_core::capture::{Point, Rect};
use windows::Win32::Media::MediaFoundation::*;
use windows::core::{PCWSTR, PWSTR};

use super::screen::solid;
use crate::grab::GrabError;
use crate::record::read::{Preview, TrimRequest, trim};
use crate::record::video::convert::{Converter, Input};
use crate::record::video::feed::{Feed, Shot};
use crate::record::video::mf::{Runtime, clock};
use crate::record::video::muxer::Sink;
use crate::record::video::recorder::{Plan, Recorder};
use crate::record::video::writer::Mp4Writer;
use crate::record::video::{Kept, Settings};

const SIZE: (u32, u32) = (1920, 1080);
/// New pictures for this long, then a still screen.
const BUSY: Duration = Duration::from_secs(6);
const LENGTH: Duration = Duration::from_secs(10);

/// A block that moves over a flat picture, at 60 Hz.
struct Moving {
    frames: Vec<Arc<Vec<u8>>>,
    start: Option<Duration>,
    sent: Duration,
    count: usize,
}

impl Moving {
    fn new() -> Self {
        let frames = (0..8)
            .map(|step| {
                let mut data = solid(SIZE, [200, 120, 40]);
                for y in 200..600 {
                    for x in 0..500 {
                        let at = (y * SIZE.0 as usize + step * 150 + x) * 4;
                        data[at..at + 3].fill(((x * 7 + y * 13) % 256) as u8);
                    }
                }
                Arc::new(data)
            })
            .collect();
        Self {
            frames,
            start: None,
            sent: Duration::ZERO,
            count: 0,
        }
    }
}

struct Taken(Duration, Arc<Vec<u8>>);

impl Shot for Taken {
    fn time(&self) -> Duration {
        self.0
    }

    fn size(&self) -> (u32, u32) {
        SIZE
    }

    fn read(&self, _: Rect) -> Result<Vec<u8>, GrabError> {
        Ok(Vec::clone(&self.1))
    }
}

impl Feed for Moving {
    type Shot = Taken;

    fn next(&mut self, timeout: Duration) -> Result<Option<Taken>, GrabError> {
        const REFRESH: Duration = Duration::from_millis(16);
        thread::sleep(timeout.min(REFRESH));
        let now = clock();
        let start = *self.start.get_or_insert(now);
        if now - self.sent < REFRESH || now - start > BUSY {
            return Ok(None);
        }
        self.sent = now;
        self.count += 1;
        let frame = Arc::clone(&self.frames[self.count / 2 % self.frames.len()]);
        Ok(Some(Taken(now, frame)))
    }
}

/// Records [`LENGTH`] with a tone, through the recorder.
fn record(folder: &Path, rate: u32, hardware: bool) -> (std::path::PathBuf, bool) {
    let settings = Settings {
        folder: folder.to_owned(),
        name: format!("{rate}-{hardware}.mp4"),
        frame_rate: rate,
        region: Rect {
            origin: Point::default(),
            width: SIZE.0,
            height: SIZE.1,
        },
        cursor: false,
        clicks: false,
        sound: true,
        limits: Limits::default(),
    };
    let plan = Plan {
        region_origin: Point::default(),
        origin: Point::default(),
        frame: SIZE,
    };
    let (ended, outcome) = mpsc::channel();
    let screen = Moving::new();
    let mut heard = clock();
    let recorder = Recorder::launch(
        settings,
        plan,
        move |sizes| Ok((screen, Converter::new(Input::Bgra8, sizes)?, false)),
        move |path, format| {
            let writer = Mp4Writer::open(path, format, hardware)?;
            println!("  encoder: {:?}", writer.encoder_name());
            let hardware = writer.hardware();
            Ok((Box::new(writer) as Box<dyn Sink>, hardware))
        },
        Box::new(move |result| ended.send(result).unwrap()),
    )
    .unwrap();
    let sound = recorder.sound();
    let until = clock() + LENGTH;
    let block = Duration::from_millis(10);
    let tone: Vec<i16> = (0..960i16).map(|s| (s / 2 % 48 - 24) * 300).collect();
    while clock() < until {
        while heard + block < clock() {
            sound.push(heard, &tone);
            heard += block;
        }
        thread::sleep(block);
    }
    let used = recorder.controller().status().hardware;
    assert!(recorder.finish(StopReason::User, Duration::from_secs(20)));
    let result = outcome.recv_timeout(Duration::from_secs(5)).unwrap();
    println!("  dropped {}", result.dropped);
    match result.kept {
        Kept::Saved { path, .. } => (path, used),
        other => panic!("{other:?}"),
    }
}

/// For every video sample: its time, whether it is marked clean, and its slice types.
fn samples(path: &Path) -> Vec<(Duration, bool, Vec<u8>)> {
    let _runtime = Runtime::start().unwrap();
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a terminated path.
    let reader = unsafe { MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), None) }.unwrap();
    let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let mut found = Vec::new();
    loop {
        let (mut flags, mut time, mut sample) = (0, 0, None);
        // SAFETY: valid out pointers. A locked buffer holds `length` bytes until `Unlock`.
        unsafe {
            reader
                .ReadSample(
                    video,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut sample),
                )
                .unwrap();
            if let Some(sample) = sample {
                let clean = sample.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
                let buffer = sample.ConvertToContiguousBuffer().unwrap();
                let (mut data, mut length) = (std::ptr::null_mut(), 0);
                buffer.Lock(&mut data, None, Some(&mut length)).unwrap();
                let bytes = std::slice::from_raw_parts(data, length as usize);
                let slices = bytes
                    .windows(4)
                    .filter(|w| w[..3] == [0, 0, 1])
                    .map(|w| w[3] & 31)
                    .filter(|kind| (1..=5).contains(kind))
                    .collect();
                found.push((Duration::from_nanos(time as u64 * 100), clean, slices));
                buffer.Unlock().unwrap();
            }
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            return found;
        }
    }
}

fn hardware_encoders() -> Vec<String> {
    let _runtime = Runtime::start().unwrap();
    let output = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_H264,
    };
    let (mut list, mut count) = (std::ptr::null_mut(), 0);
    // SAFETY: valid out pointers; the array of `count` activation objects is ours, released
    // below, and each name is freed after it is copied.
    unsafe {
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            MFT_ENUM_FLAG_HARDWARE,
            None,
            Some(&output),
            &mut list,
            &mut count,
        )
        .unwrap();
        let names = std::slice::from_raw_parts_mut(list, count as usize)
            .iter_mut()
            .filter_map(Option::take)
            .filter_map(|activate| {
                let (mut name, mut length) = (PWSTR::null(), 0);
                activate
                    .GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut name, &mut length)
                    .ok()?;
                let text = name.to_string().ok();
                windows::Win32::System::Com::CoTaskMemFree(Some(name.0.cast()));
                text
            })
            .collect();
        windows::Win32::System::Com::CoTaskMemFree(Some(list.cast()));
        names
    }
}

#[test]
#[ignore = "uses the hardware encoder for about a minute; run alone, in release, with --nocapture"]
fn key_frames_of_whole_recordings_and_a_cut() {
    let _limit = super::time_limit(240);
    println!("hardware H.264 encoders: {:?}", hardware_encoders());
    let folder = tempfile::tempdir().unwrap();
    for rate in [30, 60] {
        for hardware in [true, false] {
            let (path, used) = record(folder.path(), rate, hardware);
            let all = samples(&path);
            let idr: Vec<u128> = all
                .iter()
                .filter(|s| s.2.contains(&5))
                .map(|s| s.0.as_millis())
                .collect();
            let gap = idr.windows(2).map(|w| w[1] - w[0]).max();
            let clean_without = all.iter().filter(|s| s.1 && !s.2.contains(&5)).count();
            let never = AtomicBool::new(false);
            let info = Preview::open(&path, folder.path(), (640, 640), &never)
                .unwrap()
                .info()
                .clone();
            println!(
                "{rate} fps, hardware {used}: {} samples, {:.2} MB, {:.2} s, {} IDR, longest gap \
                 {gap:?} ms, {clean_without} clean points without IDR\n  IDR at {idr:?}\n  \
                 key_frames {:?}",
                all.len(),
                info.bytes as f64 / 1e6,
                info.duration.as_secs_f64(),
                idr.len(),
                info.key_frames
                    .iter()
                    .map(|k| k.as_millis())
                    .collect::<Vec<_>>(),
            );
            if hardware {
                assert!(used, "no hardware encoder took the format");
                cut(folder.path(), &path, &never);
            }
            assert!(gap.is_some_and(|gap| gap <= 1500), "{idr:?}");
        }
    }
}

/// Cuts the middle out and decodes every picture of the copy.
fn cut(folder: &Path, source: &Path, never: &AtomicBool) {
    let part = folder.join("cut.part");
    let request = TrimRequest {
        source,
        part: &part,
        name: "cut.mp4",
        start: Duration::from_millis(3500),
        end: Duration::from_millis(7500),
    };
    let done = trim(&request, never, |_| {}).unwrap();
    let mut preview = Preview::open(&done.path, folder, (1920, 1080), never).unwrap();
    let mut original = Preview::open(source, folder, (1920, 1080), never).unwrap();
    let (mut pictures, mut worst) = (0, 0.0f64);
    while let Some(picture) = preview.next(never).unwrap() {
        // every tenth is compared with the same moment of the original
        if pictures % 10 == 0 {
            let at = done.start + picture.time + Duration::from_millis(1);
            let same = original.at(at, never).unwrap();
            let sum: u64 = picture
                .rgba
                .iter()
                .zip(&same.rgba)
                .map(|(a, b)| u64::from(a.abs_diff(*b)))
                .sum();
            worst = worst.max(sum as f64 / picture.rgba.len() as f64);
        }
        pictures += 1;
    }
    jumps(folder, source);
    let sound = super::read::read(&done.path).sound_length();
    println!(
        "  cut {:?}..{:?}: {pictures} of {} pictures decoded, worst mean difference {worst:.2}, \
         sound {:.2} s",
        done.start,
        done.end,
        preview.info().frames,
        sound.as_secs_f64(),
    );
    assert_eq!(pictures, preview.info().frames);
    assert!(worst < 2.0, "{worst}");
    std::fs::remove_file(done.path).unwrap();
}

/// A jump must show the picture that playing through shows at that time.
fn jumps(folder: &Path, source: &Path) {
    let never = AtomicBool::new(false);
    let mut preview = Preview::open(source, folder, (480, 270), &never).unwrap();
    let straight: Vec<_> = std::iter::from_fn(|| preview.next(&never).unwrap()).collect();
    let places = (0..straight.len()).step_by(17).rev();
    let wrong = places
        .filter(|&i| {
            let at = straight[i].time + Duration::from_millis(1);
            preview.at(at, &never).unwrap() != straight[i]
        })
        .count();
    assert_eq!(wrong, 0, "jumps that show another picture");
}
