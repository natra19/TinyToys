//! Why an exchange failed. No variant and no message carries content of the request or the
//! response; the Windows code is kept for "Windows error N".

use std::fmt;

use windows::Win32::Networking::WinHttp as wh;

use super::info::Certificate;

/// What Windows found wrong with the server certificate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CertificateProblems(u32);

impl CertificateProblems {
    pub(super) fn new(flags: u32) -> Self {
        // The channel error is not a property of the certificate.
        Self(flags & !wh::WINHTTP_CALLBACK_STATUS_FLAG_SECURITY_CHANNEL_ERROR)
    }

    pub fn untrusted(self) -> bool {
        self.0 & wh::WINHTTP_CALLBACK_STATUS_FLAG_INVALID_CA != 0
    }

    pub fn wrong_host(self) -> bool {
        self.0 & wh::WINHTTP_CALLBACK_STATUS_FLAG_CERT_CN_INVALID != 0
    }

    /// Expired or not yet valid.
    pub fn expired(self) -> bool {
        self.0 & wh::WINHTTP_CALLBACK_STATUS_FLAG_CERT_DATE_INVALID != 0
    }

    pub fn revoked(self) -> bool {
        self.0 & wh::WINHTTP_CALLBACK_STATUS_FLAG_CERT_REVOKED != 0
    }

    pub fn revocation_unchecked(self) -> bool {
        self.0 & wh::WINHTTP_CALLBACK_STATUS_FLAG_CERT_REV_FAILED != 0
    }

    pub fn invalid(self) -> bool {
        self.0 & wh::WINHTTP_CALLBACK_STATUS_FLAG_INVALID_CERT != 0
    }

    pub fn wrong_usage(self) -> bool {
        self.0 & wh::WINHTTP_CALLBACK_STATUS_FLAG_CERT_WRONG_USAGE != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HttpErrorKind {
    Cancelled,
    TimedOut,
    NameNotResolved,
    CannotConnect,
    ConnectionLost,
    InvalidResponse,
    InvalidUrl,
    /// The certificate was refused; nothing was sent. The certificate is there when Windows
    /// still hands it out.
    Certificate {
        problems: CertificateProblems,
        certificate: Option<Box<Certificate>>,
    },
    /// The secure connection failed without a verdict on the certificate.
    Handshake,
    ClientCertificateNeeded,
    ClientCertificateKey,
    ProxyScript,
    /// The manual proxy address cannot be used.
    InvalidProxy,
    /// The response headers are too many or too large.
    HeadersTooLarge,
    /// `CONNECT`, or a method that is not a token.
    InvalidMethod,
    /// The header at this index of the request has a name or value that must not be sent.
    InvalidHeader(usize),
    /// Windows accepts the header at this index only once.
    HeaderTwice(usize),
    BodyTooLarge,
    /// A body file could not be read, or became shorter while it was sent.
    BodyFile,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpError {
    pub kind: HttpErrorKind,
    /// The Windows error, when one caused this.
    pub code: Option<u32>,
}

impl From<HttpErrorKind> for HttpError {
    fn from(kind: HttpErrorKind) -> Self {
        Self { kind, code: None }
    }
}

impl HttpError {
    /// `flags` are those of the secure-failure callback, 0 without one.
    pub(super) fn windows(code: u32, flags: u32) -> Self {
        use HttpErrorKind as Kind;
        let certificate = |flags: u32| Kind::Certificate {
            problems: CertificateProblems::new(flags),
            certificate: None,
        };
        let kind = match code {
            wh::ERROR_WINHTTP_OPERATION_CANCELLED => Kind::Cancelled,
            wh::ERROR_WINHTTP_TIMEOUT => Kind::TimedOut,
            wh::ERROR_WINHTTP_NAME_NOT_RESOLVED => Kind::NameNotResolved,
            wh::ERROR_WINHTTP_CANNOT_CONNECT => Kind::CannotConnect,
            wh::ERROR_WINHTTP_CONNECTION_ERROR => Kind::ConnectionLost,
            wh::ERROR_WINHTTP_INVALID_SERVER_RESPONSE => Kind::InvalidResponse,
            wh::ERROR_WINHTTP_INVALID_URL | wh::ERROR_WINHTTP_UNRECOGNIZED_SCHEME => {
                Kind::InvalidUrl
            }
            wh::ERROR_WINHTTP_SECURE_FAILURE if CertificateProblems::new(flags).is_empty() => {
                Kind::Handshake
            }
            wh::ERROR_WINHTTP_SECURE_FAILURE => certificate(flags),
            wh::ERROR_WINHTTP_SECURE_CHANNEL_ERROR => Kind::Handshake,
            wh::ERROR_WINHTTP_SECURE_CERT_DATE_INVALID => {
                certificate(flags | wh::WINHTTP_CALLBACK_STATUS_FLAG_CERT_DATE_INVALID)
            }
            wh::ERROR_WINHTTP_SECURE_CERT_CN_INVALID => {
                certificate(flags | wh::WINHTTP_CALLBACK_STATUS_FLAG_CERT_CN_INVALID)
            }
            wh::ERROR_WINHTTP_SECURE_INVALID_CA => {
                certificate(flags | wh::WINHTTP_CALLBACK_STATUS_FLAG_INVALID_CA)
            }
            wh::ERROR_WINHTTP_SECURE_CERT_REV_FAILED => {
                certificate(flags | wh::WINHTTP_CALLBACK_STATUS_FLAG_CERT_REV_FAILED)
            }
            wh::ERROR_WINHTTP_SECURE_CERT_REVOKED => {
                certificate(flags | wh::WINHTTP_CALLBACK_STATUS_FLAG_CERT_REVOKED)
            }
            wh::ERROR_WINHTTP_SECURE_INVALID_CERT => {
                certificate(flags | wh::WINHTTP_CALLBACK_STATUS_FLAG_INVALID_CERT)
            }
            wh::ERROR_WINHTTP_SECURE_CERT_WRONG_USAGE => {
                certificate(flags | wh::WINHTTP_CALLBACK_STATUS_FLAG_CERT_WRONG_USAGE)
            }
            wh::ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED => Kind::ClientCertificateNeeded,
            wh::ERROR_WINHTTP_CLIENT_CERT_NO_PRIVATE_KEY
            | wh::ERROR_WINHTTP_CLIENT_CERT_NO_ACCESS_PRIVATE_KEY => Kind::ClientCertificateKey,
            wh::ERROR_WINHTTP_AUTO_PROXY_SERVICE_ERROR
            | wh::ERROR_WINHTTP_BAD_AUTO_PROXY_SCRIPT
            | wh::ERROR_WINHTTP_UNABLE_TO_DOWNLOAD_SCRIPT => Kind::ProxyScript,
            wh::ERROR_WINHTTP_HEADER_COUNT_EXCEEDED | wh::ERROR_WINHTTP_HEADER_SIZE_OVERFLOW => {
                Kind::HeadersTooLarge
            }
            _ => Kind::Other,
        };
        Self {
            kind,
            code: Some(code),
        }
    }
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self.kind {
            HttpErrorKind::Cancelled => "cancelled",
            HttpErrorKind::TimedOut => "timed out",
            HttpErrorKind::NameNotResolved => "host name not found",
            HttpErrorKind::CannotConnect => "could not connect",
            HttpErrorKind::ConnectionLost => "connection lost",
            HttpErrorKind::InvalidResponse => "invalid response",
            HttpErrorKind::InvalidUrl => "invalid URL",
            HttpErrorKind::Certificate { .. } => "certificate not trusted",
            HttpErrorKind::Handshake => "TLS handshake failed",
            HttpErrorKind::ClientCertificateNeeded => "client certificate needed",
            HttpErrorKind::ClientCertificateKey => "client certificate key unusable",
            HttpErrorKind::ProxyScript => "proxy script unusable",
            HttpErrorKind::InvalidProxy => "invalid proxy address",
            HttpErrorKind::HeadersTooLarge => "response headers too large",
            HttpErrorKind::InvalidMethod => "invalid method",
            HttpErrorKind::InvalidHeader(_) => "invalid request header",
            HttpErrorKind::HeaderTwice(_) => "request header sent twice",
            HttpErrorKind::BodyTooLarge => "request body too large",
            HttpErrorKind::BodyFile => "could not read the body file",
            HttpErrorKind::Other => "request failed",
        };
        match self.code {
            Some(code) => write!(f, "{text} (Windows error {code})"),
            None => f.write_str(text),
        }
    }
}

impl std::error::Error for HttpError {}
