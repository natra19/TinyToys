//! The two views of the jar of the request's collection and environment: the list of the
//! response, and the request's Cookies tab where cookies are typed. Values are never logged.

use std::collections::{HashMap, HashSet};

use jiff::Timestamp;
use jiff::tz::TimeZone;
use slint::ComponentHandle;
use tt_http::assemble::{Url, inherited_headers};
use tt_http::cookies::{Cookie, JarKey, Jars};
use tt_http::model::{Folder, Request};

use super::Inner;
use super::actions::COOKIES_SECTION;
use crate::adapters::now_ms;
use crate::cookies;
use crate::request::prepare::{Scope, address};
use crate::trust::text;
use crate::ui::{CookieData, CookieRow, HttpData};

mod edit;
mod lines;
#[cfg(test)]
mod tests;

const DATE: &str = "%Y-%m-%d %H:%M";
/// What a row of the window stands for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Line {
    Cookie(usize),
    Blank,
    Others,
}

/// The Cookies tab of one request tab. Positions are those of `Jars::entries`; they are
/// arranged again when the jar gained or lost a cookie or the URL has another host.
#[derive(Default)]
pub(crate) struct CookieView {
    of: Option<(Vec<u8>, String, u64)>,
    /// The current host's cookies, then the others.
    order: Vec<usize>,
    here: usize,
    pub(crate) others_open: bool,
    revealed: HashSet<usize>,
    /// Cells as typed, which may not be what is stored: a date half written.
    typed: HashMap<(usize, &'static str), String>,
    pub(crate) lines: Vec<Line>,
}

fn now() -> i64 {
    now_ms() / 1000
}

fn expires(cookie: &Cookie) -> String {
    let Some(at) = cookie.expires else {
        return "Session".to_owned();
    };
    Timestamp::from_second(at).map_or_else(
        |_| "Later".to_owned(),
        |at| {
            at.to_zoned_datetime(TimeZone::system())
                .strftime(DATE)
                .to_string()
        },
    )
}

fn domain_text(cookie: &Cookie) -> String {
    let dot = if cookie.host_only { "" } else { "." };
    format!("{dot}{}", cookie.domain)
}

fn row(cookie: &Cookie) -> CookieRow {
    CookieRow {
        name: text::shown(&cookie.name, 80).into(),
        value: text::shown(&cookie.value, 200).into(),
        place: text::shown(&format!("{}{}", domain_text(cookie), cookie.path), 120).into(),
        expires: expires(cookie).into(),
    }
}

/// Whether the request types a `Cookie` header of its own, or inherits one.
fn typed_header(request: &Request, scope: &Scope) -> bool {
    let folders: Vec<&Folder> = scope.folders.iter().collect();
    let inherited = inherited_headers(scope.collection.as_ref(), &folders, request);
    request
        .headers
        .iter()
        .chain(inherited.iter().map(|i| i.row))
        .any(|row| row.enabled && row.name.trim().eq_ignore_ascii_case("Cookie"))
}

fn skipped(request: &Request) -> bool {
    let skip = request.skip_headers.iter();
    skip.into_iter()
        .any(|name| name.eq_ignore_ascii_case("Cookie"))
}

/// The jar as bytes, to tell one from another; `JarKey` has no hash.
fn identity(key: &JarKey) -> Vec<u8> {
    match key {
        JarKey::Unsaved => Vec::new(),
        JarKey::Collection { key, environment } => format!("{key:?}\0{environment}").into_bytes(),
    }
}

/// The positions in the order shown, and how many of them are of `host`.
fn arranged(jars: &Jars, key: &JarKey, host: &str) -> (Vec<usize>, usize) {
    let mut entries = jars.entries(key, now());
    entries.sort_by(|(_, a), (_, b)| {
        (!a.on(host), &a.domain, &a.path, &a.name).cmp(&(!b.on(host), &b.domain, &b.path, &b.name))
    });
    let here = entries.iter().filter(|(_, c)| c.on(host)).count();
    (entries.into_iter().map(|(at, _)| at).collect(), here)
}

impl Inner {
    /// Before the window is filled: orders the rows of the request's tab, if it is shown.
    pub(crate) fn arrange_cookies(&self, scope: &Scope) {
        let (request, shown) = {
            let state = self.state.borrow();
            let tab = state.current();
            (tab.draft.request.clone(), tab.section == COOKIES_SECTION)
        };
        let host = address(&request, scope).map_or_else(String::new, |url| url.origin().host);
        let key = cookies::key_of(scope);
        let mut state = self.state.borrow_mut();
        let view = &mut state.tab().cookie_view;
        if !shown {
            // coming back starts afresh
            view.of = None;
            return;
        }
        let mut kept = self.local.lock();
        let jars = kept.jars_of(&key);
        let of = (identity(&key), host, jars.generation());
        if view.of.as_ref() == Some(&of) {
            return;
        }
        let changed = jars.dedupe(&key);
        (view.order, view.here) = arranged(jars, &key, &of.1);
        view.of = Some((of.0, of.1, jars.generation()));
        view.typed.clear();
        view.revealed.clear();
        drop(kept);
        drop(state);
        if changed {
            self.save_cookies();
        }
    }

    pub(crate) fn sync_cookies(&self, data: &HttpData<'_>, scope: &Scope) {
        let key = cookies::key_of(scope);
        let rows: Vec<CookieRow> = self
            .local
            .lock()
            .jars_of(&key)
            .cookies(&key, now())
            .into_iter()
            .map(row)
            .collect();
        data.set_cookies_label(format!("Cookies {}", rows.len()).into());
        let clear = match scope.environment.as_str() {
            "" => "Clear all cookies".to_owned(),
            id => {
                let name = scope.names.get(id).map_or(id, String::as_str);
                format!("Clear all for {}", text::name(name))
            }
        };
        data.set_cookies_clear(clear.into());
        super::sync::update(&self.models.cookies, rows);
    }

    /// The count of the request's tab, and its rows while it is shown.
    pub(crate) fn sync_request_cookies(&self, scope: &Scope) {
        let data = self.ui.global::<CookieData<'_>>();
        let (request, shown) = {
            let state = self.state.borrow();
            let tab = state.current();
            (tab.draft.request.clone(), tab.section == COOKIES_SECTION)
        };
        let url: Option<Url> = address(&request, scope);
        let key = cookies::key_of(scope);
        let header = typed_header(&request, scope);
        let sent = url
            .as_ref()
            .filter(|_| !header && !skipped(&request))
            .map_or(0, |url| {
                let mut kept = self.local.lock();
                let jars = kept.jars_of(&key);
                let all = jars.cookies(&key, now());
                all.iter().filter(|c| c.sent_to(url, now())).count()
            });
        data.set_label(match sent {
            0 => "Cookies".into(),
            n => format!("Cookies {n}").into(),
        });
        data.set_note(
            if header {
                "Using the Cookie header from Headers."
            } else if skipped(&request) {
                "The Cookie header is unchecked for this request: none of these is sent."
            } else {
                ""
            }
            .into(),
        );
        if !shown {
            return;
        }
        let host = url
            .as_ref()
            .map_or_else(String::new, |url| url.origin().host);
        data.set_host(text::shown(&host, 80).into());
        let mut state = self.state.borrow_mut();
        let view = &mut state.tab().cookie_view;
        let mut kept = self.local.lock();
        let entries: HashMap<usize, Cookie> = kept
            .jars_of(&key)
            .entries(&key, now())
            .into_iter()
            .map(|(at, cookie)| (at, cookie.clone()))
            .collect();
        data.set_count(entries.len() as i32);
        let (lines, shown) = lines::lines(view, &entries, url.as_ref());
        view.lines = lines;
        super::sync::update(&self.models.cookie_lines, shown);
    }
}
