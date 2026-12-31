//! Send, Cancel, what comes back from the request's thread, and history.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use tt_http::assemble::Wire;
use tt_win::http::{Cancel, HttpErrorKind};

use super::Inner;
use super::asking::{Ask, Outgoing, Question, listed};
use super::desktop::{Reply, TimerKind};
use super::state::{Dialog, Response, View, Waiting};
use super::trusting::{RedirectQuestion, carried};
use crate::jobs::exchange::{self, Progress};
use crate::jobs::stream::Watch;
use crate::jobs::{MAX_RUNNING, TOO_MANY_RUNNING};
use crate::request::prepare::{Refusal, prepare};
use crate::response::Outcome;
use crate::response::errors::{Failure, describe};
use crate::trust::local::Flight;
use crate::trust::{self, text};

/// What a finished request was, beside its result.
struct Finished {
    request: tt_http::model::Request,
    holder: (tt_http::store::trust::CollectionKey, String),
    flight: Flight,
    timeout: u64,
    elapsed: Duration,
}

/// How often the elapsed time is redrawn while a request runs.
const ELAPSED_EVERY: Duration = Duration::from_millis(200);

impl Inner {
    /// `Stop` of an event stream: what arrived is kept.
    pub(crate) fn stop_stream(&self) -> bool {
        let state = self.state.borrow();
        if let Response::Waiting(waiting) = &state.current().response {
            waiting.watch.stop.store(true, Ordering::Relaxed);
            waiting.cancel.cancel();
        }
        true
    }

    pub(crate) fn send_or_cancel(&self) -> bool {
        if self.state.borrow().current().running() {
            self.cancel()
        } else {
            self.send(false)
        }
    }

    pub(crate) fn cancel(&self) -> bool {
        let key = self.state.borrow().current().key;
        self.cancel_tab(key);
        let mut state = self.state.borrow_mut();
        let tab = state.tab();
        if let Response::Waiting(waiting) = &tab.response {
            waiting.cancel.cancel();
            if let Some(trace) = &tab.trace {
                trace.fail("", true);
            }
            tab.response = Response::Cancelled;
            tab.serial += 1;
        }
        true
    }

    /// `as_written`: send although variables have no value.
    pub(crate) fn send(&self, as_written: bool) -> bool {
        self.send_from(as_written, None)
    }

    /// The Send goes on after its token was renewed; it is not renewed twice.
    pub(crate) fn send_refreshed(&self, as_written: bool) {
        self.send_from(as_written, Some(true));
    }

    fn send_from(&self, as_written: bool, refreshed: Option<bool>) -> bool {
        let scope = self.scope();
        let outgoing = {
            let mut state = self.state.borrow_mut();
            state.history.open = false;
            state.env_open = false;
            state.settings_open = false;
            let running = state.running();
            // one question or form at a time: a held key cannot start a second send
            let busy = !matches!(state.dialog, Dialog::None);
            let tab = state.tab();
            if busy || tab.running() || tab.draft.request.url.trim().is_empty() {
                return true;
            }
            if running >= MAX_RUNNING {
                tab.say(TOO_MANY_RUNNING, true);
                return true;
            }
            let stored = self.stored.borrow().clone();
            match prepare(&tab.draft, &stored, &scope, as_written) {
                Ok(mut prepared) => {
                    trust::stamp(&self.local.lock(), &mut prepared.secrets);
                    let key = tab.key;
                    let request = tab.draft.request.clone();
                    // `sign_oauth` reads the state too
                    drop(state);
                    match self.sign_oauth(
                        key,
                        &mut prepared,
                        &request,
                        &scope,
                        refreshed,
                        as_written,
                    ) {
                        // a token is renewed only after the files and the size passed
                        Ok(refresh) => Some(Outgoing {
                            tab: key,
                            request,
                            prepared: Box::new(prepared),
                            refresh,
                        }),
                        Err(reason) => {
                            if let Some(tab) = self.state.borrow_mut().by_key(key) {
                                tab.say(reason, true);
                            }
                            None
                        }
                    }
                }
                Err(Refusal::Message(reason)) => {
                    tab.say(reason, true);
                    return true;
                }
                Err(Refusal::Missing(names)) => {
                    let line = format!(
                        "{} {}",
                        text::name(&tab.draft.request.method),
                        text::shown(&tab.draft.request.url, 160)
                    );
                    let name = names.first().cloned().unwrap_or_default();
                    state.dialog = Dialog::Question(Question {
                        title: "Send with a missing value?".to_owned(),
                        rows: vec![
                            (
                                "No value for",
                                listed(names.iter().map(|n| format!("{{{{{}}}}}", text::name(n)))),
                            ),
                            ("Request", line),
                        ],
                        text: String::new(),
                        buttons: vec![
                            ("send", "Send as written"),
                            ("define", "Define"),
                            ("cancel", "Cancel"),
                        ],
                        ask: Ask::Missing { name },
                    });
                    return true;
                }
            }
        };
        if let Some(outgoing) = outgoing {
            self.gate(outgoing);
        }
        true
    }

    /// Only after `gate` and `check_trust`.
    pub(crate) fn start(&self, outgoing: Outgoing) {
        let Outgoing {
            tab: key,
            request,
            mut prepared,
            refresh: _,
        } = outgoing;
        self.bind_picks(key, &prepared);
        let job = self.number();
        let cancel = Cancel::new();
        let watch = Watch::default();
        let holder = prepared.holder.clone();
        let using = self.sent_using();
        if let Some(tab) = self.state.borrow_mut().by_key(key) {
            tab.sent_using = using;
        }
        let flight = self.local.lock().follow(&holder.0, &holder.1);
        prepared.jar = prepared.jar.map(|jar| jar.following(flight.clone()));
        let jar = prepared.jar.clone();
        let trace;
        {
            let mut state = self.state.borrow_mut();
            state.pane = 1;
            let Some(tab) = state.by_key(key) else { return };
            if tab.running() {
                return;
            }
            if tab.message.starts_with("Certificate checking is off") {
                tab.message.clear();
            }
            tab.draft.preview = false;
            trace = tab.renewal.take().unwrap_or_default();
            tab.trace = Some(trace.clone());
            tab.response = Response::Waiting(Waiting {
                job,
                cancel: cancel.clone(),
                phase: None,
                received: 0,
                since: Instant::now(),
                host: prepared.wire.url.authority().masked(),
                watch: watch.clone(),
            });
            tab.serial += 1;
        }
        let transport = self.services.desktop.transport();
        let report = self.services.desktop.reporter();
        let settings = exchange::Settings {
            tmp: self.store.tmp_dir(),
            limit: tt_http::decode::MAX_DECODED,
            watch,
            trace,
        };
        let shared = self.local.clone();
        self.services.desktop.request(Box::new(move || {
            let started = Instant::now();
            let tell = report.clone();
            let progress = move |progress: Progress| {
                tell(Reply::Window(Box::new(move |window| {
                    window.progress(key, job, progress);
                })));
            };
            let ask = report.clone();
            let approve = |next: &Wire| {
                // only what the next request still holds: dropped headers took theirs along
                let bearer = prepared.bearer.as_deref();
                let refs = carried(&prepared.secrets, next, bearer);
                let files: Vec<std::path::PathBuf> = if exchange::sends_file(&next.body) {
                    prepared.files.iter().map(|r| r.path.clone()).collect()
                } else {
                    Vec::new()
                };
                // nothing here that the user could allow
                if refs.is_empty() && files.is_empty() {
                    return false;
                }
                let origin = next.url.origin();
                if files.is_empty() && trust::allowed_on(&shared.lock(), &refs, &origin) {
                    return true;
                }
                let (answer, answered) = mpsc::channel();
                let question = RedirectQuestion {
                    tab: key,
                    job,
                    refs,
                    origin,
                    host: next.url.authority().masked(),
                    files,
                    answer,
                };
                ask(Reply::Window(Box::new(move |window| {
                    window.ask_redirect(question);
                })));
                // a closed window or a dropped question is a no
                answered.recv().unwrap_or(false)
            };
            let timeout = prepared.timeout.as_secs();
            let result = catch_unwind(AssertUnwindSafe(|| {
                exchange::run(
                    &*transport,
                    &prepared,
                    &settings,
                    &cancel,
                    &progress,
                    &approve,
                )
            }))
            .unwrap_or(Err(Failure::Crashed));
            let elapsed = started.elapsed();
            report(Reply::Window(Box::new(move |window| {
                if jar.is_some_and(|jar| jar.take_changed()) {
                    window.save_cookies();
                }
                let finished = Finished {
                    request,
                    holder,
                    flight,
                    timeout,
                    elapsed,
                };
                window.finished(key, job, finished, result);
            })));
        }));
        self.tick();
        self.save_tabs();
    }

    /// Redraws the elapsed time for as long as something runs.
    fn tick(&self) {
        let me = self.me.clone();
        self.services.desktop.arm(
            TimerKind::Elapsed,
            ELAPSED_EVERY,
            Box::new(move || {
                Self::run(&me, |window| {
                    window.sync();
                    if window.state.borrow().running() > 0 {
                        window.tick();
                    }
                });
            }),
        );
    }

    fn progress(&self, key: u64, job: u64, progress: Progress) {
        {
            let mut state = self.state.borrow_mut();
            let Some(tab) = state.by_key(key) else { return };
            let Response::Waiting(waiting) = &mut tab.response else {
                return;
            };
            if waiting.job != job {
                return;
            }
            match progress {
                Progress::Phase(phase) => waiting.phase = Some(phase),
                Progress::Downloaded(bytes) => waiting.received = bytes,
            }
        }
        self.sync();
    }

    fn finished(&self, key: u64, job: u64, sent: Finished, result: Result<Outcome, Failure>) {
        let Finished {
            request,
            holder,
            flight,
            timeout,
            elapsed,
        } = sent;
        let (status, size, body) = match &result {
            Ok(outcome) => (
                Some(outcome.status),
                outcome.body.len(),
                Some(&outcome.body),
            ),
            // nothing is kept of a cancelled send
            Err(Failure::Http(e)) if e.kind == HttpErrorKind::Cancelled => return,
            Err(_) => (None, 0, None),
        };
        let kept = {
            let mut state = self.state.borrow_mut();
            let Some(tab) = state.by_key(key) else { return };
            if !matches!(&tab.response, Response::Waiting(w) if w.job == job) {
                return;
            }
            let stored = self.stored.borrow();
            let kept = stored.history_bodies && size <= 1024 * 1024;
            let body = body.filter(|_| kept).and_then(|b| b.read(1024 * 1024).ok());
            stored
                .history
                .then(|| (body, usize::from(stored.history_entries)))
        };
        let request_captures = request.captures.clone();
        if let Some((body, max)) = kept {
            self.record(request, status, size, elapsed, body, max);
        }
        let names: Vec<String> = request_captures
            .iter()
            .map(|row| row.variable.clone())
            .collect();
        // before the state is borrowed: storing what was captured saves
        let result = result.map(|mut outcome| {
            let captured = std::mem::take(&mut outcome.captured);
            outcome
                .notes
                .extend(self.apply_captures(&holder, Some(&flight), &names, captured));
            outcome
        });
        {
            let mut state = self.state.borrow_mut();
            let Some(tab) = state.by_key(key) else { return };
            tab.holder = flight
                .environment()
                .map(|environment| (holder.0, environment));
            tab.response = match result {
                Ok(outcome) => {
                    // an image opens as a picture
                    if crate::response::show::picture_kind(&outcome).is_some() {
                        tab.view = View::Preview;
                    } else if tab.view == View::Preview {
                        tab.view = View::Pretty;
                    }
                    Response::Done(Arc::new(outcome))
                }
                Err(failure) => Response::Failed(Arc::new(describe(&failure, timeout))),
            };
            tab.serial += 1;
        }
        self.sync();
    }
}
