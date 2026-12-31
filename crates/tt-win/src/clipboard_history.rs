//! The Windows clipboard history (Win+V), through WinRT.
//!
//! Windows wants the calling process to have focus. The `Clipboard` class only
//! activates in a single-threaded apartment, so every call runs on its own STA
//! thread with a timeout; completion handlers are agile and need no pumping.

use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tt_core::convert::{CfHtml, html_to_text};

use windows::ApplicationModel::DataTransfer::{
    Clipboard, ClipboardHistoryItem, ClipboardHistoryItemsResultStatus, DataPackageView,
    StandardDataFormats,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize};

use crate::lane::{Cancel, Lane};

/// 100 ns ticks between 1601-01-01 and the Unix epoch.
const UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;
/// Windows keeps at most 4 MB per item; this leaves room for decoding.
const MAX_STREAM: u64 = 64 << 20;
const PREVIEW_CHARS: usize = 512;

#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    /// The user has clipboard history off.
    #[error("clipboard history is off")]
    Disabled,
    #[error("access to the clipboard history was denied")]
    Denied,
    #[error("the history item is no longer available")]
    Removed,
    #[error("the clipboard history did not answer in time")]
    Timeout,
    #[error("clipboard history: {0}")]
    Os(#[from] windows::core::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Text,
    Html,
    Image,
    Other,
}

/// One row of the history list.
pub struct HistoryEntry {
    pub id: String,
    pub copied: SystemTime,
    pub kind: ItemKind,
    /// The start of the item's text.
    pub preview: Option<String>,
    /// The image as PNG, for items of kind `Image`.
    pub bitmap: Option<Vec<u8>>,
}

impl fmt::Debug for HistoryEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistoryEntry")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .finish()
    }
}

/// Everything one item offers.
pub struct HistoryContent {
    pub text: Option<String>,
    /// A complete `HTML Format` block.
    pub html: Option<String>,
    pub rtf: Option<String>,
    /// The image as PNG.
    pub bitmap: Option<Vec<u8>>,
}

impl fmt::Debug for HistoryContent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistoryContent")
            .field("text_bytes", &self.text.as_ref().map(String::len))
            .field("html_bytes", &self.html.as_ref().map(String::len))
            .field("rtf_bytes", &self.rtf.as_ref().map(String::len))
            .field("bitmap_bytes", &self.bitmap.as_ref().map(Vec::len))
            .finish()
    }
}

/// Keeps WinRT initialised on the worker thread.
struct Apartment;

impl Apartment {
    fn enter() -> Result<Self, HistoryError> {
        // SAFETY: a fresh thread; balanced by Drop.
        unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }?;
        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: pairs the successful RoInitialize on this thread.
        unsafe { RoUninitialize() };
    }
}

/// A stuck call makes further ones fail with `Timeout` at once, so that threads
/// cannot pile up.
static LANE: Lane = Lane::new("tt-history");

fn run<T: Send + 'static>(
    timeout: Duration,
    job: impl FnOnce(&Cancel) -> Result<T, HistoryError> + Send + 'static,
) -> Result<T, HistoryError> {
    LANE.run(timeout, |cancel| {
        let _apartment = Apartment::enter()?;
        job(cancel)
    })
    .unwrap_or(Err(HistoryError::Timeout))
}

fn items() -> Result<Vec<ClipboardHistoryItem>, HistoryError> {
    if !Clipboard::IsHistoryEnabled()? {
        return Err(HistoryError::Disabled);
    }
    let result = Clipboard::GetHistoryItemsAsync()?.join()?;
    match result.Status()? {
        ClipboardHistoryItemsResultStatus::Success => {}
        ClipboardHistoryItemsResultStatus::AccessDenied => return Err(HistoryError::Denied),
        _ => return Err(HistoryError::Disabled),
    }
    Ok(result.Items()?.into_iter().collect())
}

fn find(id: &str) -> Result<ClipboardHistoryItem, HistoryError> {
    items()?
        .into_iter()
        .find(|item| item.Id().is_ok_and(|other| other.to_string_lossy() == id))
        .ok_or(HistoryError::Removed)
}

fn bitmap_png(view: &DataPackageView) -> Result<Vec<u8>, HistoryError> {
    let stream = view.GetBitmapAsync()?.join()?.OpenReadAsync()?.join()?;
    let size = stream.Size()?;
    if size > MAX_STREAM {
        return Err(HistoryError::Removed);
    }
    let reader = DataReader::CreateDataReader(&stream)?;
    let loaded = reader.LoadAsync(size as u32)?.join()?;
    let mut bytes = vec![0; loaded as usize];
    reader.ReadBytes(&mut bytes)?;
    // History hands out a BMP or PNG file; callers always get PNG.
    crate::imaging::to_png(&bytes).map_err(|_| HistoryError::Removed)
}

fn text_of(view: &DataPackageView) -> Result<Option<String>, HistoryError> {
    if !view.Contains(&StandardDataFormats::Text()?)? {
        return Ok(None);
    }
    Ok(Some(view.GetTextAsync()?.join()?.to_string_lossy()))
}

/// A picture without text shows as an image even if it also has HTML (a
/// browser's "Copy image"), so that the row has a thumbnail.
fn classify(has_text: bool, has_html: bool, has_bitmap: bool) -> ItemKind {
    if !has_text && has_bitmap {
        ItemKind::Image
    } else if has_html {
        ItemKind::Html
    } else if has_text {
        ItemKind::Text
    } else {
        ItemKind::Other
    }
}

/// The visible text of an `HTML Format` block, for items without plain text.
fn html_preview(cf_html: &str) -> Option<String> {
    let fragment = CfHtml::parse(cf_html.as_bytes()).fragment;
    html_to_text(&fragment)
        .ok()
        .filter(|text| !text.trim().is_empty())
}

fn entry(item: &ClipboardHistoryItem) -> Result<HistoryEntry, HistoryError> {
    let view = item.Content()?;
    let text = text_of(&view)?;
    let has_html = view.Contains(&StandardDataFormats::Html()?)?;
    let has_bitmap = view.Contains(&StandardDataFormats::Bitmap()?)?;
    let kind = classify(text.is_some(), has_html, has_bitmap);
    let text = match text {
        None if kind == ItemKind::Html => {
            html_preview(&view.GetHtmlFormatAsync()?.join()?.to_string_lossy())
        }
        text => text,
    };
    let ticks = (item.Timestamp()?.universal_time - UNIX_EPOCH_TICKS).max(0);
    Ok(HistoryEntry {
        id: item.Id()?.to_string_lossy(),
        copied: UNIX_EPOCH + Duration::from_nanos(ticks.unsigned_abs().saturating_mul(100)),
        kind,
        preview: text.map(|t| t.chars().take(PREVIEW_CHARS).collect()),
        bitmap: (kind == ItemKind::Image)
            .then(|| bitmap_png(&view).ok())
            .flatten(),
    })
}

/// Leaves out items that vanished while being read, but does not turn "nothing
/// could be read" into an empty history.
fn readable(
    entries: impl Iterator<Item = Result<HistoryEntry, HistoryError>>,
) -> Result<Vec<HistoryEntry>, HistoryError> {
    let mut list = Vec::new();
    let mut failure = None;
    for entry in entries {
        match entry {
            Ok(entry) => list.push(entry),
            Err(error) => failure = Some(error),
        }
    }
    match failure {
        Some(error) if list.is_empty() => Err(error),
        _ => Ok(list),
    }
}

/// Whether the user has clipboard history switched on.
pub fn is_enabled(timeout: Duration) -> Result<bool, HistoryError> {
    run(timeout, |_| Ok(Clipboard::IsHistoryEnabled()?))
}

/// How many items the history holds. No item content is read.
pub fn count(timeout: Duration) -> Result<usize, HistoryError> {
    run(timeout, |_| Ok(items()?.len()))
}

/// The ids of the items, newest first. No item content is read.
pub fn ids(timeout: Duration) -> Result<Vec<String>, HistoryError> {
    run(timeout, |_| {
        items()?
            .iter()
            .map(|item| Ok(item.Id()?.to_string_lossy()))
            .collect()
    })
}

/// The history, newest first. Items that vanish while being read are left out.
pub fn list(timeout: Duration) -> Result<Vec<HistoryEntry>, HistoryError> {
    run(timeout, |_| readable(items()?.iter().map(entry)))
}

/// Reads every supported format of one item.
pub fn read_item(id: &str, timeout: Duration) -> Result<HistoryContent, HistoryError> {
    let id = id.to_owned();
    run(timeout, move |_| {
        let view = find(&id)?.Content()?;
        let html = view.Contains(&StandardDataFormats::Html()?)?;
        let rtf = view.Contains(&StandardDataFormats::Rtf()?)?;
        let bitmap = view.Contains(&StandardDataFormats::Bitmap()?)?;
        Ok(HistoryContent {
            text: text_of(&view)?,
            html: html
                .then(|| view.GetHtmlFormatAsync()?.join())
                .transpose()?
                .map(|s| s.to_string_lossy()),
            rtf: rtf
                .then(|| view.GetRtfAsync()?.join())
                .transpose()?
                .map(|s| s.to_string_lossy()),
            bitmap: bitmap.then(|| bitmap_png(&view)).transpose()?,
        })
    })
}

/// Removes one item from the history. After `Timeout` it may or may not be gone.
pub fn delete(id: &str, timeout: Duration) -> Result<(), HistoryError> {
    let id = id.to_owned();
    run(timeout, move |cancel| {
        let item = find(&id)?;
        if cancel.is_cancelled() {
            return Err(HistoryError::Timeout);
        }
        if Clipboard::DeleteItemFromHistory(&item)? {
            Ok(())
        } else {
            Err(HistoryError::Removed)
        }
    })
}

#[cfg(test)]
mod tests;
