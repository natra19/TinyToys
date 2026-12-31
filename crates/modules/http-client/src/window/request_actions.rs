//! The actions on the request being edited.

use super::Inner;
use super::actions::SECTIONS;
use crate::request::body;
use crate::request::edit::{self, TEXT_TYPES};
use crate::request::prepare::origin;
use crate::request::{Draft, params};
use tt_http::model::{ApiKeyPlacement, Auth, Body, HttpVersion};
use tt_http::store::local::LocalProxy;

impl Inner {
    /// The actions of the request part.
    pub(crate) fn act_on_request(&self, name: &str, at: usize) -> bool {
        if self.choose_auth(name, at) {
            return true;
        }
        match name {
            "section" => {
                let mut state = self.state.borrow_mut();
                state.tab().section = at.min(SECTIONS - 1);
                state.pane = 0;
                state.history.open = false;
            }
            "show-auto" => {
                let mut state = self.state.borrow_mut();
                state.tab().show_auto ^= true;
            }
            "reveal" => {
                let mut state = self.state.borrow_mut();
                state.tab().revealed ^= true;
            }
            "body-kind" => {
                let mut state = self.state.borrow_mut();
                let tab = state.tab();
                body::choose(&mut tab.draft.request, at, &mut tab.spare);
                tab.draft.unsaved = true;
                tab.body_status.clear();
                drop(state);
                self.validate_later();
            }
            "text-type" => self.change(|d| {
                if let Body::Text(text) = &mut d.request.body {
                    text.content_type = TEXT_TYPES
                        .get(at)
                        .filter(|_| at > 0)
                        .map(|t| (*t).to_owned());
                }
            }),
            "beautify" => self.beautify(),
            "get-token" => {
                self.get_token();
            }
            "forget-token" => {
                self.forget_token();
            }
            "cancel-token" => {
                self.cancel_token();
            }
            "choose-certificate" => self.ask_certificate(),
            "auth-kind" => {
                let mut state = self.state.borrow_mut();
                let tab = state.tab();
                tab.auth_spare.switch(&mut tab.draft.request.auth, at);
                drop(state);
                self.change(|_| {});
            }
            "placement" => self.change(|d| {
                if let Auth::ApiKey { placement, .. } = &mut d.request.auth {
                    *placement = if at == 1 {
                        ApiKeyPlacement::Query
                    } else {
                        ApiKeyPlacement::Header
                    };
                }
            }),
            "follow" => {
                let default = self.stored.borrow().follow_redirects;
                self.change(|d| {
                    let now = d.request.settings.follow_redirects.unwrap_or(default);
                    d.request.settings.follow_redirects = (!now != default).then_some(!now);
                });
            }
            "check-certificates" => self.toggle_checking(),
            "proxy" => self.change(|d| {
                let typed = match &d.local.proxy {
                    Some(LocalProxy::Manual(address)) => address.clone(),
                    _ => String::new(),
                };
                d.local.proxy = match at {
                    1 => Some(LocalProxy::None),
                    2 => Some(LocalProxy::Manual(typed)),
                    _ => None,
                };
            }),
            "http-version" => self.change(|d| {
                d.request.settings.http_version = if at == 1 {
                    HttpVersion::Http11
                } else {
                    HttpVersion::Automatic
                };
            }),
            "cookie-delete" => return self.delete_cookie(at),
            "cookie-paste" => self.open_cookie_paste(String::new()),
            "cookie-add" => return self.add_cookies(),
            "cookie-cancel" => self.close_dialog(),
            "cookie-show" => return self.show_cookie_input(true),
            "cookie-hide" => return self.show_cookie_input(false),
            "cookie-others" | "cookie-reveal" | "cookie-remove" => {
                return self.act_on_cookies(name, at);
            }
            "cookies-clear" => return self.clear_cookies(),
            "stop-stream" => return self.stop_stream(),
            "stream-newest" => return self.follow_stream(),
            _ => return self.act_on_captures(name, at) || self.act_on_rows(name, at),
        }
        true
    }

    /// The buttons of the rows of the tables.
    pub(super) fn act_on_rows(&self, name: &str, at: usize) -> bool {
        match name {
            "params:toggle" => self.change(|d| params::toggle(&mut d.request, at)),
            "params:remove" => self.change(|d| params::remove(&mut d.request, at)),
            "headers:toggle" => self.toggle_header(at),
            "headers:remove" => self.change(|d| {
                if at < d.request.headers.len() {
                    d.request.headers.remove(at);
                }
            }),
            "form:toggle" => self.change(|d| body::toggle_row(&mut d.request.body, at)),
            "form:remove" => self.change(|d| body::remove_row(&mut d.request.body, at)),
            "form:add-file" => self.change(|d| body::add_file_row(&mut d.request.body)),
            "form:choose" => self.choose_row_file(Some(at)),
            "file-choose" => self.choose_row_file(None),
            _ => return false,
        }
        true
    }

    /// Changes the shown request.
    pub(crate) fn change(&self, work: impl FnOnce(&mut Draft)) {
        {
            let mut state = self.state.borrow_mut();
            let tab = state.tab();
            work(&mut tab.draft);
            tab.draft.unsaved = match (&tab.draft.path, &tab.base) {
                (None, _) => !tab.draft.is_pristine(),
                // certificate and proxy settings are not part of the file
                (Some(_), Some(base)) => tab.draft.request != *base,
                (Some(_), None) => true,
            };
            // editing keeps a preview tab
            tab.draft.preview &= !tab.draft.unsaved;
        }
        self.keep_tab_local();
    }

    pub(super) fn toggle_header(&self, at: usize) {
        let own = self.state.borrow().current().draft.request.headers.len();
        if at < own {
            self.change(|d| d.request.headers[at].enabled ^= true);
            return;
        }
        // an automatic row, by the order `sync` showed them
        let row = self.automatic_rows().into_iter().nth(at - own - 1);
        if let Some(row) = row.filter(|row| row.removable) {
            self.change(|d| edit::skip_header(&mut d.request, &row.name, row.on));
        }
    }

    /// `Check certificates`: off for this request and the origin it goes to now.
    pub(crate) fn toggle_checking(&self) {
        let scope = self.scope();
        let Some(origin) = origin(&self.state.borrow().current().draft.request, &scope) else {
            return;
        };
        self.change(|draft| {
            let off = &mut draft.local.certificate_off;
            if !off.remove(&origin) {
                off.insert(origin.clone());
            }
        });
    }
}
