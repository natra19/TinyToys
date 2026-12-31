//! A sign-in on its way: the loopback listener and the browser, the token request on its
//! thread, what comes back, and `Cancel`.

use std::panic::{AssertUnwindSafe, catch_unwind};

use tt_http::auth::loopback::{Listener, LoopbackError, SIGN_IN_TIME};
use tt_http::auth::oauth::{Client, Flow, Tokens};
use tt_http::model::OAuthGrant;
use tt_http::store::local::{SecretName, Source};
use tt_win::http::Cancel;

use super::Inner;
use super::desktop::Reply;
use super::oauth::{Purpose, TokenTask, now, refresh_name};
use super::state::SignIn;
use crate::jobs::timeline::Trace;
use crate::jobs::token::{self, Route};
use crate::response::errors::{Failure, describe};

impl Inner {
    /// The browser, if the grant needs one, and the token request.
    pub(super) fn sign_in(&self, task: TokenTask) {
        let tab = task.tab;
        let code = matches!(task.purpose, Purpose::Get)
            && task.client.grant == OAuthGrant::AuthorizationCode;
        let browser = match code.then(|| start_listener(&task.client)).transpose() {
            Ok(browser) => browser,
            Err(message) => return self.tell(tab, message),
        };
        let job = self.number();
        let cancel = Cancel::new();
        {
            let mut state = self.state.borrow_mut();
            let Some(tab) = state.by_key(tab) else { return };
            if tab.signing.is_some() || tab.running() {
                return;
            }
            tab.signing = Some(SignIn {
                job,
                cancel: cancel.clone(),
                listener: browser.as_ref().map(|b| b.listener.canceller()),
                refresh: matches!(task.purpose, Purpose::Refresh { .. }),
            });
        }
        if let Some(browser) = &browser {
            self.services.desktop.open_url(browser.url.clone());
        }
        let transport = self.services.desktop.transport();
        let report = self.services.desktop.reporter();
        // a token renewed for a Send is its first row on the timeline
        let trace = Trace::default();
        if matches!(task.purpose, Purpose::Refresh { .. })
            && let Some(tab) = self.state.borrow_mut().by_key(tab)
        {
            tab.renewal = Some(trace.clone());
        }
        let timeout =
            std::time::Duration::from_secs(u64::from(self.stored.borrow().timeout_seconds));
        self.services.desktop.request(Box::new(move || {
            let result = catch_unwind(AssertUnwindSafe(|| {
                exchange(&*transport, &task, browser, timeout, &cancel, &trace)
            }))
            .unwrap_or_else(|_| Err(Some("Something went wrong while signing in.".to_owned())));
            report(Reply::Window(Box::new(move |window| {
                window.token_done(job, task, result);
            })));
        }));
        self.sync();
    }

    fn token_done(&self, job: u64, task: TokenTask, result: Result<Tokens, Option<String>>) {
        let current = {
            let mut state = self.state.borrow_mut();
            let current = state.current().key == task.tab;
            let Some(tab) = state.by_key(task.tab) else {
                return;
            };
            if tab.signing.as_ref().is_none_or(|s| s.job != job) {
                return;
            }
            tab.signing = None;
            tab.serial += 1;
            current
        };
        match result {
            Ok(tokens) => {
                let key = task.client.token_key();
                let origin = task.client.token_origin();
                let source = Source::Server(&origin);
                {
                    let mut local = self.local.lock();
                    let name = SecretName::Token(key.clone());
                    let record = tokens.access_record();
                    local.secrets.set(&task.holder, name, &record, true, source);
                    if let Some(refresh) = tokens.refresh_token() {
                        local.secrets.set(
                            &task.holder,
                            refresh_name(&key),
                            refresh,
                            true,
                            Source::Server(&origin),
                        );
                    }
                }
                self.save_local();
                if let Purpose::Refresh { as_written, .. } = task.purpose {
                    if current {
                        self.send_refreshed(as_written);
                    } else {
                        self.drop_renewal(task.tab, false);
                        self.tell(task.tab, "The token was renewed. Send again.".to_owned());
                    }
                }
            }
            Err(Some(message)) => {
                // the Send ends here: its timeline is the renewal's
                self.drop_renewal(task.tab, true);
                self.tell(task.tab, message);
            }
            // cancelled
            Err(None) => self.drop_renewal(task.tab, false),
        }
        self.sync();
    }

    /// The record of a token renewal that no Send takes over.
    fn drop_renewal(&self, tab: u64, shown: bool) {
        if let Some(tab) = self.state.borrow_mut().by_key(tab)
            && let Some(trace) = tab.renewal.take()
            && shown
        {
            tab.trace = Some(trace);
        }
    }

    /// `Cancel` of `Waiting for the browser…`.
    pub(crate) fn cancel_token(&self) -> bool {
        let key = self.state.borrow().current().key;
        self.stop_signing(key);
        true
    }

    pub(crate) fn stop_signing(&self, tab: u64) {
        let signing = self
            .state
            .borrow_mut()
            .by_key(tab)
            .and_then(|tab| tab.signing.take());
        if let Some(signing) = signing {
            signing.stop();
        }
        self.drop_renewal(tab, false);
    }
}

struct Browser {
    listener: Listener,
    flow: Flow,
    url: String,
}

/// The port is open before the browser is.
fn start_listener(client: &Client) -> Result<Browser, String> {
    let listener = Listener::bind(client.redirect_port).map_err(|e| e.to_string())?;
    let mut random = [0; 48];
    getrandom::fill(&mut random).map_err(|_| "Couldn't start the sign-in.".to_owned())?;
    let flow = Flow::new(random, listener.redirect_uri());
    let wire = client
        .authorization(&flow)
        .ok_or_else(|| "Couldn't start the sign-in.".to_owned())?;
    let url = wire.url.full().expose().to_owned();
    Ok(Browser {
        listener,
        flow,
        url,
    })
}

/// Blocks: the wait for the browser, then the token request. `Err(None)`: cancelled.
fn exchange(
    transport: &dyn crate::jobs::transport::Transport,
    task: &TokenTask,
    browser: Option<Browser>,
    timeout: std::time::Duration,
    cancel: &Cancel,
    trace: &Trace,
) -> Result<Tokens, Option<String>> {
    let previous = match &task.purpose {
        Purpose::Refresh { token, .. } => Some(token.as_str()),
        Purpose::Get => None,
    };
    let wire = match (browser, previous) {
        (Some(browser), _) => {
            let code = browser
                .listener
                .wait(&browser.flow.state, SIGN_IN_TIME)
                .map_err(|error| match error {
                    LoopbackError::Cancelled => None,
                    other => Some(other.to_string()),
                })?;
            task.client.code_request(&browser.flow, &code)
        }
        (None, Some(token)) => task.client.refresh_request(token),
        (None, None) => task.client.client_credentials_request(),
    }
    .map_err(|e| Some(e.to_string()))?;
    let route = Route {
        proxy: task.proxy.clone(),
        certificates: task.certificates,
        timeout,
    };
    let (status, body) =
        token::send(transport, &wire, route, cancel, trace).map_err(|failure| match &failure {
            Failure::Http(e) if e.kind == tt_win::http::HttpErrorKind::Cancelled => None,
            _ => Some(format!(
                "The token request failed: {}",
                describe(&failure, timeout.as_secs()).sentence
            )),
        })?;
    if cancel.is_cancelled() {
        return Err(None);
    }
    Tokens::parse(status, &body, now(), &wire.secrets, previous).map_err(|e| Some(e.to_string()))
}
