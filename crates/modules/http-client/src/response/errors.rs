//! The error states, with the texts of the spec.

use tt_win::http::{Certificate, CertificateProblems, HttpError, HttpErrorKind};

/// Why there is no response.
#[derive(Debug)]
pub(crate) enum Failure {
    Http(HttpError),
    /// More than 10 redirects.
    Redirects,
    TooLarge,
    /// The temporary file could not be written.
    Store,
    /// Windows gave no random bytes for a sign-in that needs them.
    NoRandom,
    /// A panic or an unexpected state in the worker.
    Crashed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    EditUrl,
    SendAgain,
    ChangeTimeout,
    ViewCertificate,
    TurnOffCheck,
    ChooseProxy,
    ChooseCertificate,
}

impl Action {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::EditUrl => "Edit URL",
            Self::SendAgain => "Send again",
            Self::ChangeTimeout => "Change timeout",
            Self::ViewCertificate => "View certificate",
            Self::TurnOffCheck => "Turn off checking for this request",
            Self::ChooseProxy => "Open settings",
            Self::ChooseCertificate => "Choose certificate",
        }
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::EditUrl => "http-edit-url",
            Self::SendAgain => "http-send-again",
            Self::ChangeTimeout => "http-change-timeout",
            Self::ViewCertificate => "http-view-certificate",
            Self::TurnOffCheck => "http-turn-off-check",
            Self::ChooseProxy => "http-open-settings",
            Self::ChooseCertificate => "http-choose-certificate",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ErrorView {
    pub(crate) title: String,
    pub(crate) sentence: String,
    /// The first one is the primary.
    pub(crate) actions: Vec<Action>,
    pub(crate) code: Option<u32>,
    pub(crate) certificate: Option<Vec<String>>,
}

fn certificate_reason(problems: CertificateProblems) -> &'static str {
    if problems.revoked() {
        "revoked"
    } else if problems.untrusted() {
        "not from a trusted authority"
    } else if problems.wrong_host() {
        "for a different host"
    } else if problems.expired() {
        "expired or is not yet valid"
    } else if problems.wrong_usage() {
        "not for servers"
    } else {
        "invalid"
    }
}

fn certificate_lines(certificate: &Certificate) -> Vec<String> {
    let thumbprint: String = certificate
        .sha256
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    vec![
        format!("Subject: {}", certificate.subject),
        format!("Issuer: {}", certificate.issuer),
        format!(
            "Valid from {} to {}",
            date_text(&certificate.not_before),
            date_text(&certificate.not_after)
        ),
        format!("SHA-256: {thumbprint}"),
    ]
}

pub(crate) fn date_text(time: &std::time::SystemTime) -> String {
    jiff::Timestamp::try_from(*time).map_or_else(
        |_| "an unknown date".to_owned(),
        |at| at.strftime("%Y-%m-%d").to_string(),
    )
}

/// `timeout` is the one of the request, in seconds.
pub(crate) fn describe(failure: &Failure, timeout: u64) -> ErrorView {
    use Action::*;
    let view = |title: &str, sentence: &str, actions: &[Action]| ErrorView {
        title: title.to_owned(),
        sentence: sentence.to_owned(),
        actions: actions.to_vec(),
        code: None,
        certificate: None,
    };
    let error = match failure {
        Failure::Http(error) => error,
        Failure::Redirects => return view("No response", "More than 10 redirects.", &[SendAgain]),
        Failure::TooLarge => return view("Response too large to show", "It is over 256 MB.", &[]),
        Failure::Store => {
            return view(
                "No response",
                "Couldn't store the response. Check the free disk space.",
                &[SendAgain],
            );
        }
        Failure::NoRandom => {
            return view(
                "No response",
                "Windows gave no random bytes, so the sign-in was not answered.",
                &[SendAgain],
            );
        }
        Failure::Crashed => {
            return view(
                "No response",
                "Something went wrong while sending.",
                &[SendAgain],
            );
        }
    };
    let mut out = match &error.kind {
        HttpErrorKind::NameNotResolved => view(
            "Name not found",
            "Host name not found.",
            &[EditUrl, SendAgain],
        ),
        HttpErrorKind::CannotConnect => view(
            "Couldn't connect",
            "Could not connect to the server.",
            &[SendAgain],
        ),
        HttpErrorKind::ConnectionLost => view(
            "Connection lost",
            "The connection was closed unexpectedly.",
            &[SendAgain],
        ),
        HttpErrorKind::TimedOut => view(
            "Timed out",
            &format!(
                "Timed out after {timeout} s. The server may still have received the request."
            ),
            &[SendAgain, ChangeTimeout],
        ),
        HttpErrorKind::Certificate {
            problems,
            certificate,
        } => {
            let mut out = view(
                "Certificate not trusted",
                &format!(
                    "The certificate is {}. Nothing was sent. For a company or test authority, \
                     add its certificate to Windows instead.",
                    certificate_reason(*problems)
                ),
                &[TurnOffCheck],
            );
            if let Some(certificate) = certificate {
                out.actions.insert(0, ViewCertificate);
                out.certificate = Some(certificate_lines(certificate));
            }
            out
        }
        HttpErrorKind::Handshake => view(
            "Certificate not trusted",
            "The secure connection failed (TLS handshake).",
            &[SendAgain],
        ),
        HttpErrorKind::ClientCertificateNeeded => view(
            "No response",
            "The server asks for a client certificate.",
            &[ChooseCertificate],
        ),
        HttpErrorKind::ClientCertificateKey => view(
            "No response",
            "The client certificate's private key cannot be used.",
            &[ChooseCertificate],
        ),
        HttpErrorKind::InvalidUrl => view(
            "No response",
            "This is not a valid http or https URL.",
            &[EditUrl],
        ),
        HttpErrorKind::InvalidResponse => view(
            "No response",
            "The server sent an invalid response.",
            &[SendAgain],
        ),
        HttpErrorKind::InvalidProxy => view(
            "No response",
            "This is not a valid proxy address.",
            &[ChooseProxy],
        ),
        HttpErrorKind::ProxyScript => view(
            "No response",
            "The proxy auto-configuration script could not be used.",
            &[SendAgain],
        ),
        HttpErrorKind::HeadersTooLarge => view(
            "No response",
            "The server sent too many or too large headers.",
            &[SendAgain],
        ),
        HttpErrorKind::InvalidMethod => {
            view("No response", "The method is not a valid token.", &[])
        }
        HttpErrorKind::BodyTooLarge => view("No response", "That file is larger than 2 GB.", &[]),
        _ => {
            let sentence = error.code.map_or_else(
                || "The request failed.".to_owned(),
                |code| format!("The request failed (error {code})."),
            );
            view("No response", &sentence, &[SendAgain])
        }
    };
    out.code = error.code;
    out
}
