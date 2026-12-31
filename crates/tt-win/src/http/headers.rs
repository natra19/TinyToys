//! Request headers in, response headers out, both as bytes.

use std::ffi::c_void;

use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows::Win32::Globalization::{CP_ACP, WideCharToMultiByte};
use windows::Win32::Networking::WinHttp as wh;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{PCSTR, PCWSTR, s, w};

use super::error::{HttpError, HttpErrorKind};
use super::handle::{Handle, failure};

type AddHeadersEx = unsafe extern "system" fn(
    *mut c_void,
    u32,
    u64,
    u64,
    u32,
    *const wh::WINHTTP_EXTENDED_HEADER,
) -> u32;

/// `WinHttpAddRequestHeadersEx` needs Windows build 20348, so it is looked up at run time:
/// importing it would stop the program from starting on Windows 10.
pub(super) fn narrow_add() -> Option<AddHeadersEx> {
    // SAFETY: a constant name of a DLL this program imports.
    let module = unsafe { GetModuleHandleW(w!("winhttp.dll")) }.ok()?;
    // SAFETY: a loaded module and a constant name.
    let address = unsafe { GetProcAddress(module, s!("WinHttpAddRequestHeadersEx")) }?;
    // SAFETY: the export of that name has this signature.
    Some(unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, AddHeadersEx>(address)
    })
}

/// Adds the headers one by one, in order. `narrow` passes UTF-8 bytes through; without it
/// (older Windows) a value must be ASCII and not empty.
pub(super) fn add(
    request: &Handle,
    headers: &[(String, String)],
    narrow: Option<AddHeadersEx>,
) -> Result<(), HttpError> {
    for (index, (name, value)) in headers.iter().enumerate() {
        match narrow {
            Some(add) => add_narrow(request, add, name, value),
            None if value.is_ascii() && !value.is_empty() => add_wide(request, name, value),
            None => return Err(HttpErrorKind::InvalidHeader(index).into()),
        }
        .map_err(|error| HttpError {
            kind: HttpErrorKind::InvalidHeader(index),
            code: error.code,
        })?;
    }
    Ok(())
}

fn add_narrow(
    request: &Handle,
    add: AddHeadersEx,
    name: &str,
    value: &str,
) -> Result<(), HttpError> {
    let name = [name.as_bytes(), b"\0"].concat();
    let value = [value.as_bytes(), b"\0"].concat();
    let header = wh::WINHTTP_EXTENDED_HEADER {
        Anonymous1: wh::WINHTTP_EXTENDED_HEADER_0 {
            pszName: PCSTR(name.as_ptr()),
        },
        Anonymous2: wh::WINHTTP_EXTENDED_HEADER_1 {
            pszValue: PCSTR(value.as_ptr()),
        },
    };
    // SAFETY: one header whose NUL-terminated strings live across the call.
    let result = unsafe { add(request.raw(), wh::WINHTTP_ADDREQ_FLAG_ADD, 0, 0, 1, &header) };
    if result == 0 {
        Ok(())
    } else {
        Err(HttpError::windows(result, 0))
    }
}

fn add_wide(request: &Handle, name: &str, value: &str) -> Result<(), HttpError> {
    let line: Vec<u16> = format!("{name}: {value}").encode_utf16().collect();
    // SAFETY: an open request; the length of the slice is passed with it.
    unsafe { wh::WinHttpAddRequestHeaders(request.raw(), &line, wh::WINHTTP_ADDREQ_FLAG_ADD) }
        .map_err(|e| failure(&e))
}

type QueryHeadersEx = unsafe extern "system" fn(
    *const c_void,
    u32,
    u64,
    u32,
    *mut u32,
    *const wh::WINHTTP_HEADER_NAME,
    *mut c_void,
    *mut u32,
    *mut *mut wh::WINHTTP_EXTENDED_HEADER,
    *mut u32,
) -> u32;

/// `WinHttpQueryHeadersEx`, of the same age as the one of [`narrow_add`].
pub(super) fn wire_query() -> Option<QueryHeadersEx> {
    // SAFETY: a constant name of a DLL this program imports.
    let module = unsafe { GetModuleHandleW(w!("winhttp.dll")) }.ok()?;
    // SAFETY: a loaded module and a constant name.
    let address = unsafe { GetProcAddress(module, s!("WinHttpQueryHeadersEx")) }?;
    // SAFETY: the export of that name has this signature.
    Some(unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, QueryHeadersEx>(address)
    })
}

type Pairs = Vec<(Vec<u8>, Vec<u8>)>;

/// The response headers, with values as the bytes the server sent. Windows groups them: those
/// of one name keep their order, the order across names is its own. Without `wire` (older
/// Windows) they are converted back from WinHTTP's text, see [`response_text`].
pub(super) fn response(request: &Handle, wire: Option<QueryHeadersEx>) -> Result<Pairs, HttpError> {
    match wire {
        Some(query) => wire_headers(request, query),
        None => Ok(split_lines(&response_text(
            request,
            wh::WINHTTP_QUERY_RAW_HEADERS_CRLF,
        )?)),
    }
}

fn wire_headers(request: &Handle, query: QueryHeadersEx) -> Result<Pairs, HttpError> {
    // Words, so that the array WinHTTP builds in the buffer is aligned.
    let mut buffer: Vec<u64> = Vec::new();
    let mut size = 0u32;
    let mut headers: *mut wh::WINHTTP_EXTENDED_HEADER = std::ptr::null_mut();
    let mut count = 0u32;
    loop {
        let out = if buffer.is_empty() {
            std::ptr::null_mut()
        } else {
            buffer.as_mut_ptr().cast()
        };
        // SAFETY: an open request with a response; `out` holds `size` bytes or is null, and
        // the other pointers are valid or null where that is allowed.
        let result = unsafe {
            query(
                request.raw(),
                wh::WINHTTP_QUERY_EX_ALL_HEADERS | wh::WINHTTP_QUERY_FLAG_WIRE_ENCODING,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null(),
                out,
                &mut size,
                &mut headers,
                &mut count,
            )
        };
        match result {
            0 => break,
            wh::ERROR_WINHTTP_HEADER_NOT_FOUND => return Ok(Vec::new()),
            code if code == ERROR_INSUFFICIENT_BUFFER.0 && buffer.len() * 8 < size as usize => {
                buffer.resize((size as usize).div_ceil(8), 0);
            }
            code => return Err(HttpError::windows(code, 0)),
        }
    }
    if headers.is_null() {
        return Ok(Vec::new());
    }
    // SAFETY: WinHTTP returned `count` headers inside `buffer`, which is still alive.
    let headers = unsafe { std::slice::from_raw_parts(headers, count as usize) };
    Ok(headers
        .iter()
        .map(|header| {
            // SAFETY: with wire encoding the narrow members are the ones filled in.
            let (name, value) = unsafe { (header.Anonymous1.pszName, header.Anonymous2.pszValue) };
            (text(name), text(value).trim_ascii().to_vec())
        })
        .collect())
}

/// Copies a NUL-terminated string of the header buffer.
fn text(pointer: PCSTR) -> Vec<u8> {
    if pointer.is_null() {
        return Vec::new();
    }
    // SAFETY: not null, and WinHTTP terminated it inside the buffer that is still alive.
    unsafe { pointer.as_bytes() }.to_vec()
}

/// A text of the response as bytes. WinHTTP widens it with the ANSI code page, so it is
/// narrowed with the same; with a multi-byte code page some bytes may be lost.
pub(super) fn response_text(request: &Handle, what: u32) -> Result<Vec<u8>, HttpError> {
    let mut size = 0u32;
    // SAFETY: no buffer, so only the needed size is written.
    let probe = unsafe {
        wh::WinHttpQueryHeaders(
            request.raw(),
            what,
            PCWSTR::null(),
            None,
            &mut size,
            std::ptr::null_mut(),
        )
    };
    if size == 0 {
        // An empty status text succeeds with nothing to read.
        return probe.map(|()| Vec::new()).map_err(|e| failure(&e));
    }
    let mut wide = vec![0u16; (size as usize).div_ceil(2)];
    // SAFETY: the buffer holds at least `size` bytes.
    unsafe {
        wh::WinHttpQueryHeaders(
            request.raw(),
            what,
            PCWSTR::null(),
            Some(wide.as_mut_ptr().cast()),
            &mut size,
            std::ptr::null_mut(),
        )
    }
    .map_err(|e| failure(&e))?;
    wide.truncate(size as usize / 2);
    narrow(&wide)
}

fn narrow(wide: &[u16]) -> Result<Vec<u8>, HttpError> {
    if wide.is_empty() {
        return Ok(Vec::new());
    }
    // SAFETY: a valid slice; without an output buffer only the size is returned.
    let size = unsafe { WideCharToMultiByte(CP_ACP, 0, wide, None, PCSTR::null(), None) };
    let mut bytes = vec![0; usize::try_from(size).unwrap_or(0)];
    // SAFETY: the output slice has the size asked for above.
    let written =
        unsafe { WideCharToMultiByte(CP_ACP, 0, wide, Some(&mut bytes), PCSTR::null(), None) };
    if written <= 0 {
        return Err(failure(&windows::core::Error::from_thread()));
    }
    Ok(bytes)
}

/// Splits `status line CRLF name: value CRLF … CRLF` into pairs, the status line left out.
pub(super) fn split_lines(raw: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    raw.split(|&byte| byte == b'\n')
        .skip(1)
        .filter_map(|line| {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            let colon = line.iter().position(|&byte| byte == b':')?;
            let value = line[colon + 1..].trim_ascii();
            Some((line[..colon].to_vec(), value.to_vec()))
        })
        .collect()
}
