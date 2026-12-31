//! Opening a device and sending it a control code.

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::core::PCWSTR;

use crate::handle::OwnedHandle;

/// Opens an existing device. `access` 0 allows only queries.
pub(crate) fn open(path: &[u16], access: u32) -> windows::core::Result<OwnedHandle> {
    debug_assert_eq!(path.last(), Some(&0));
    // SAFETY: `path` is NUL-terminated and outlives the call.
    unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES::default(),
            Some(HANDLE::default()),
        )
    }
    .map(OwnedHandle)
}

/// The number of bytes written to `output`. Only for codes that read from the device.
pub(crate) fn control(
    device: &OwnedHandle,
    code: u32,
    input: &[u8],
    output: &mut [u8],
) -> windows::core::Result<usize> {
    let mut written = 0u32;
    // SAFETY: both buffers are passed with their lengths and the call is synchronous.
    unsafe {
        DeviceIoControl(
            device.0,
            code,
            Some(input.as_ptr().cast()),
            input.len() as u32,
            Some(output.as_mut_ptr().cast()),
            output.len() as u32,
            Some(&mut written),
            None,
        )
    }?;
    Ok((written as usize).min(output.len()))
}

/// The little-endian `u32` at `offset`, if the buffer is long enough.
pub(crate) fn u32_at(buffer: &[u8], offset: usize) -> Option<u32> {
    let bytes = buffer.get(offset..offset + 4)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}
