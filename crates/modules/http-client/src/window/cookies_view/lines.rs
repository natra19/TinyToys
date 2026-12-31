//! The rows of the request's Cookies tab.

use std::collections::HashMap;

use tt_http::assemble::Url;
use tt_http::cookies::Cookie;

use super::edit::read_expires;
use super::{CookieView, Line, domain_text, expires, now};
use crate::ui::CookieLine;

/// What each row stands for, and what it shows.
pub(super) fn lines(
    view: &CookieView,
    entries: &HashMap<usize, Cookie>,
    url: Option<&Url>,
) -> (Vec<Line>, Vec<CookieLine>) {
    let host = url.map_or_else(String::new, |url| url.origin().host);
    let others = view.order.len().saturating_sub(view.here);
    let line_of = |at: usize, view: &CookieView| {
        let Some(cookie) = entries.get(&at) else {
            return CookieLine::default();
        };
        let cell = |column: &'static str, stored: String| {
            let typed = view.typed.get(&(at, column));
            slint::SharedString::from(typed.cloned().unwrap_or(stored))
        };
        let note = if view
            .typed
            .get(&(at, "expires"))
            .is_some_and(|t| read_expires(t).is_none())
        {
            "Not a date: 2027-03-31 12:00 or Session."
        } else if url
            .is_some_and(|url| cookie.on(&url.origin().host) && !cookie.sent_to(url, now()))
        {
            "Not sent to this URL"
        } else {
            ""
        };
        CookieLine {
            kind: 1,
            name: cell("name", cookie.name.clone()),
            value: cell("value", cookie.value.clone()),
            domain: cell("domain", domain_text(cookie)),
            path: cell("path", cookie.path.clone()),
            expires: cell("expires", expires(cookie)),
            revealed: view.revealed.contains(&at),
            note: note.into(),
            ..CookieLine::default()
        }
    };
    let mut lines = Vec::new();
    let mut shown_lines = Vec::new();
    let mut push = |line: Line, shown: CookieLine| {
        lines.push(line);
        shown_lines.push(shown);
    };
    for &at in view.order.iter().take(view.here) {
        push(Line::Cookie(at), line_of(at, view));
    }
    if !host.is_empty() {
        push(
            Line::Blank,
            CookieLine {
                kind: 2,
                ..CookieLine::default()
            },
        );
    }
    // without a host every cookie is an "other" one, and shown
    let open = view.others_open || host.is_empty();
    if others > 0 {
        push(
            Line::Others,
            CookieLine {
                kind: 3,
                name: format!("Other hosts ({others})").into(),
                open,
                ..CookieLine::default()
            },
        );
        if open {
            for &at in view.order.iter().skip(view.here) {
                push(Line::Cookie(at), line_of(at, view));
            }
        }
    }
    (lines, shown_lines)
}
