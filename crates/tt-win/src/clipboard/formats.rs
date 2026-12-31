//! Format ids, names and what can be copied byte for byte.

use windows::Win32::System::DataExchange::{GetClipboardFormatNameW, RegisterClipboardFormatW};
use windows::core::PCWSTR;

use super::format::{BITMAP, DIB, DIB_V5, OEM_TEXT, TEXT, UNICODE_TEXT};
use crate::handle::wide;

/// The id of a named format, the same for every process in the session.
pub fn register_format(name: &str) -> u32 {
    let name = wide(name);
    // SAFETY: NUL terminated and alive during the call.
    unsafe { RegisterClipboardFormatW(PCWSTR(name.as_ptr())) }
}

/// Name of a registered format; empty for standard formats.
pub fn format_name(id: u32) -> String {
    let mut buffer = [0u16; 128];
    // SAFETY: the buffer is passed with its length.
    let length = unsafe { GetClipboardFormatNameW(id, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

/// Why a clipboard cannot be restored exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unfaithful {
    /// Private, GDI-object or owner-display format.
    PrivateFormat(u32),
    Metafile,
    /// A bitmap handle with no device-independent copy.
    BitmapWithoutDib,
    VirtualFiles,
    /// Delayed data that was not delivered, or an empty handle.
    Unreadable(u32),
    TooLarge,
}

/// What a snapshot does with one enumerated format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Treatment {
    Copy,
    /// Synthesized by Windows, or plumbing that only makes sense to the source.
    Skip,
    Refuse(Unfaithful),
}

/// OLE bookkeeping that points back into the source process.
const OLE_PLUMBING: [&str; 2] = ["DataObject", "Ole Private Data"];
const VIRTUAL_FILES: [&str; 3] = [
    "FileGroupDescriptorW",
    "FileGroupDescriptor",
    "FileContents",
];

/// `all` is the full enumeration, `index` the position of the format in it and
/// `name` its registered name.
pub(crate) fn treatment(all: &[u32], index: usize, name: &str) -> Treatment {
    let id = all[index];
    let earlier = &all[..index];
    let has = |f: u32| all.contains(&f);
    match id {
        // Windows lists synthesized text formats after the one they come from.
        TEXT | OEM_TEXT if earlier.contains(&UNICODE_TEXT) => Treatment::Skip,
        BITMAP if has(DIB) || has(DIB_V5) => Treatment::Skip,
        BITMAP => Treatment::Refuse(Unfaithful::BitmapWithoutDib),
        // A synthesized palette.
        9 if has(DIB) || has(DIB_V5) => Treatment::Skip,
        // Synthesis lists DIB or DIBV5, then BITMAP, then the other DIB kind.
        DIB if earlier.contains(&DIB_V5) && earlier.contains(&BITMAP) => Treatment::Skip,
        DIB_V5 if earlier.contains(&DIB) && earlier.contains(&BITMAP) => Treatment::Skip,
        3 | 14 => Treatment::Refuse(Unfaithful::Metafile),
        9 | 0x80..=0x8F | 0x200..=0x3FF => Treatment::Refuse(Unfaithful::PrivateFormat(id)),
        _ if VIRTUAL_FILES.contains(&name) => Treatment::Refuse(Unfaithful::VirtualFiles),
        _ if OLE_PLUMBING.contains(&name) => Treatment::Skip,
        _ => Treatment::Copy,
    }
}

#[cfg(test)]
mod tests;
