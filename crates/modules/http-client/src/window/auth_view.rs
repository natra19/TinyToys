//! The part of the Auth controls that OAuth 2, Digest, AWS and client certificates add, for a
//! request and for the settings of a level.

use tt_http::assemble::effective_auth;
use tt_http::model::{Auth, Folder, OAuthGrant, SecretValue};
use tt_http::store::local::SecretName;

use super::Inner;
use super::state::{Session, State};
use crate::request::auth_fields::{self, Value};
use crate::request::prepare::{Scope, origin};
use crate::settings::Settings;
use crate::ui::{AuthRow, HttpData};

fn rows(auth: &Auth, stored: impl Fn(&str) -> Option<String>) -> Vec<AuthRow> {
    auth_fields::fields(auth)
        .into_iter()
        .map(|field| {
            let mut row = AuthRow {
                id: field.id.into(),
                label: field.label.into(),
                placeholder: field.placeholder.into(),
                ..AuthRow::default()
            };
            match field.value {
                Value::Text(text) => row.value = text.into(),
                Value::Secret(secret) => {
                    row.secret = true;
                    row.value = shown(secret, &stored).into();
                }
                Value::Choice(choices, chosen) => {
                    let choices: Vec<slint::SharedString> =
                        choices.iter().map(|c| (*c).into()).collect();
                    row.choices = slint::ModelRc::new(slint::VecModel::from(choices));
                    row.chosen = i32::try_from(chosen).unwrap_or(0);
                }
            }
            row
        })
        .collect()
}

fn shown(secret: &SecretValue, stored: &impl Fn(&str) -> Option<String>) -> String {
    match secret {
        SecretValue::Template(text) => text.clone(),
        SecretValue::Stored(reference) => stored(reference).unwrap_or_default(),
    }
}

/// What the typed value of a secret field is compared with: nothing changes otherwise.
fn shown_of(auth: &Auth, id: &str, stored: impl Fn(&str) -> Option<String>) -> Option<String> {
    auth_fields::fields(auth)
        .into_iter()
        .find(|field| field.id == id)
        .and_then(|field| match field.value {
            Value::Secret(secret) => Some(shown(secret, &stored)),
            _ => None,
        })
}

fn hint(auth: &Auth) -> String {
    match auth {
        Auth::OAuth2(oauth) => {
            let mut lines = Vec::new();
            if oauth.grant == OAuthGrant::AuthorizationCode {
                let port = oauth
                    .redirect_port
                    .map_or_else(|| "<port>".to_owned(), |p| p.to_string());
                lines.push(format!(
                    "Redirect address: http://127.0.0.1:{port}/callback"
                ));
            }
            let url = oauth.token_url.trim().to_ascii_lowercase();
            let local = ["http://127.0.0.1", "http://localhost", "http://[::1]"];
            if url.starts_with("http://") && !local.iter().any(|p| url.starts_with(p)) {
                lines.push("The token URL is plain http: secrets travel unencrypted.".to_owned());
            }
            lines.join("\n")
        }
        _ => String::new(),
    }
}

impl Inner {
    pub(super) fn sync_auth(&self, data: &HttpData<'_>, tab: &Session, scope: &Scope) {
        let request = &tab.draft.request;
        let folders: Vec<&Folder> = scope.folders.iter().collect();
        let effective = effective_auth(request, &folders, scope.collection.as_ref()).0;
        let stored = |key: &str| scope.stored.get(key).cloned();
        super::sync::update(&self.models.auth_rows, rows(&request.auth, stored));
        data.set_auth_hint(hint(&request.auth).into());
        let status = if tab.signing.as_ref().is_some_and(|s| !s.refresh) {
            Some("Waiting for the browser…".to_owned())
        } else {
            self.token_status(request, scope)
        };
        data.set_token_waiting(tab.signing.is_some());
        data.set_token_status(status.unwrap_or_default().into());
        let certificate = (*effective == Auth::ClientCert).then(|| {
            let chosen = origin(request, scope)
                .and_then(|origin| tab.draft.local.client_certificates.get(&origin).cloned());
            self.certificate_shown(chosen.as_ref())
        });
        data.set_certificate(certificate.unwrap_or_default().into());
    }

    /// The same controls in the settings view: no token and no certificate there.
    pub(super) fn sync_auth_settings(
        &self,
        data: &HttpData<'_>,
        state: &State,
        settings: &Settings,
    ) {
        let key = state.books.get(&settings.root).and_then(|b| b.key());
        let stored = |reference: &str| {
            let name = SecretName::Auth(reference.to_owned());
            let held = self.local.lock();
            held.secrets.value(key.as_ref()?, &name).map(str::to_owned)
        };
        super::sync::update(&self.models.auth_rows, rows(&settings.auth, stored));
        let mut lines = hint(&settings.auth);
        let note = match settings.auth {
            Auth::OAuth2(_) => "Get the token from a request that uses this.",
            Auth::ClientCert => "Each request chooses its certificate, on this PC.",
            _ => "",
        };
        if !note.is_empty() {
            if !lines.is_empty() {
                lines.push('\n');
            }
            lines.push_str(note);
        }
        data.set_auth_hint(lines.into());
        data.set_token_status("".into());
        data.set_certificate("".into());
    }

    /// A field or a choice of these controls; `false`: not one of them.
    pub(super) fn edit_auth(&self, field: &str, text: &str) -> bool {
        let Some(id) = field.strip_prefix("auth-x:") else {
            return false;
        };
        if self.state.borrow().settings_open {
            let current = {
                let state = self.state.borrow();
                state.settings.as_ref().and_then(|settings| {
                    let key = state.books.get(&settings.root)?.key()?;
                    shown_of(&settings.auth, id, |reference| {
                        let name = SecretName::Auth(reference.to_owned());
                        let held = self.local.lock();
                        held.secrets.value(&key, &name).map(str::to_owned)
                    })
                })
            };
            if current.as_deref() != Some(text) {
                self.with_settings(|s| {
                    if auth_fields::set(&mut s.auth, id, text) {
                        s.typed = true;
                    }
                });
            }
        } else {
            let scope = self.scope();
            let current = shown_of(&self.state.borrow().current().draft.request.auth, id, |r| {
                scope.stored.get(r).cloned()
            });
            if current.as_deref() != Some(text) {
                self.change(|d| {
                    if auth_fields::set(&mut d.request.auth, id, text) {
                        d.typed_secret = true;
                    }
                });
            }
        }
        true
    }

    pub(super) fn choose_auth(&self, name: &str, at: usize) -> bool {
        let Some(id) = name.strip_prefix("auth-choice:") else {
            return false;
        };
        if self.state.borrow().settings_open {
            self.with_settings(|s| auth_fields::choose(&mut s.auth, id, at));
        } else {
            self.change(|d| auth_fields::choose(&mut d.request.auth, id, at));
        }
        true
    }
}
