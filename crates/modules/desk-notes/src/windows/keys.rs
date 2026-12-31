//! Which keys a note takes. Everything else stays with the text field or the focus chain, so
//! that typing, IMEs and Tab work as usual. Slint's own undo and paste are never reached: their
//! keys are all taken here.

use slint::SharedString;
use slint::platform::Key;
use tt_core::notes::Format;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Command {
    Format(Format),
    Undo,
    Redo,
    New,
    Close,
    Delete,
    Pin,
    AllNotes,
    Bigger,
    Smaller,
    Paste,
    /// Enter in the editor: continues or ends a list.
    Enter,
    /// Shift+Enter: a bare line break.
    LineBreak,
    /// Enter in reading state.
    Edit,
    Escape,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Held {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// `in_editor`: the key went to the text field. `editing`: the note shows the source.
pub(super) fn command(text: &str, held: Held, in_editor: bool, editing: bool) -> Option<Command> {
    let is = |key: Key| text == SharedString::from(key).as_str();
    // AltGr is Ctrl+Alt and types. Slint's paste and undo look at Ctrl and Shift only, so
    // with Alt held too their letters must still be taken here; a real AltGr character differs
    // from the letter.
    let slint_would =
        held.ctrl && !held.shift && matches!(text.to_lowercase().as_str(), "v" | "z" | "y");
    if held.alt && !slint_would {
        return None;
    }
    if is(Key::Escape) {
        return Some(Command::Escape);
    }
    if is(Key::Insert) && held.shift && !held.ctrl {
        return editing.then_some(Command::Paste);
    }
    if is(Key::Return) && !held.ctrl {
        return match (editing, in_editor) {
            (true, true) if held.shift => Some(Command::LineBreak),
            (true, true) => Some(Command::Enter),
            (false, _) => Some(Command::Edit),
            _ => None,
        };
    }
    if !held.ctrl {
        return None;
    }
    let key = text.to_lowercase();
    let format = |format| editing.then_some(Command::Format(format));
    if held.shift {
        // Slint reports the shifted character: & and * on a US keyboard
        return match key.as_str() {
            "x" => format(Format::Strikethrough),
            "h" => format(Format::Heading),
            "8" | "*" => format(Format::Bulleted),
            "7" | "&" => format(Format::Numbered),
            "c" => format(Format::Checklist),
            "t" => Some(Command::Pin),
            "z" => Some(Command::Redo),
            "+" => Some(Command::Bigger),
            "_" => Some(Command::Smaller),
            // paste as plain text elsewhere; here every paste is plain
            "v" => editing.then_some(Command::Paste),
            _ => None,
        };
    }
    match key.as_str() {
        "b" => format(Format::Bold),
        "i" => format(Format::Italic),
        "k" => format(Format::Link),
        "e" => format(Format::Code),
        "v" => editing.then_some(Command::Paste),
        "z" => Some(Command::Undo),
        "y" => Some(Command::Redo),
        "n" => Some(Command::New),
        "w" => Some(Command::Close),
        "d" => Some(Command::Delete),
        "f" => Some(Command::AllNotes),
        "=" | "+" => Some(Command::Bigger),
        "-" => Some(Command::Smaller),
        _ => None,
    }
}
