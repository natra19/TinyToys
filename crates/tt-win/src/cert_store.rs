//! Client certificates of the current user's `Personal` store.
//!
//! Only public data is read. Whether a private key belongs to a certificate is told by a
//! property of the certificate; no key is opened, read or exported, so no prompt appears.

use std::io;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::FILETIME;
use windows::Win32::Security::Cryptography as crypt;
use windows::core::w;

/// One certificate, for choosing.
#[derive(Clone, PartialEq, Eq)]
pub struct ClientCertificate {
    /// The SHA-1 thumbprint Windows shows, 40 hexadecimal digits in lower case. It names the
    /// certificate for [`crate::http::Request::client_certificate`].
    pub thumbprint: String,
    pub subject: String,
    pub issuer: String,
    pub not_after: SystemTime,
    pub has_private_key: bool,
}

/// Names tell who the user is: `Debug` shows none of them.
impl std::fmt::Debug for ClientCertificate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ClientCertificate(..)")
    }
}

/// Every certificate of the store, also expired ones and those without a key.
pub fn list() -> io::Result<Vec<ClientCertificate>> {
    Ok(Store::personal()?.certificates())
}

struct Store(crypt::HCERTSTORE);

impl Store {
    fn personal() -> io::Result<Self> {
        let flags = crypt::CERT_OPEN_STORE_FLAGS(crypt::CERT_SYSTEM_STORE_CURRENT_USER)
            | crypt::CERT_STORE_OPEN_EXISTING_FLAG
            | crypt::CERT_STORE_READONLY_FLAG;
        // SAFETY: the system store provider takes the store name as a wide string.
        unsafe {
            crypt::CertOpenStore(
                crypt::CERT_STORE_PROV_SYSTEM_W,
                crypt::CERT_QUERY_ENCODING_TYPE(0),
                None,
                flags,
                Some(w!("MY").as_ptr().cast()),
            )
        }
        .map(Self)
        .map_err(io::Error::other)
    }

    fn certificates(&self) -> Vec<ClientCertificate> {
        let mut found = Vec::new();
        let mut previous: *const crypt::CERT_CONTEXT = std::ptr::null();
        loop {
            // SAFETY: an open store, and the context the last call returned, which this call
            // frees.
            let next = unsafe {
                crypt::CertEnumCertificatesInStore(
                    self.0,
                    (!previous.is_null()).then_some(previous),
                )
            };
            if next.is_null() {
                return found;
            }
            // SAFETY: a live context until the next call.
            found.extend(unsafe { describe(next) });
            previous = next;
        }
    }

    fn find(&self, sha1: &[u8; 20]) -> Option<Context> {
        let blob = crypt::CRYPT_INTEGER_BLOB {
            cbData: sha1.len() as u32,
            pbData: sha1.as_ptr().cast_mut(),
        };
        // SAFETY: an open store; the blob and its bytes live through the call, which only
        // reads them.
        let context = unsafe {
            crypt::CertFindCertificateInStore(
                self.0,
                crypt::X509_ASN_ENCODING | crypt::PKCS_7_ASN_ENCODING,
                0,
                crypt::CERT_FIND_HASH,
                Some((&raw const blob).cast()),
                None,
            )
        };
        (!context.is_null()).then_some(Context(context))
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        // SAFETY: opened by us and closed only here. Contexts still held keep what they need.
        let _ = unsafe { crypt::CertCloseStore(Some(self.0), 0) };
    }
}

/// A certificate context, freed on drop.
pub(crate) struct Context(*const crypt::CERT_CONTEXT);

impl Context {
    pub(crate) fn as_ptr(&self) -> *const crypt::CERT_CONTEXT {
        self.0
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: a reference we own.
        let _ = unsafe { crypt::CertFreeCertificateContext(Some(self.0)) };
    }
}

/// The certificate of the personal store with this thumbprint.
pub(crate) fn find(thumbprint: &str) -> Option<Context> {
    Store::personal().ok()?.find(&sha1(thumbprint)?)
}

fn sha1(thumbprint: &str) -> Option<[u8; 20]> {
    if thumbprint.len() != 40 || !thumbprint.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; 20];
    for (at, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&thumbprint[at * 2..at * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// # Safety
///
/// `context` is a live certificate context.
unsafe fn describe(context: *const crypt::CERT_CONTEXT) -> Option<ClientCertificate> {
    // SAFETY: the caller vouches for the context; its info lives as long as it does.
    let info = unsafe { (*context).pCertInfo.as_ref() }?;
    let mut hash = [0u8; 20];
    let mut len = hash.len() as u32;
    // SAFETY: a live context and a buffer of the passed length.
    unsafe {
        crypt::CertGetCertificateContextProperty(
            context,
            crypt::CERT_HASH_PROP_ID,
            Some(hash.as_mut_ptr().cast()),
            &mut len,
        )
    }
    .ok()?;
    let mut key_info = 0;
    // SAFETY: a live context; without a buffer only the size of the property is asked, which
    // touches no key.
    let has_private_key = unsafe {
        crypt::CertGetCertificateContextProperty(
            context,
            crypt::CERT_KEY_PROV_INFO_PROP_ID,
            None,
            &mut key_info,
        )
    }
    .is_ok();
    // SAFETY: as vouched.
    let (subject, issuer) = unsafe {
        (
            name(context, 0),
            name(context, crypt::CERT_NAME_ISSUER_FLAG),
        )
    };
    Some(ClientCertificate {
        thumbprint: hash.iter().map(|byte| format!("{byte:02x}")).collect(),
        subject,
        issuer,
        not_after: system_time(info.NotAfter),
        has_private_key,
    })
}

/// The name Windows shows for the subject, or with `CERT_NAME_ISSUER_FLAG` for the issuer.
///
/// # Safety
///
/// `context` is a live certificate context.
pub(crate) unsafe fn name(context: *const crypt::CERT_CONTEXT, flags: u32) -> String {
    let mut text = [0u16; 512];
    // SAFETY: a live context; the length of the buffer is passed with it.
    let written = unsafe {
        crypt::CertGetNameStringW(
            context,
            crypt::CERT_NAME_SIMPLE_DISPLAY_TYPE,
            flags,
            None,
            Some(&mut text),
        )
    };
    // The count includes the NUL.
    String::from_utf16_lossy(&text[..(written as usize).saturating_sub(1).min(text.len())])
}

pub(crate) fn system_time(time: FILETIME) -> SystemTime {
    /// Seconds from 1601 to 1970.
    const EPOCH_GAP: u64 = 11_644_473_600;
    let ticks = u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    let since_1601 =
        Duration::from_nanos((ticks % 10_000_000) * 100) + Duration::from_secs(ticks / 10_000_000);
    let gap = Duration::from_secs(EPOCH_GAP);
    match since_1601.checked_sub(gap) {
        Some(after) => UNIX_EPOCH + after,
        None => UNIX_EPOCH - (gap - since_1601),
    }
}

#[cfg(test)]
mod tests;
