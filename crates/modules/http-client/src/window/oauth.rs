//! OAuth 2 in the window: `Get token`, the refresh that is part of a Send, and the questions
//! both ask before a secret leaves. The token requests run on a request thread.

use std::collections::VecDeque;

use tt_http::assemble::{DeferredAuth, Origin, Wire, effective_auth};
use tt_http::auth::oauth::{self, Client, Flow, Next, TokenStatus, Tokens};
use tt_http::model::{Auth, Folder, OAuth2, OAuthGrant, Request};
use tt_http::store::local::SecretName;
use tt_http::store::trust::CollectionKey;
use tt_win::http::{Certificates, Proxy};

use super::Inner;
use super::asking::{Ask, Question, host_question};
use crate::adapters;
use crate::request::prepare::{Prepared, Scope, origin_text, proxy, with_input};
use crate::trust::{self, SecretRef, secret_refs};

pub(crate) const NO_TOKEN: &str = "No token. Get one on the Auth tab.";
const EXPIRED: &str = "The token has expired. Get a new one.";
const REFRESH_LABEL: &str = "OAuth refresh token";

pub(crate) enum Purpose {
    Get,
    /// Part of a Send, which goes on afterwards.
    Refresh {
        as_written: bool,
        token: String,
    },
}

/// Something the user decides before the sign-in goes on.
struct Check {
    origin: Origin,
    /// With any secret part hidden.
    host: String,
    ask: Vec<SecretRef>,
    bind: Vec<SecretRef>,
}

/// One sign-in on its way. Holds secrets: never print it.
pub(crate) struct TokenTask {
    pub(crate) tab: u64,
    pub(super) client: Client,
    pub(super) purpose: Purpose,
    pub(super) holder: CollectionKey,
    pub(super) proxy: Proxy,
    pub(super) certificates: Certificates,
    checks: VecDeque<Check>,
}

/// The OAuth 2 settings in effect for `request`.
pub(crate) fn settings_of(request: &Request, scope: &Scope) -> Option<OAuth2> {
    let folders: Vec<&Folder> = scope.folders.iter().collect();
    match effective_auth(request, &folders, scope.collection.as_ref()).0 {
        Auth::OAuth2(settings) => Some(settings.clone()),
        _ => None,
    }
}

fn client(settings: &OAuth2, request: &Request, scope: &Scope) -> Result<Client, String> {
    with_input(request, scope, |input| Client::new(settings, input)).map_err(|e| e.to_string())
}

pub(super) fn refresh_name(token_key: &str) -> SecretName {
    SecretName::Token(format!("{token_key}/refresh"))
}

fn holder(scope: &Scope) -> CollectionKey {
    scope.key.clone().unwrap_or_else(CollectionKey::globals)
}

pub(super) fn now() -> i64 {
    adapters::now_ms() / 1000
}

fn missing(wire: &Wire) -> Option<String> {
    let name = wire.missing.first()?;
    let name = crate::trust::text::name(name);
    Some(format!("No value for {{{{{name}}}}}."))
}

impl Inner {
    fn tokens(&self, key: &CollectionKey, token_key: &str) -> Option<Tokens> {
        let held = self.local.lock();
        let access = held
            .secrets
            .value(key, &SecretName::Token(token_key.to_owned()))?;
        let refresh = held.secrets.value(key, &refresh_name(token_key));
        Tokens::from_records(access, refresh)
    }

    /// The status line under the OAuth fields.
    pub(crate) fn token_status(&self, request: &Request, scope: &Scope) -> Option<String> {
        let settings = settings_of(request, scope)?;
        let Ok(client) = client(&settings, request, scope) else {
            return Some(TokenStatus::None.to_string());
        };
        let tokens = self.tokens(&holder(scope), &client.token_key());
        Some(TokenStatus::of(tokens.as_ref(), now()).to_string())
    }

    /// The stored access token these settings would send now, if it has not expired.
    pub(crate) fn current_token(&self, request: &Request, scope: &Scope) -> Option<String> {
        let settings = settings_of(request, scope)?;
        let key = client(&settings, request, scope).ok()?.token_key();
        let tokens = self.tokens(&holder(scope), &key)?;
        if tokens.next(now()) == Next::Expired {
            return None;
        }
        let mut wire = crate::request::prepare::glanced(request, scope)?;
        // a typed header wins, and is in the command already
        if wire.has_header("Authorization") {
            return None;
        }
        oauth::authorize(&mut wire, &tokens, &key).ok()?;
        let header = wire.headers.iter().find(|h| h.is("Authorization"))?;
        let token = header.value.expose().strip_prefix("Bearer ")?;
        Some(token.to_owned())
    }

    /// Puts the token on a prepared request. `Some` is a refresh that has to happen first.
    pub(crate) fn sign_oauth(
        &self,
        tab: u64,
        prepared: &mut Prepared,
        request: &Request,
        scope: &Scope,
        refreshed: Option<bool>,
        as_written: bool,
    ) -> Result<Option<Box<TokenTask>>, String> {
        let Some(DeferredAuth::OAuth2(settings)) = &prepared.wire.deferred else {
            return Ok(None);
        };
        // a typed header wins
        if prepared.wire.has_header("Authorization") {
            return Ok(None);
        }
        let client = client(settings, request, scope)?;
        let key = client.token_key();
        let held = holder(scope);
        let tokens = self.tokens(&held, &key).ok_or(NO_TOKEN)?;
        match tokens.next(now()) {
            Next::Expired => return Err(EXPIRED.to_owned()),
            Next::Refresh if refreshed.is_none() => {
                let token = tokens.refresh_token().ok_or(EXPIRED)?.to_owned();
                let purpose = Purpose::Refresh { as_written, token };
                return self.token_task(tab, client, purpose, scope).map(Some);
            }
            Next::Refresh | Next::Use => {}
        }
        oauth::authorize(&mut prepared.wire, &tokens, &key).map_err(|e| e.to_string())?;
        prepared.bearer = prepared
            .wire
            .headers
            .iter()
            .find(|header| header.is("Authorization"))
            .map(|header| header.value.expose().to_owned());
        prepared.secrets = secret_refs(scope, &prepared.wire.used_secrets);
        trust::stamp(&self.local.lock(), &mut prepared.secrets);
        prepared.token = Some((tokens, key));
        Ok(None)
    }

    /// What has to be asked, and the route the token request takes.
    fn token_task(
        &self,
        tab: u64,
        client: Client,
        purpose: Purpose,
        scope: &Scope,
    ) -> Result<Box<TokenTask>, String> {
        let held = holder(scope);
        let mut checks = VecDeque::new();
        // any value in the flow: which secrets a wire uses does not depend on it
        let flow = Flow::new([0; 48], "http://127.0.0.1/callback".to_owned());
        let token = match &purpose {
            Purpose::Refresh { token, .. } => client.refresh_request(token),
            Purpose::Get if client.grant == OAuthGrant::ClientCredentials => {
                client.client_credentials_request()
            }
            Purpose::Get => client.code_request(&flow, "x"),
        }
        .map_err(|e| e.to_string())?;
        if let Some(text) = missing(&token) {
            return Err(text);
        }
        if matches!(purpose, Purpose::Get)
            && let Some(wire) = client.authorization(&flow)
        {
            if let Some(text) = missing(&wire) {
                return Err(text);
            }
            let mut refs = secret_refs(scope, &wire.used_secrets);
            trust::stamp(&self.local.lock(), &mut refs);
            let origin = wire.url.origin();
            let verdict = trust::verdict(&self.local.lock(), &refs, &origin);
            checks.push_back(Check {
                origin,
                host: wire.url.authority().masked(),
                ask: verdict.ask,
                bind: verdict.bind,
            });
        }
        let mut refs = secret_refs(scope, &token.used_secrets);
        if matches!(purpose, Purpose::Refresh { .. }) {
            refs.push(SecretRef::new(
                held.clone(),
                refresh_name(&client.token_key()),
                REFRESH_LABEL.to_owned(),
            ));
        }
        trust::stamp(&self.local.lock(), &mut refs);
        let origin = client.token_origin();
        let verdict = trust::verdict(&self.local.lock(), &refs, &origin);
        // a stranger's collection names the token URL: what was never sent is asked about
        let mut ask = verdict.ask;
        ask.extend(verdict.bind);
        checks.push_back(Check {
            origin: origin.clone(),
            host: token.url.authority().masked(),
            ask,
            bind: Vec::new(),
        });
        let draft = self.state.borrow_mut().by_key(tab).map(|t| t.draft.clone());
        let draft = draft.ok_or("The tab is gone.")?;
        let stored = self.stored.borrow().clone();
        let proxy =
            proxy(&draft, &stored).map_err(|_| crate::request::prepare::BAD_PROXY.to_owned())?;
        let certificates = if draft.local.certificate_off.contains(&origin_text(&origin)) {
            Certificates::Ignore
        } else {
            Certificates::Check
        };
        Ok(Box::new(TokenTask {
            tab,
            client,
            purpose,
            holder: held,
            proxy,
            certificates,
            checks,
        }))
    }

    /// `Get token`.
    pub(crate) fn get_token(&self) -> bool {
        let scope = self.scope();
        let (tab, request, busy) = {
            let state = self.state.borrow();
            let tab = state.current();
            (tab.key, tab.draft.request.clone(), tab.signing.is_some())
        };
        let Some(settings) = settings_of(&request, &scope).filter(|_| !busy) else {
            return true;
        };
        let task = client(&settings, &request, &scope)
            .and_then(|client| self.token_task(tab, client, Purpose::Get, &scope));
        match task {
            Ok(task) => self.next_check(task),
            Err(message) => self.tell(tab, message),
        }
        true
    }

    pub(crate) fn forget_token(&self) -> bool {
        let scope = self.scope();
        let request = self.state.borrow().current().draft.request.clone();
        let Some(settings) = settings_of(&request, &scope) else {
            return true;
        };
        if let Ok(client) = client(&settings, &request, &scope) {
            let key = client.token_key();
            let held = holder(&scope);
            {
                let mut local = self.local.lock();
                local.secrets.remove(&held, &SecretName::Token(key.clone()));
                local.secrets.remove(&held, &refresh_name(&key));
            }
            self.save_local();
        }
        true
    }

    pub(super) fn tell(&self, tab: u64, message: String) {
        if let Some(tab) = self.state.borrow_mut().by_key(tab) {
            tab.say(message, true);
        }
    }

    /// Asks the next question, or goes to the server when none is left.
    pub(crate) fn next_check(&self, mut task: Box<TokenTask>) {
        while let Some(check) = task.checks.pop_front() {
            if check.ask.is_empty() {
                self.record_hosts(&check.bind, &check.origin);
                continue;
            }
            self.ask_token(task, check);
            return;
        }
        self.sign_in(*task);
    }

    fn ask_token(&self, task: Box<TokenTask>, check: Check) {
        let host = trust::origin_shown(&check.origin, &check.host);
        let collection = self
            .collection_of(task.tab)
            .map_or_else(|| super::trusting::UNSAVED.to_owned(), |(_, name)| name);
        let asked: Vec<_> = check.ask.iter().chain(&check.bind).cloned().collect();
        let used_before: Vec<String> = {
            let held = self.local.lock();
            trust::verdict(&held, &check.ask, &check.origin).used_before
        };
        let question: Question = host_question(
            Ask::Token {
                task,
                ask: check.ask,
                bind: check.bind,
                origin: check.origin,
            },
            &asked,
            &collection,
            host,
            &used_before,
            "Nothing has been sent.",
        );
        self.put_question(question);
        self.sync();
    }

    /// The user's answer to `Ask::Token`.
    pub(crate) fn answer_token(&self, ask: Ask, button: &str) {
        let Ask::Token {
            task,
            ask,
            mut bind,
            origin,
        } = ask
        else {
            return;
        };
        if button == "no" {
            return;
        }
        if button == "always" {
            bind.extend(ask);
        }
        self.record_hosts(&bind, &origin);
        self.next_check(task);
    }
}
