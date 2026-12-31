//! One request tab as it is edited: the model of `tt-http`, the settings of this PC that go with
//! it, and what may be done to them. No IO, no window.

pub(crate) mod auth_fields;
pub(crate) mod body;
pub(crate) mod curl;
pub(crate) mod edit;
pub(crate) mod params;
pub(crate) mod prepare;
pub(crate) mod typing;
pub(crate) mod undo;

#[cfg(test)]
mod tests;

use std::path::PathBuf;

use tt_http::model::{Auth, Body, FORMAT, Request, RequestSettings};
use tt_http::store::limits::{Over, check_request};
use tt_http::store::local::{RequestLocal, Tab, Tabs};
use tt_http::store::{RelPath, Stamp};

/// The most tabs.
pub(crate) const MAX_TABS: usize = 30;
pub(crate) const TOO_MANY_TABS: &str = "Close a tab first. The limit is 30.";

/// What a tab holds that is stored: `tabs.bin` keeps exactly this.
#[derive(Clone)]
pub(crate) struct Draft {
    pub(crate) request: Request,
    pub(crate) local: RequestLocal,
    /// Differs from what it was opened from: shown as `Unsaved`.
    pub(crate) unsaved: bool,
    /// The folder of its collection and its file there; `None` for a request without a file.
    pub(crate) collection: Option<PathBuf>,
    pub(crate) path: Option<RelPath>,
    /// The file as the tab read it, so a change made meanwhile is noticed.
    pub(crate) stamp: Option<Stamp>,
    /// Opened by a single click: the next one replaces it.
    pub(crate) preview: bool,
    /// The secret fields hold what was typed in this window, not what a file held.
    pub(crate) typed_secret: bool,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            request: empty_request(),
            local: RequestLocal::default(),
            unsaved: false,
            collection: None,
            path: None,
            stamp: None,
            preview: false,
            typed_secret: false,
        }
    }
}

impl Draft {
    /// An untouched new tab, which may be replaced by an import or a history entry.
    pub(crate) fn is_pristine(&self) -> bool {
        self.path.is_none()
            && self.request == empty_request()
            && self.local == RequestLocal::default()
    }

    /// The name shown on the tab: the request's name, else the address without its scheme.
    pub(crate) fn title(&self) -> String {
        if !self.request.name.is_empty() {
            return self.request.name.clone();
        }
        let url = self.request.url.trim();
        let url = url.split_once("://").map_or(url, |(_, rest)| rest);
        let url = url.split(['?', '#']).next().unwrap_or(url);
        match url.trim_end_matches('/') {
            "" => "New request".to_owned(),
            shown => shown.chars().take(40).collect(),
        }
    }
}

/// Path words after which a segment may be a credential or an address.
const PRIVATE_AFTER: [&str; 14] = [
    "token", "key", "secret", "reset", "password", "auth", "session", "verify", "activate",
    "invite", "magic", "confirm", "recover", "share",
];

/// A segment that reads as a word of the API, not as an id, a token or an address.
fn plain_segment(segment: &str) -> bool {
    (2..=24).contains(&segment.len())
        && segment
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b == b'-' || b == b'_')
        && segment.contains(['a', 'e', 'i', 'o', 'u', 'y'])
}

impl Draft {
    /// The text of the request's tab. Unnamed requests to one host would all be cut to the
    /// same letters, so a long address shows its last word, where that is surely harmless.
    pub(crate) fn tab_title(&self) -> String {
        let title = self.title();
        if !self.request.name.is_empty() || title.chars().count() <= 22 {
            return title;
        }
        let url = self.request.url.trim();
        let url = url.split_once("://").map_or(url, |(_, rest)| rest);
        let url = url.split(['?', '#']).next().unwrap_or(url);
        let path = url
            .trim_end_matches('/')
            .split_once('/')
            .map_or("", |(_, path)| path);
        let mut segments = path.rsplit('/');
        let Some(last) = segments.next().filter(|s| plain_segment(s)) else {
            return title;
        };
        let private = segments.any(|before| {
            let before = before.to_ascii_lowercase();
            PRIVATE_AFTER.iter().any(|word| before.contains(word))
        });
        if private {
            title
        } else {
            format!("…/{last}")
        }
    }
}

pub(crate) fn empty_request() -> Request {
    Request {
        format: FORMAT,
        name: String::new(),
        method: "GET".to_owned(),
        url: String::new(),
        description: String::new(),
        skip_headers: Vec::new(),
        params: Vec::new(),
        headers: Vec::new(),
        auth: Auth::Inherit,
        body: Body::None,
        settings: RequestSettings::default(),
        captures: Vec::new(),
    }
}

/// The stored form of the open tabs.
pub(crate) fn store_tabs<'a>(drafts: impl Iterator<Item = &'a Draft>, active: usize) -> Tabs {
    Tabs {
        active,
        tabs: drafts
            .map(|draft| Tab {
                collection: draft.collection.clone(),
                path: draft.path.clone(),
                stamp: draft.stamp,
                preview: draft.preview,
                unsaved: draft.unsaved,
                request: draft.request.clone(),
                local: draft.local.clone(),
            })
            .collect(),
    }
}

/// The tabs as stored, at most [`MAX_TABS`], and the active one.
/// The last value says why a tab above the limits was not restored; the others are.
pub(crate) fn restore_tabs(tabs: Tabs) -> (Vec<Draft>, usize, Vec<(Tab, Over)>) {
    let mut refused = Vec::new();
    let mut active = tabs.active;
    let drafts: Vec<Draft> = tabs
        .tabs
        .into_iter()
        .enumerate()
        .filter_map(|(at, tab)| match check_request(&tab.request) {
            Ok(()) => Some(tab),
            Err(over) => {
                refused.push((tab, over));
                // the tabs behind it move up
                active -= usize::from(at < tabs.active);
                None
            }
        })
        .take(MAX_TABS)
        .map(|tab| Draft {
            request: tab.request,
            local: tab.local,
            unsaved: tab.unsaved,
            collection: tab.collection,
            path: tab.path,
            stamp: tab.stamp,
            preview: tab.preview,
            typed_secret: false,
        })
        .collect();
    let active = active.min(drafts.len().saturating_sub(1));
    (drafts, active, refused)
}
