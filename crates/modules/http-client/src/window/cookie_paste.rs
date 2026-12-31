//! `Paste cookies`: a text box, a live preview of what was understood, and `For` which host.

use slint::{ComponentHandle, ModelRc, VecModel};
use tt_http::cookies::paste::{Pasted, read};

use super::Inner;
use super::state::Dialog;
use crate::adapters::now_ms;
use crate::cookies;
use crate::request::prepare::address;
use crate::trust::text;
use crate::ui::{CookieData, CookiePreview};

/// The dialog. Holds cookie values: never print it.
#[derive(Default)]
pub(crate) struct CookiePaste {
    pub(crate) text: String,
    pub(crate) host: String,
    /// The text is on screen, after `Show input`. Else only a count of it is.
    pub(crate) shown: bool,
    /// Grows when a paste hid it again, so that the hidden area takes the keyboard.
    pub(crate) hidden_again: i32,
}

/// Rows of the preview beyond this are counted only.
const SHOWN: usize = 100;

impl Inner {
    pub(crate) fn open_cookie_paste(&self, text: String) {
        let scope = self.scope();
        let request = self.state.borrow().current().draft.request.clone();
        let host = address(&request, &scope).map_or_else(String::new, |url| url.origin().host);
        let form = CookiePaste {
            text,
            host,
            ..CookiePaste::default()
        };
        self.state.borrow_mut().dialog = Dialog::Cookies(Box::new(form));
    }

    pub(crate) fn cookie_paste_typed(&self, field: &str, typed: &str) {
        if let Dialog::Cookies(form) = &mut self.state.borrow_mut().dialog {
            match field {
                "cookie-paste" => typed.clone_into(&mut form.text),
                _ => typed.clone_into(&mut form.host),
            }
        }
    }

    /// `Show input`, and hiding it again.
    pub(crate) fn show_cookie_input(&self, shown: bool) -> bool {
        if let Dialog::Cookies(form) = &mut self.state.borrow_mut().dialog {
            form.shown = shown;
        }
        true
    }

    /// A paste landed in the dialog. `false`: it is hidden, so the field gets no answer.
    pub(crate) fn cookie_pasted(&self, text: &str) -> bool {
        if let Dialog::Cookies(form) = &mut self.state.borrow_mut().dialog {
            text.clone_into(&mut form.text);
            if form.shown {
                form.shown = false;
                form.hidden_again += 1;
            }
        }
        self.sync();
        false
    }

    /// `Add`: what the preview shows goes into the jar.
    pub(crate) fn add_cookies(&self) -> bool {
        let pasted = match &self.state.borrow().dialog {
            Dialog::Cookies(form) => read(&form.text, &form.host, now_ms() / 1000),
            _ => return false,
        };
        if pasted.cookies.is_empty() {
            return true;
        }
        let key = cookies::key_of(&self.scope());
        let count = pasted.cookies.len();
        {
            let mut kept = self.local.lock();
            let jars = kept.jars_of(&key);
            for cookie in pasted.cookies {
                jars.put(&key, cookie, now_ms() / 1000);
            }
        }
        self.save_cookies();
        self.close_dialog();
        self.toast(&match count {
            1 => "1 cookie added".to_owned(),
            n => format!("{n} cookies added"),
        });
        true
    }

    pub(crate) fn sync_cookie_paste(&self, form: &CookiePaste) {
        let data = self.ui.global::<CookieData<'_>>();
        // while hidden the window never holds the text where it could be drawn or read out
        let text = if form.shown { form.text.as_str() } else { "" };
        data.set_paste_text(text.into());
        data.set_paste_shown(form.shown);
        data.set_paste_rehidden(form.hidden_again);
        data.set_paste_host(form.host.as_str().into());
        let Pasted { cookies, problems } = read(&form.text, &form.host, now_ms() / 1000);
        let key = cookies::key_of(&self.scope());
        let mut rows = Vec::new();
        {
            let mut kept = self.local.lock();
            let jars = kept.jars_of(&key);
            for cookie in cookies.iter().take(SHOWN) {
                let dot = if cookie.host_only { "" } else { "." };
                let place = format!("{dot}{}{}", cookie.domain, cookie.path);
                rows.push(CookiePreview {
                    name: text::shown(&cookie.name, 80).into(),
                    place: text::shown(&place, 120).into(),
                    note: if jars.holds(&key, cookie) {
                        "Replaces the one there"
                    } else {
                        "New"
                    }
                    .into(),
                    problem: false,
                });
            }
        }
        rows.extend(problems.iter().map(|problem| CookiePreview {
            name: text::shown(problem, 200).into(),
            problem: true,
            ..CookiePreview::default()
        }));
        data.set_paste_count(match (form.text.trim().is_empty(), cookies.len()) {
            (true, _) => "Paste here · values stay hidden".into(),
            (false, 0) => "Nothing detected · values hidden".into(),
            (false, 1) => "1 cookie detected · values hidden".into(),
            (false, n) => format!("{n} cookies detected · values hidden").into(),
        });
        data.set_add_label(match cookies.len() {
            0 => "Add cookies".into(),
            1 => "Add 1 cookie".into(),
            n => format!("Add {n} cookies").into(),
        });
        data.set_can_add(!cookies.is_empty());
        data.set_preview(ModelRc::new(VecModel::from(rows)));
    }
}
