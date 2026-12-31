//! `Windows.Media.Ocr`, on a thread of its own in the multithreaded apartment.

use std::sync::OnceLock;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use tt_core::capture::Picture;
use windows::Globalization::Language as WinLanguage;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::{OcrEngine, OcrResult};
use windows::Storage::Streams::DataWriter;
use windows::System::UserProfile::GlobalizationPreferences;
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::core::HSTRING;

use super::layout::{Line, Span, Word, merge_columns, spans, text};
use super::picture::{Pixels, cut};
use super::{Cancel, Language, MAX_TEXT, OcrError};

const E_FAIL: i32 = 0x8000_4005_u32 as i32;
/// For a whole picture.
const LIMIT: Duration = Duration::from_secs(60);
/// How soon a cancel is noticed while Windows reads one slice.
const NOTICE: Duration = Duration::from_millis(50);
/// Pictures up to this size are doubled, which small screen text needs.
const DOUBLE_UP_TO: u64 = 16_000_000;
/// The largest side of a slice, in source pixels.
const SLICE: u32 = 2048;
/// Rows two slices share: taller than a line of text.
const OVERLAP_Y: u32 = 160;
/// Columns two slices share: wider than twice a word.
const OVERLAP_X: u32 = 400;
/// Smaller bitmaps are padded with white.
const MIN_SIDE: u32 = 64;

/// Keeps the multithreaded apartment alive for the rest of the process. Leaving it with the
/// last thread would unload the engine under the class factories that `windows` caches.
fn keep_apartment() -> Result<(), OcrError> {
    static KEPT: OnceLock<bool> = OnceLock::new();
    // SAFETY: never given back, so the cookie is not needed. Threads without an apartment of
    // their own belong to this one.
    let kept = KEPT.get_or_init(|| unsafe { CoIncrementMTAUsage() }.is_ok());
    kept.then_some(()).ok_or(OcrError::Windows(E_FAIL))
}

impl From<windows::core::Error> for OcrError {
    fn from(error: windows::core::Error) -> Self {
        Self::Windows(error.code().0)
    }
}

/// Runs `work` on a named thread of its own and waits for it.
fn on_thread<T: Send>(work: impl FnOnce() -> Result<T, OcrError> + Send) -> Result<T, OcrError> {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new()
            .name("ocr-windows".to_owned())
            .spawn_scoped(scope, || {
                keep_apartment()?;
                work()
            })
            .map_err(|_| OcrError::Windows(E_FAIL))?;
        thread.join().unwrap_or(Err(OcrError::Windows(E_FAIL)))
    })
}

/// The languages Windows can read on this PC, in its order.
pub fn languages() -> Result<Vec<Language>, OcrError> {
    on_thread(|| {
        let mut out = Vec::new();
        for language in OcrEngine::AvailableRecognizerLanguages()? {
            let tag = language.LanguageTag()?.to_string_lossy();
            let display_name = language.DisplayName()?.to_string_lossy();
            let native = language.NativeName().ok().map(|s| s.to_string_lossy());
            let name = native
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| display_name.clone());
            out.push(Language {
                tag,
                name,
                display_name,
            });
        }
        Ok(out)
    })
}

/// The user's Windows languages, preferred first.
pub fn user_languages() -> Result<Vec<String>, OcrError> {
    on_thread(|| {
        let tags = GlobalizationPreferences::Languages()?;
        Ok(tags.into_iter().map(|tag| tag.to_string_lossy()).collect())
    })
}

/// The text of `picture` in the language `tag` of [`languages`], lines split by `\n`; empty
/// when there is none. Blocks: call it on a worker thread.
pub fn read(picture: &Picture, tag: &str, cancel: &Cancel) -> Result<String, OcrError> {
    read_within(picture, tag, cancel, LIMIT)
}

pub(super) fn read_within(
    picture: &Picture,
    tag: &str,
    cancel: &Cancel,
    limit: Duration,
) -> Result<String, OcrError> {
    let deadline = Instant::now() + limit;
    if cancel.is_cancelled() {
        return Err(OcrError::Cancelled);
    }
    on_thread(|| {
        let engine = engine(tag)?;
        let pixels = u64::from(picture.width()) * u64::from(picture.height());
        let scale = if pixels <= DOUBLE_UP_TO { 2 } else { 1 };
        let side = (OcrEngine::MaxImageDimension()? / scale).clamp(MIN_SIDE, SLICE);
        let columns = spans(picture.width(), side, OVERLAP_X);
        let mut lines = Vec::new();
        let mut length = 0;
        if pixels == 0 {
            return Ok(String::new());
        }
        for row in spans(picture.height(), side, OVERLAP_Y) {
            let mut parts = Vec::with_capacity(columns.len());
            for column in &columns {
                if cancel.is_cancelled() {
                    return Err(OcrError::Cancelled);
                }
                let part = cut(
                    picture,
                    (column.start, row.start),
                    (column.len, row.len),
                    scale,
                );
                let result = recognize(&engine, part.at_least(MIN_SIDE), cancel, deadline)?;
                let slice = (*column, row, scale);
                parts.push(owned_lines(&result, slice)?);
            }
            let merged = merge_columns(parts);
            length += merged
                .iter()
                .flatten()
                .map(|w| w.text.len() + 1)
                .sum::<usize>();
            if length > MAX_TEXT {
                return Err(OcrError::TooMuchText);
            }
            lines.extend(merged);
        }
        Ok(text(&lines))
    })
}

fn engine(tag: &str) -> Result<OcrEngine, OcrError> {
    // A tag Windows refuses as a language is a language it cannot read.
    let language =
        WinLanguage::CreateLanguage(&HSTRING::from(tag)).map_err(|_| OcrError::NoReader)?;
    if !OcrEngine::IsLanguageSupported(&language)? {
        return Err(OcrError::NoReader);
    }
    // A null engine comes back as an error.
    OcrEngine::TryCreateFromLanguage(&language).map_err(|_| OcrError::NoReader)
}

fn recognize(
    engine: &OcrEngine,
    pixels: Pixels,
    cancel: &Cancel,
    deadline: Instant,
) -> Result<OcrResult, OcrError> {
    let writer = DataWriter::new()?;
    writer.WriteBytes(&pixels.bgra)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Bgra8,
        pixels.width as i32,
        pixels.height as i32,
    )?;
    let operation = engine.RecognizeAsync(&bitmap)?;
    let (done, result) = channel();
    operation.when(move |read| {
        // The waiter may have given up.
        let _ = done.send(read);
    })?;
    loop {
        match result.recv_timeout(NOTICE) {
            Ok(read) => return Ok(read?),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(OcrError::Cancelled),
        }
        let stop = if cancel.is_cancelled() {
            OcrError::Cancelled
        } else if Instant::now() >= deadline {
            OcrError::TimedOut
        } else {
            continue;
        };
        // It is abandoned either way.
        let _ = operation.Cancel();
        return Err(stop);
    }
}

/// The words of one slice that are its to report, placed in the whole picture.
fn owned_lines(
    result: &OcrResult,
    (column, row, scale): (Span, Span, u32),
) -> Result<Vec<Line>, OcrError> {
    let scale = scale as f32;
    let mut lines = Vec::new();
    for line in result.Lines()? {
        let mut words = Line::new();
        for word in line.Words()? {
            let at = word.BoundingRect()?;
            let word = Word {
                text: word.Text()?.to_string_lossy(),
                left: at.X / scale + column.start as f32,
                top: at.Y / scale + row.start as f32,
                width: at.Width / scale,
                height: at.Height / scale,
            };
            if column.owns(word.left + word.width / 2.0) && row.owns(word.top + word.height / 2.0) {
                words.push(word);
            }
        }
        if !words.is_empty() {
            lines.push(words);
        }
    }
    Ok(lines)
}
