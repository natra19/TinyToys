//! The keys of the body editor, which answers at once: what the key does, and the history.

use tt_http::model::Body;

use super::Inner;
use crate::request::typing::{Key, Language, typing};
use crate::request::undo::History;
use crate::ui::TypingEdit;

fn key_of(name: &str) -> Option<Key> {
    match name {
        "return" => Some(Key::Return),
        "tab" => Some(Key::Tab),
        "backtab" => Some(Key::Backtab),
        "backspace" => Some(Key::Backspace),
        _ => {
            let mut chars = name.chars();
            let c = chars.next()?;
            chars.next().is_none().then_some(Key::Char(c))
        }
    }
}

/// `text` is what the editor is to hold, `anchor` and `caret` its selection.
fn edit(text: &str, anchor: usize, caret: usize) -> TypingEdit {
    let at = |v: usize| i32::try_from(v).unwrap_or(0);
    TypingEdit {
        handled: true,
        text: text.into(),
        anchor: at(anchor),
        caret: at(caret),
    }
}

impl Inner {
    /// `name`: a key, `undo`, `redo`, or `typed` and `set` that only tell the history.
    pub(crate) fn typing_key(
        &self,
        field: &str,
        text: &str,
        anchor: i32,
        caret: i32,
        name: &str,
    ) -> TypingEdit {
        let at = |v: i32| usize::try_from(v).unwrap_or(0);
        let mut state = self.state.borrow_mut();
        let tab = state.tab();
        let body = &tab.draft.request.body;
        let language = match body {
            _ if field == "gql-vars" => Language::Json,
            Body::Json(_) => Language::Json,
            Body::Xml(_) => Language::Xml,
            Body::Graphql { .. } => Language::Graphql,
            _ => Language::Text,
        };
        let slot = format!("{:?}:{field}", std::mem::discriminant(body));
        let history = tab.typing.entry(slot).or_insert_with(|| History::new(text));
        match name {
            "typed" | "set" => history.note(text, name == "typed"),
            "undo" | "redo" => {
                let step = if name == "undo" {
                    history.undo()
                } else {
                    history.redo()
                };
                // with nothing to take back the key is still ours
                return match step {
                    Some((text, caret)) => edit(&text, caret, caret),
                    None => edit(text, at(anchor), at(caret)),
                };
            }
            _ => {
                let change =
                    key_of(name).and_then(|key| typing(text, at(anchor), at(caret), key, language));
                if let Some(change) = change {
                    let after = change.applied(text);
                    history.note(text, false);
                    history.note(&after, false);
                    return edit(&after, change.anchor, change.caret);
                }
            }
        }
        TypingEdit::default()
    }
}
