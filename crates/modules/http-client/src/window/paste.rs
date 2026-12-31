//! Every paste of the window. The clipboard is read off the UI thread, private content is
//! dropped where it is read, and only then does text reach a field or the cURL reader.

use tt_http::cookies::paste::looks_like_cookies;

use super::Inner;
use super::desktop::Clip;
use super::state::Paste;
use crate::request::curl::import;
use crate::request::edit;
use crate::request::prepare::Scope;

const PRIVATE: &str = "Private content isn't shown here.";

/// `text` with the selection replaced, and the caret behind what was put in.
fn replaced(text: &str, anchor: usize, caret: usize, insert: &str) -> (String, usize) {
    let boundary = |at: usize| {
        let mut at = at.min(text.len());
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    let (from, to) = (boundary(anchor.min(caret)), boundary(anchor.max(caret)));
    let out = format!("{}{insert}{}", &text[..from], &text[to..]);
    (out, from + insert.len())
}

impl Inner {
    pub(crate) fn paste_requested(&self, field: &str, text: &str, anchor: i32, caret: i32) {
        let at = |v: i32| usize::try_from(v).unwrap_or(0);
        let (anchor, caret) = (at(anchor), at(caret));
        let token = self.number();
        let mut state = self.state.borrow_mut();
        let tab = state.current().key;
        state.paste = Some(Paste {
            token,
            tab,
            field: field.to_owned(),
            text: text.to_owned(),
            anchor,
            caret,
        });
        drop(state);
        self.services.desktop.read_clipboard(token);
    }

    pub(crate) fn pasted(&self, token: u64, clip: Clip) {
        let wanted = {
            let mut state = self.state.borrow_mut();
            let asked = state.paste.take_if(|p| p.token == token);
            // the answer is for the tab it was asked in
            asked.filter(|p| p.tab == state.current().key)
        };
        let Some(paste) = wanted else {
            return;
        };
        let text = match clip {
            Clip::Text(text) => text,
            Clip::Private => return self.toast(PRIVATE),
            Clip::Failed => return self.toast("Couldn't paste. Try again."),
            Clip::TooLarge => return self.toast("That's too large to paste."),
            Clip::Empty => return,
        };
        let command =
            matches!(paste.field.as_str(), "url" | "paste-curl") && Self::is_command(&text);
        if command {
            return self.import_command(&text);
        }
        if paste.field.starts_with("cookie:") && looks_like_cookies(&text) {
            self.open_cookie_paste(text.replace("\r\n", "\n"));
            self.sync();
            return;
        }
        let insert = match paste.field.as_str() {
            "paste-curl" => {
                self.state
                    .borrow_mut()
                    .tab()
                    .say("This is not a cURL command.", true);
                self.sync();
                return;
            }
            "body" | "gql-vars" | "import-curl" | "cookie-paste" => text.replace("\r\n", "\n"),
            _ => text
                .trim_end_matches(['\r', '\n'])
                .replace(['\r', '\n'], " "),
        };
        let (text, caret) = replaced(&paste.text, paste.anchor, paste.caret, &insert);
        if paste.field == "cookie-paste" {
            self.cookie_pasted(&text);
            return;
        }
        self.put(&paste.field, text, caret);
    }

    /// The new text of a field: into the state, and into the field with its caret.
    fn put(&self, field: &str, text: String, caret: usize) {
        self.edited(field, &text);
        // above the editor's limit the body is shown read-only
        if field == "body" && text.len() > edit::MAX_EDITED {
            return;
        }
        self.answer_paste(field, &text, caret);
    }

    /// A pasted command fills an untouched tab, else a new one.
    pub(super) fn import_command(&self, text: &str) {
        let imported = match import(text, &Scope::default()) {
            Ok(imported) => imported,
            Err(reason) => {
                self.state.borrow_mut().tab().say(reason, true);
                self.sync();
                return;
            }
        };
        let pristine = self.state.borrow().current().draft.is_pristine();
        if !pristine {
            let before = self.state.borrow().tabs.len();
            self.new_tab(crate::request::Draft::default());
            if self.state.borrow().tabs.len() == before {
                self.sync();
                return;
            }
        }
        {
            let mut state = self.state.borrow_mut();
            let tab = state.tab();
            tab.draft = imported.draft;
            tab.say(imported.note, true);
        }
        self.save_tabs();
        self.validate_later();
        self.sync();
    }
}
