//! The Captures tab, and what a response's captures do to the variables. A value kept
//! `Until closed` stays in memory, with the server that sent it, so that `trust` treats it
//! like a stored one.

use tt_http::capture::{CaptureError, Captured};
use tt_http::model::{Capture, CaptureKeep, CaptureSource};
use tt_http::store::local::{SecretName, Source};
use tt_http::store::trust::CollectionKey;

use super::Inner;
use crate::trust::local::{Flight, passing};

const SOURCES: [CaptureSource; 4] = [
    CaptureSource::Status,
    CaptureSource::Header,
    CaptureSource::Cookie,
    CaptureSource::Json,
];

pub(crate) fn source_index(source: CaptureSource) -> usize {
    SOURCES.iter().position(|s| *s == source).unwrap_or(0)
}

fn empty_row() -> Capture {
    Capture {
        from: CaptureSource::Json,
        path: String::new(),
        variable: String::new(),
        secret: false,
        keep: CaptureKeep::UntilClosed,
    }
}

impl Inner {
    /// Stores what was captured; the messages of the rows that gave nothing.
    pub(crate) fn apply_captures(
        &self,
        holder: &(CollectionKey, String),
        flight: Option<&Flight>,
        // the variable of each row, in order: a miss names it
        names: &[String],
        captured: Vec<Result<Captured, CaptureError>>,
    ) -> Vec<String> {
        let (key, environment) = holder;
        let mut failed = Vec::new();
        let mut written = false;
        for (row, result) in captured.into_iter().enumerate() {
            let captured = match result {
                Ok(captured) => captured,
                Err(error) => {
                    let name = names.get(row).map_or("", String::as_str);
                    let held = flight
                        .map_or(Some(environment.clone()), Flight::environment)
                        .is_some_and(|environment| self.holds_captured(key, environment, name));
                    failed.push(missed(name, &error, held));
                    continue;
                }
            };
            let source = Source::Server(&captured.origin);
            let mut kept = self.local.lock();
            // a request that was out follows its environment; a deleted one takes nothing
            let environment = match flight {
                Some(flight) => match flight.environment() {
                    Some(environment) => environment,
                    None => continue,
                },
                None => environment.clone(),
            };
            let name = SecretName::Captured {
                environment,
                name: captured.variable,
            };
            // nothing of a collection without an id is written
            if captured.keep == CaptureKeep::OnThisPc && !passing(key) {
                kept.session.remove(key, &name);
                kept.secrets
                    .set(key, name.clone(), &captured.value, captured.secret, source);
                kept.secrets
                    .note_capture(key, &name, &captured.from, captured.status);
                written = true;
            } else {
                // an older value on disk would come back after a restart
                written |= kept.secrets.value(key, &name).is_some();
                kept.secrets.remove(key, &name);
                kept.session
                    .set(key, name.clone(), &captured.value, captured.secret, source);
                kept.session
                    .note_capture(key, &name, &captured.from, captured.status);
            }
        }
        if written {
            self.save_local();
        }
        failed
    }

    /// A value captured earlier that a miss leaves in use.
    fn holds_captured(&self, key: &CollectionKey, environment: String, name: &str) -> bool {
        let name = SecretName::Captured {
            environment,
            name: name.to_owned(),
        };
        let kept = self.local.lock();
        kept.session.value(key, &name).is_some() || kept.secrets.value(key, &name).is_some()
    }

    /// `capture-add`, `capture-remove`, `capture-source`, `capture-keep`, `capture-secret`.
    /// The two choices carry `row * 4 + choice`.
    pub(crate) fn act_on_captures(&self, name: &str, at: usize) -> bool {
        match name {
            "capture-add" => self.change(|d| d.request.captures.push(empty_row())),
            "capture-remove" => self.change(|d| {
                if at < d.request.captures.len() {
                    d.request.captures.remove(at);
                }
            }),
            "capture-source" => self.change(|d| {
                if let Some(row) = d.request.captures.get_mut(at / 4) {
                    row.from = SOURCES[at % 4];
                    if row.from == CaptureSource::Status {
                        row.path.clear();
                    }
                }
            }),
            "capture-keep" => self.change(|d| {
                if let Some(row) = d.request.captures.get_mut(at / 4) {
                    row.keep = if at % 4 == 1 {
                        CaptureKeep::OnThisPc
                    } else {
                        CaptureKeep::UntilClosed
                    };
                }
            }),
            "capture-secret" => self.change(|d| {
                if let Some(row) = d.request.captures.get_mut(at) {
                    row.secret ^= true;
                }
            }),
            _ => return false,
        }
        true
    }

    /// The path and variable fields of a row.
    pub(crate) fn edit_capture(&self, row: usize, column: &str, text: &str) {
        self.change(|d| {
            if let Some(found) = d.request.captures.get_mut(row) {
                let field = match column {
                    "path" => &mut found.path,
                    _ => &mut found.variable,
                };
                text.clone_into(field);
            }
        });
    }
}

/// What a capture that found nothing says. Never a value.
fn missed(name: &str, error: &CaptureError, held: bool) -> String {
    if name.is_empty() || *error == CaptureError::Name {
        return error.to_string();
    }
    let why = match error {
        CaptureError::Missing(source) => format!("{source} was missing."),
        CaptureError::NotJson => "The response is not JSON.".to_owned(),
        CaptureError::TooLarge(source) => format!("{source} is larger than 64 KB."),
        other => other.to_string(),
    };
    let after = if held {
        "The previous value is still in use."
    } else {
        "No value was captured."
    };
    format!("Couldn't update {name}. {why} {after}")
}
