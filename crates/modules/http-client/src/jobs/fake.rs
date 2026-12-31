//! A transport that answers from a script and records what it was asked for.

use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tt_win::http::{
    BodyPart, Cancel, Certificates, Head, HttpError, HttpErrorKind, HttpVersion, Phase, Request,
    Timing,
};

use super::transport::{Incoming, Transport};

/// One scripted answer.
#[derive(Clone)]
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
    /// Instead of a response.
    pub(crate) error: Option<HttpError>,
    /// The body does not end: after it, `chunk` waits for the cancel.
    pub(crate) stays_open: bool,
    /// The reason phrase; the usual one for `None`.
    pub(crate) reason: Option<String>,
}

impl Answer {
    pub(crate) fn ok(status: u16, headers: &[(&str, &str)], body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers: headers
                .iter()
                .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
                .collect(),
            body: body.into(),
            error: None,
            stays_open: false,
            reason: None,
        }
    }

    pub(crate) fn failing(kind: HttpErrorKind) -> Self {
        let mut answer = Self::ok(0, &[], Vec::new());
        answer.error = Some(kind.into());
        answer
    }
}

/// What was asked for.
#[allow(dead_code, reason = "a test reads what it needs")]
pub(crate) struct Asked {
    pub(crate) method: String,
    pub(crate) url: String,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
    pub(crate) certificates: Certificates,
    pub(crate) timeout: Duration,
    pub(crate) client_certificate: Option<String>,
}

#[derive(Default)]
pub(crate) struct Script {
    pub(crate) answers: Mutex<VecDeque<Answer>>,
    pub(crate) asked: Mutex<Vec<Asked>>,
}

impl Script {
    pub(crate) fn new(answers: impl IntoIterator<Item = Answer>) -> Arc<Self> {
        let script = Self::default();
        script.answers.lock().expect("answers").extend(answers);
        Arc::new(script)
    }

    pub(crate) fn push(&self, answer: Answer) {
        self.answers.lock().expect("answers").push_back(answer);
    }
}

struct Scripted {
    head: Head,
    body: Vec<u8>,
    at: usize,
    stays_open: Option<Cancel>,
}

impl Incoming for Scripted {
    fn wait_without_limit(&mut self) {}

    fn head(&self) -> &Head {
        &self.head
    }

    fn chunk(&mut self) -> Result<Option<&[u8]>, HttpError> {
        if self.at >= self.body.len() {
            if let Some(cancel) = &self.stays_open {
                while !cancel.is_cancelled() {
                    std::thread::sleep(Duration::from_millis(2));
                }
                return Err(HttpErrorKind::Cancelled.into());
            }
            return Ok(None);
        }
        let from = self.at;
        self.at = (from + 64 * 1024).min(self.body.len());
        Ok(Some(&self.body[from..self.at]))
    }

    fn received(&self) -> u64 {
        self.at as u64
    }
}

/// From the start, as the real transport reads by offset.
fn read_all(file: &std::fs::File) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut file = file.try_clone().expect("a handle");
    file.seek(SeekFrom::Start(0)).expect("seek");
    file.read_to_end(&mut bytes).expect("read");
    bytes
}

impl Transport for Script {
    fn send(
        &self,
        request: &Request,
        cancel: &Cancel,
        phase: &mut dyn FnMut(Phase),
    ) -> Result<Box<dyn Incoming>, HttpError> {
        phase(Phase::Waiting);
        let scheme = if request.https { "https" } else { "http" };
        self.asked.lock().expect("asked").push(Asked {
            method: request.method.clone(),
            url: format!(
                "{scheme}://{}:{}{}",
                request.host, request.port, request.target
            ),
            headers: request.headers.clone(),
            body: request
                .body
                .iter()
                .flat_map(|part| match part {
                    BodyPart::Bytes(bytes) => bytes.clone(),
                    BodyPart::File(file) => read_all(file),
                })
                .collect(),
            certificates: request.certificates,
            timeout: request.timeout,
            client_certificate: request.client_certificate.clone(),
        });
        if cancel.is_cancelled() {
            return Err(HttpErrorKind::Cancelled.into());
        }
        let answer = self
            .answers
            .lock()
            .expect("answers")
            .pop_front()
            .ok_or(HttpError::from(HttpErrorKind::CannotConnect))?;
        if let Some(error) = answer.error {
            return Err(error);
        }
        Ok(Box::new(Scripted {
            head: Head {
                status: answer.status,
                reason: answer
                    .reason
                    .unwrap_or_else(|| reason(answer.status).to_owned())
                    .into(),
                version: HttpVersion::Http11,
                headers: answer
                    .headers
                    .iter()
                    .map(|(n, v)| (n.clone().into_bytes(), v.clone().into_bytes()))
                    .collect(),
                reused: false,
                timing: Timing {
                    lookup: Some(Duration::from_millis(3)),
                    connect: Some(Duration::from_millis(12)),
                    tls: None,
                    waiting: Duration::from_millis(60),
                    until_headers: Duration::from_millis(75),
                },
                server: None,
                tls: None,
            },
            body: answer.body,
            at: 0,
            stays_open: answer.stays_open.then(|| cancel.clone()),
        }))
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        301 => "Moved Permanently",
        302 => "Found",
        307 => "Temporary Redirect",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "",
    }
}
