//! Typing into the request's Cookies tab, its buttons, and writing the jar.

use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use tt_http::cookies::{Cookie, SameSite};

use super::{DATE, Line, now};
use crate::cookies;
use crate::trust::local;
use crate::window::Inner;

/// `Session` or empty, or `2027-03-31 12:00` in this PC's time; `None` for anything else.
pub(super) fn read_expires(typed: &str) -> Option<Option<i64>> {
    let typed = typed.trim();
    if typed.is_empty() || typed.eq_ignore_ascii_case("session") {
        return Some(None);
    }
    let date = DateTime::strptime(DATE, typed)
        .or_else(|_| DateTime::strptime("%Y-%m-%d %H:%M", format!("{typed} 00:00")))
        .ok()?;
    let time = TimeZone::system().to_timestamp(date).ok()?;
    Some(Some(time.as_second()))
}

/// Puts what was typed into a cell into the cookie. `false`: not a value of that cell.
pub(super) fn apply(cookie: &mut Cookie, column: &str, typed: &str) -> bool {
    // what would split the header or the pair never gets in
    let clean: String = typed
        .chars()
        .filter(|c| !c.is_control() && *c != ';')
        .collect();
    match column {
        "name" => cookie.name = clean.trim().replace('=', ""),
        "value" => cookie.value = clean,
        "domain" => {
            let domain = clean.trim().to_ascii_lowercase();
            cookie.host_only = !domain.starts_with('.');
            domain
                .trim_start_matches('.')
                .clone_into(&mut cookie.domain);
        }
        "path" if clean.starts_with('/') => cookie.path = clean,
        "expires" => match read_expires(&clean) {
            Some(at) => cookie.expires = at,
            None => return false,
        },
        _ => return false,
    }
    cookie.updated = now();
    true
}

/// A cookie the user starts in the empty row: for the URL's host, until deleted.
pub(super) fn blank(host: &str) -> Cookie {
    Cookie {
        name: String::new(),
        value: String::new(),
        domain: host.to_owned(),
        path: "/".to_owned(),
        host_only: true,
        secure: false,
        http_only: false,
        same_site: SameSite::Default,
        expires: None,
        created: now(),
        updated: now(),
    }
}

impl Inner {
    /// Writes `cookies.bin` on the disk thread.
    pub(crate) fn save_cookies(&self) {
        let store = self.store.clone();
        let shared = self.local.clone();
        let job = self.job(
            move || local::save_cookies(&store, &shared),
            |window, saved| {
                if !saved {
                    window
                        .services
                        .context
                        .show_notice(crate::window::SAVE_FAILED);
                }
            },
        );
        self.services.desktop.disk(job);
    }

    /// A cell of the request's Cookies tab was typed into.
    pub(crate) fn edit_cookie(&self, line: usize, column: &str, typed: &str) {
        let column = match column {
            "name" => "name",
            "value" => "value",
            "domain" => "domain",
            "path" => "path",
            "expires" => "expires",
            _ => return,
        };
        let scope = self.scope();
        let key = cookies::key_of(&scope);
        {
            let mut state = self.state.borrow_mut();
            let view = &mut state.tab().cookie_view;
            let host = view.of.as_ref().map_or("", |of| of.1.as_str()).to_owned();
            let mut kept = self.local.lock();
            let jars = kept.jars_of(&key);
            let at = match view.lines.get(line) {
                Some(Line::Cookie(at)) => *at,
                Some(Line::Blank) if !typed.is_empty() => {
                    let mut cookie = blank(&host);
                    apply(&mut cookie, column, typed);
                    if !jars.append(&key, cookie) {
                        return;
                    }
                    let Some(at) = jars.entries(&key, now()).last().map(|(at, _)| *at) else {
                        return;
                    };
                    // the row stays where it was typed
                    view.order.insert(view.here.min(view.order.len()), at);
                    view.here += 1;
                    if let Some(of) = &mut view.of {
                        of.2 = jars.generation();
                    }
                    view.lines[line] = Line::Cookie(at);
                    view.lines.insert(line + 1, Line::Blank);
                    at
                }
                _ => return,
            };
            let stored = jars
                .entries(&key, now())
                .into_iter()
                .find(|(found, _)| *found == at)
                .map(|(_, cookie)| cookie.clone());
            let Some(mut cookie) = stored else { return };
            // a date in the past would take the row away while it is typed
            let past =
                column == "expires" && matches!(read_expires(typed), Some(Some(at)) if at <= now());
            if !past && apply(&mut cookie, column, typed) {
                jars.edit(&key, at, cookie);
            }
            view.typed.insert((at, column), typed.to_owned());
        }
        self.save_cookies();
    }

    /// The buttons of the request's Cookies tab.
    pub(crate) fn act_on_cookies(&self, name: &str, at: usize) -> bool {
        let key = cookies::key_of(&self.scope());
        let mut state = self.state.borrow_mut();
        let view = &mut state.tab().cookie_view;
        let line = view.lines.get(at).copied();
        match (name, line) {
            ("cookie-others", _) => view.others_open ^= true,
            ("cookie-reveal", Some(Line::Cookie(at))) => {
                if !view.revealed.remove(&at) {
                    view.revealed.insert(at);
                }
            }
            ("cookie-remove", Some(Line::Cookie(at))) => {
                self.local.lock().jars_of(&key).remove_at(&key, at);
                drop(state);
                self.save_cookies();
            }
            _ => return false,
        }
        true
    }

    /// `Delete cookie` of the response's list.
    pub(crate) fn delete_cookie(&self, at: usize) -> bool {
        let key = cookies::key_of(&self.scope());
        {
            let mut kept = self.local.lock();
            let found = kept
                .jars_of(&key)
                .cookies(&key, now())
                .get(at)
                .map(|cookie| (*cookie).clone());
            let Some(cookie) = found else { return true };
            kept.jars_of(&key).remove(&key, &cookie);
        }
        self.save_cookies();
        true
    }

    pub(crate) fn clear_cookies(&self) -> bool {
        let key = cookies::key_of(&self.scope());
        self.local.lock().jars_of(&key).clear(&key);
        self.save_cookies();
        true
    }
}
