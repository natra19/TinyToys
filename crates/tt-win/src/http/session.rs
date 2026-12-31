//! WinHTTP sessions: their connection pools and the settings every request inherits.

use std::sync::Arc;

use windows::Win32::Networking::WinHttp as wh;
use windows::core::PCWSTR;

use super::callback::status_callback;
use super::error::HttpError;
use super::handle::{Handle, failure};
use super::request::{Certificates, Proxy};

/// Shared by the requests of one window; cloning is cheap. Its connections are closed when the
/// last clone and the last response made through it are gone.
#[derive(Clone)]
pub struct Session {
    /// For [`Proxy::System`].
    system: Arc<SessionHandle>,
    /// For no proxy and a manual one: Windows lets a request name its proxy only here.
    direct: Arc<SessionHandle>,
}

pub(super) struct SessionHandle(Handle);

// SAFETY: a WinHTTP session handle may be used from any thread, and after it is opened it is
// only passed to `WinHttpConnect`.
unsafe impl Send for SessionHandle {}
// SAFETY: as above; WinHTTP synchronises concurrent use of a session.
unsafe impl Sync for SessionHandle {}

impl SessionHandle {
    pub(super) fn handle(&self) -> &Handle {
        &self.0
    }
}

impl Session {
    pub fn new() -> Result<Self, HttpError> {
        Ok(Self {
            system: open(wh::WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY)?,
            direct: open(wh::WINHTTP_ACCESS_TYPE_NO_PROXY)?,
        })
    }

    /// The session a request goes through.
    ///
    /// A certificate accepted without checks must not reach a checked request, and Windows
    /// carries it over within a session, also to new connections. So such a request gets a
    /// session that nothing else uses, and so does one with a client certificate.
    pub(super) fn pick(
        &self,
        proxy: &Proxy,
        certificates: Certificates,
        client_certificate: bool,
    ) -> Result<Arc<SessionHandle>, HttpError> {
        let private = client_certificate || certificates == Certificates::Ignore;
        let shared = match proxy {
            Proxy::System => &self.system,
            Proxy::None | Proxy::Manual(_) => &self.direct,
        };
        Ok(match (private, proxy) {
            (false, _) => Arc::clone(shared),
            (true, Proxy::System) => open(wh::WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY)?,
            (true, _) => open(wh::WINHTTP_ACCESS_TYPE_NO_PROXY)?,
        })
    }
}

fn open(access: wh::WINHTTP_ACCESS_TYPE) -> Result<Arc<SessionHandle>, HttpError> {
    // SAFETY: no agent and no proxy strings.
    let handle = Handle::new(unsafe {
        wh::WinHttpOpen(
            PCWSTR::null(),
            access,
            PCWSTR::null(),
            PCWSTR::null(),
            wh::WINHTTP_FLAG_ASYNC,
        )
    })?;
    require_modern_tls(&handle)?;
    // Keeps connections of one session away from every other session. Older Windows lacks the
    // option and has no such pool to share with our private sessions.
    let _ = handle.set_u32(wh::WINHTTP_OPTION_DISABLE_GLOBAL_POOLING, 1);
    // SAFETY: an open session and a callback that lives as long as the program.
    let previous = unsafe {
        wh::WinHttpSetStatusCallback(
            handle.raw(),
            Some(status_callback),
            wh::WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS,
            0,
        )
    };
    // `WINHTTP_INVALID_STATUS_CALLBACK` is -1.
    if previous.is_some_and(|previous| previous as usize == usize::MAX) {
        return Err(failure(&windows::core::Error::from_thread()));
    }
    Ok(Arc::new(SessionHandle(handle)))
}

/// TLS 1.2 and 1.3 only, whatever the defaults of this Windows allow.
fn require_modern_tls(handle: &Handle) -> Result<(), HttpError> {
    let tls12 = wh::WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
    let both = tls12 | wh::WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3;
    handle
        .set_u32(wh::WINHTTP_OPTION_SECURE_PROTOCOLS, both)
        .or_else(|_| handle.set_u32(wh::WINHTTP_OPTION_SECURE_PROTOCOLS, tls12))
}
