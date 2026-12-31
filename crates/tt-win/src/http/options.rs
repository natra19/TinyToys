//! The request handle and the options set on it before it is sent.

use windows::Win32::Networking::WinHttp as wh;
use windows::Win32::Security::Cryptography::CERT_CONTEXT;
use windows::core::{HSTRING, PCWSTR};

use super::error::{HttpError, HttpErrorKind};
use super::handle::{Handle, failure};
use super::request::{Certificates, Proxy, Request, proxy_server};
use crate::cert_store;

pub(super) fn open_request(connect: &Handle, request: &Request) -> Result<Handle, HttpError> {
    // No escaping of the target. Windows still resolves `.` and `..` segments and turns `\\`
    // into `/` in the path, and cannot be told not to.
    let mut flags = wh::WINHTTP_OPEN_REQUEST_FLAGS(
        wh::WINHTTP_FLAG_ESCAPE_DISABLE.0 | wh::WINHTTP_FLAG_ESCAPE_DISABLE_QUERY.0,
    );
    if request.https {
        flags |= wh::WINHTTP_FLAG_SECURE;
    }
    // SAFETY: an open connection and NUL-terminated strings.
    Handle::new(unsafe {
        wh::WinHttpOpenRequest(
            connect.raw(),
            &HSTRING::from(request.method.as_str()),
            &HSTRING::from(request.target.as_str()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        )
    })
}

/// Every option that keeps Windows from acting on its own is required: a failure ends the
/// request.
pub(super) fn configure(handle: &Handle, request: &Request) -> Result<(), HttpError> {
    handle.set_u32(
        wh::WINHTTP_OPTION_DISABLE_FEATURE,
        wh::WINHTTP_DISABLE_COOKIES
            | wh::WINHTTP_DISABLE_REDIRECTS
            | wh::WINHTTP_DISABLE_AUTHENTICATION,
    )?;
    handle.set_u32(
        wh::WINHTTP_OPTION_AUTOLOGON_POLICY,
        wh::WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
    )?;
    if request.http2 {
        // Windows before 1607 stays on HTTP/1.1.
        let _ = handle.set_u32(
            wh::WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL,
            wh::WINHTTP_PROTOCOL_FLAG_HTTP2,
        );
    }
    if request.https {
        configure_tls(handle, request)?;
    }
    set_proxy(handle, &request.proxy)?;
    let millis = i32::try_from(request.timeout.as_millis())
        .unwrap_or(i32::MAX)
        .max(1);
    // Our own deadline and silence limit decide; these only end what a closed request leaves
    // behind. No receive timeout: an event stream may be silent for long.
    // SAFETY: an open request.
    unsafe { wh::WinHttpSetTimeouts(handle.raw(), millis, millis, millis, 0) }
        .map_err(|e| failure(&e))?;
    handle.set_u32(wh::WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, millis as u32)
}

fn configure_tls(handle: &Handle, request: &Request) -> Result<(), HttpError> {
    offer_certificate(handle, request.client_certificate.as_deref())?;
    match request.certificates {
        Certificates::Check => check_revocation(handle),
        Certificates::Ignore => handle.set_u32(
            wh::WINHTTP_OPTION_SECURITY_FLAGS,
            wh::SECURITY_FLAG_IGNORE_UNKNOWN_CA
                | wh::SECURITY_FLAG_IGNORE_CERT_DATE_INVALID
                | wh::SECURITY_FLAG_IGNORE_CERT_CN_INVALID
                | wh::SECURITY_FLAG_IGNORE_CERT_WRONG_USAGE,
        ),
    }
}

/// Offers the chosen certificate of the user's store, or none at all
/// (`WINHTTP_NO_CLIENT_CERT_CONTEXT`): Windows never picks one itself.
fn offer_certificate(handle: &Handle, thumbprint: Option<&str>) -> Result<(), HttpError> {
    let chosen = match thumbprint {
        // One that is gone cannot be used; the user chooses again.
        Some(thumbprint) => {
            Some(cert_store::find(thumbprint).ok_or(HttpErrorKind::ClientCertificateKey)?)
        }
        None => None,
    };
    let value = chosen.as_ref().map(|context| {
        // SAFETY: for this option WinHTTP takes the context pointer as the buffer, with the
        // size of the struct; `context` keeps it alive through the call below.
        unsafe {
            std::slice::from_raw_parts(context.as_ptr().cast::<u8>(), size_of::<CERT_CONTEXT>())
        }
    });
    // SAFETY: an open request; the value is empty or a live certificate context, which WinHTTP
    // duplicates.
    unsafe {
        wh::WinHttpSetOption(
            Some(handle.raw()),
            wh::WINHTTP_OPTION_CLIENT_CERT_CONTEXT,
            value,
        )
    }
    .map_err(|e| failure(&e))
}

/// Refuses a certificate known to be revoked and accepts one whose revocation cannot be
/// checked, as browsers do: private authorities often have no list to reach.
///
/// Windows before 10 2004 cannot be told the second half. There revocation is left unchecked,
/// which is what WinHTTP does by itself.
fn check_revocation(handle: &Handle) -> Result<(), HttpError> {
    let offline_passes = handle.set_u32(wh::WINHTTP_OPTION_IGNORE_CERT_REVOCATION_OFFLINE, 1);
    if offline_passes.is_err() {
        return Ok(());
    }
    handle.set_u32(
        wh::WINHTTP_OPTION_ENABLE_FEATURE,
        wh::WINHTTP_ENABLE_SSL_REVOCATION,
    )
}

/// `System` is how the session was opened.
fn set_proxy(handle: &Handle, proxy: &Proxy) -> Result<(), HttpError> {
    let mut address: Vec<u16>;
    let mut info = wh::WINHTTP_PROXY_INFO::default();
    match proxy {
        Proxy::System => return Ok(()),
        Proxy::None => info.dwAccessType = wh::WINHTTP_ACCESS_TYPE_NO_PROXY,
        Proxy::Manual(text) => {
            let server = proxy_server(text).ok_or(HttpErrorKind::InvalidProxy)?;
            address = server.encode_utf16().chain([0]).collect();
            info.dwAccessType = wh::WINHTTP_ACCESS_TYPE_NAMED_PROXY;
            info.lpszProxy = windows::core::PWSTR(address.as_mut_ptr());
        }
    }
    // SAFETY: the option takes the struct itself; WinHTTP copies it and its strings, which
    // live until the end of this function.
    unsafe {
        let bytes = std::slice::from_raw_parts((&raw const info).cast::<u8>(), size_of_val(&info));
        wh::WinHttpSetOption(Some(handle.raw()), wh::WINHTTP_OPTION_PROXY, Some(bytes))
    }
    .map_err(|e| failure(&e))
}
