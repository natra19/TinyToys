//! What happened during one Send, with times, for the Timeline tab. The request's thread records
//! it as it goes, so that a failure, a timeout or a cancel leaves what got that far. It holds
//! masked URLs, the server's address and counts; never a header value or a body. Never logged.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tt_win::http::{Head, Phase, TlsVersion};

use crate::response::errors::date_text;
use crate::response::size_text;

/// A part of one exchange, in the order they happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Lookup,
    Connect,
    Tls,
    Sending,
    Waiting,
    Download,
}

impl Step {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Lookup => "Name lookup",
            Self::Connect => "Connect",
            Self::Tls => "TLS",
            Self::Sending => "Sending",
            Self::Waiting => "Waiting",
            Self::Download => "Download",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Span {
    pub(crate) step: Step,
    /// From the start of the Send.
    pub(crate) start: Duration,
    /// `None` while it runs.
    pub(crate) took: Option<Duration>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Exchange {
    /// `Token request`, `Digest, second try`.
    pub(crate) label: &'static str,
    pub(crate) method: String,
    /// Secrets masked.
    pub(crate) url: String,
    pub(crate) status: Option<u16>,
    pub(crate) reused: bool,
    pub(crate) start: Duration,
    /// `None` while it runs.
    pub(crate) end: Option<Duration>,
    pub(crate) spans: Vec<Span>,
    /// The step that did not finish.
    pub(crate) failed: Option<Step>,
    pub(crate) stopped: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Event {
    pub(crate) at: Duration,
    pub(crate) text: String,
    pub(crate) failed: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Timeline {
    pub(crate) exchanges: Vec<Exchange>,
    pub(crate) events: Vec<Event>,
}

#[derive(Default)]
struct Kept {
    began: Option<Instant>,
    timeline: Timeline,
    /// Set once the Send is over: nothing is added after it.
    closed: bool,
}

/// Shared by the request's thread and the window.
#[derive(Clone, Default)]
pub(crate) struct Trace(Arc<Mutex<Kept>>);

impl Kept {
    fn now(&mut self) -> Duration {
        self.began.get_or_insert_with(Instant::now).elapsed()
    }

    fn event(&mut self, text: impl Into<String>, failed: bool) {
        let at = self.now();
        self.timeline.events.push(Event {
            at,
            text: text.into(),
            failed,
        });
    }

    fn current(&mut self) -> Option<&mut Exchange> {
        self.timeline.exchanges.last_mut()
    }

    fn end_span(&mut self, now: Duration) {
        if let Some(span) = self.current().and_then(|x| x.spans.last_mut())
            && span.took.is_none()
        {
            span.took = Some(now.saturating_sub(span.start));
        }
    }

    fn start_span(&mut self, step: Step) {
        let now = self.now();
        self.end_span(now);
        if let Some(exchange) = self.current() {
            exchange.spans.push(Span {
                step,
                start: now,
                took: None,
            });
        }
    }
}

impl Trace {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn open(&self) -> Option<MutexGuard<'_, Kept>> {
        Some(self.kept()).filter(|kept| !kept.closed)
    }

    pub(crate) fn snapshot(&self) -> Timeline {
        let mut kept = self.kept();
        let now = kept.now();
        let closed = kept.closed;
        let mut timeline = kept.timeline.clone();
        // what still runs is shown as far as it got
        if let Some(exchange) = timeline.exchanges.last_mut()
            && !closed
        {
            for span in exchange.spans.iter_mut().filter(|s| s.took.is_none()) {
                span.took = Some(now.saturating_sub(span.start));
            }
        }
        timeline
    }

    /// An exchange starts: the first, a redirect, a second try or a token request.
    pub(crate) fn begin(&self, label: &'static str, method: &str, url: String) {
        let Some(mut kept) = self.open() else { return };
        let now = kept.now();
        kept.timeline.exchanges.push(Exchange {
            label,
            method: method.to_owned(),
            url,
            start: now,
            ..Exchange::default()
        });
    }

    pub(crate) fn phase(&self, phase: Phase, headers: usize) {
        let Some(mut kept) = self.open() else { return };
        let step = match phase {
            Phase::Resolving => Step::Lookup,
            Phase::Connecting => Step::Connect,
            Phase::Securing => Step::Tls,
            Phase::Sending => Step::Sending,
            Phase::Waiting => Step::Waiting,
        };
        kept.start_span(step);
        if phase == Phase::Sending {
            kept.event(format!("Sending the request, {headers} headers"), false);
        }
    }

    /// The response headers are there. Windows' own times replace the ones seen from here.
    pub(crate) fn head(&self, head: &Head) {
        let Some(mut kept) = self.open() else { return };
        if let Some(server) = head.server
            && !head.reused
        {
            // told when the connection was made, not when the answer named it
            let at = kept.current().and_then(|x| {
                let connected = x.spans.iter().find(|s| s.step == Step::Connect)?;
                Some(connected.start + connected.took.unwrap_or_default())
            });
            let at = at.unwrap_or_else(|| kept.now());
            kept.timeline.events.push(Event {
                at,
                text: format!("Connected to {server}"),
                failed: false,
            });
        }
        if let Some(tls) = head.tls.as_ref().filter(|_| !head.reused) {
            let version = match tls.version {
                Some(TlsVersion::Tls12) => "TLS 1.2",
                Some(TlsVersion::Tls13) => "TLS 1.3",
                None => "TLS",
            };
            let until = tls.certificate.as_ref().map_or_else(String::new, |c| {
                format!(", certificate valid until {}", date_text(&c.not_after))
            });
            kept.event(format!("{version}{until}"), false);
        }
        if head.reused {
            kept.event("Connection reused", false);
        }
        let timing = head.timing;
        if let Some(exchange) = kept.current() {
            exchange.status = Some(head.status);
            exchange.reused = head.reused;
            for span in &mut exchange.spans {
                let exact = match span.step {
                    Step::Lookup => timing.lookup,
                    Step::Connect => timing.connect,
                    Step::Tls => timing.tls,
                    _ => None,
                };
                if let Some(exact) = exact {
                    span.took = Some(exact);
                }
            }
        }
        kept.event(format!("First byte: {}", head.status), false);
        kept.start_span(Step::Download);
    }

    pub(crate) fn note(&self, text: impl Into<String>) {
        if let Some(mut kept) = self.open() {
            kept.event(text, false);
        }
    }

    pub(crate) fn cookies(&self, count: usize) {
        match count {
            0 => {}
            1 => self.note("1 cookie stored"),
            n => self.note(format!("{n} cookies stored")),
        }
    }

    /// The body of the exchange is read: `received` bytes as sent, `decoded` after decoding.
    pub(crate) fn body(&self, received: u64, decoded: u64) {
        let text = if received == decoded {
            format!("Received {}", size_text(decoded))
        } else {
            format!(
                "Received {}, {} decoded",
                size_text(received),
                size_text(decoded)
            )
        };
        self.note(text);
    }

    /// The exchange is complete; another may follow.
    pub(crate) fn end_exchange(&self) {
        let Some(mut kept) = self.open() else { return };
        let now = kept.now();
        kept.end_span(now);
        if let Some(exchange) = kept.current() {
            exchange.end = Some(now);
        }
    }

    pub(crate) fn finish(&self) {
        self.end_exchange();
        if let Some(mut kept) = self.open() {
            kept.event("Finished", false);
            kept.closed = true;
        }
    }

    /// The Send ends here: `why` is a sentence of the app, `stopped` for a cancel.
    pub(crate) fn fail(&self, why: &str, stopped: bool) {
        let Some(mut kept) = self.open() else { return };
        let now = kept.now();
        let step = kept.current().and_then(|exchange| {
            let step = exchange
                .spans
                .last()
                .filter(|_| exchange.end.is_none())
                .map(|span| span.step);
            exchange.failed = step;
            exchange.stopped = stopped;
            step
        });
        kept.end_span(now);
        if let Some(exchange) = kept.current() {
            exchange.end.get_or_insert(now);
        }
        let during = step.map_or_else(String::new, |step| match step {
            Step::Tls => " during TLS".to_owned(),
            step => format!(" during {}", step.name().to_ascii_lowercase()),
        });
        let text = if stopped {
            format!("Cancelled{during}")
        } else {
            format!("Failed{during}: {why}")
        };
        kept.event(text, !stopped);
        kept.closed = true;
    }
}

#[cfg(test)]
mod tests;
