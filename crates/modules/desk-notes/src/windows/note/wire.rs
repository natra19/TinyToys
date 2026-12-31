//! The callbacks of the note component.

use slint::{CloseRequestResponse, ComponentHandle};
use tt_core::notes::Format;

use super::Inner;
use crate::windows::keys::Held;
use crate::windows::{NoteEvent, native};

/// The toolbar's buttons, in order.
pub(in crate::windows) const FORMATS: [(Format, &str, &str, &str); 9] = [
    (Format::Bold, "bold", "Bold", "Ctrl+B"),
    (Format::Italic, "italic", "Italic", "Ctrl+I"),
    (
        Format::Strikethrough,
        "strikethrough",
        "Strikethrough",
        "Ctrl+Shift+X",
    ),
    (Format::Heading, "heading", "Heading", "Ctrl+Shift+H"),
    (
        Format::Bulleted,
        "bulleted",
        "Bulleted list",
        "Ctrl+Shift+8",
    ),
    (
        Format::Numbered,
        "numbered",
        "Numbered list",
        "Ctrl+Shift+7",
    ),
    (Format::Checklist, "checklist", "Checklist", "Ctrl+Shift+C"),
    (Format::Link, "link", "Link", "Ctrl+K"),
    (Format::Code, "code", "Inline code", "Ctrl+E"),
];

fn index(at: i32) -> usize {
    usize::try_from(at).unwrap_or(usize::MAX)
}

impl Inner {
    /// Every callback finds the note again and runs behind the guard.
    fn guarded(&self) -> impl Fn(&dyn Fn(&Inner)) + Clone + 'static {
        let this = self.this.clone();
        move |run: &dyn Fn(&Inner)| {
            if let Some(inner) = this.upgrade() {
                inner.outbox.run(|| run(&inner));
            }
        }
    }

    pub(super) fn wire(&self) {
        self.wire_text();
        self.wire_strip();
        self.wire_keys();
    }

    fn wire_text(&self) {
        let (ui, with) = (&self.ui, self.guarded());
        let w = with.clone();
        ui.on_edit_line(move |at| w(&|n| n.edit_line(index(at))));
        let w = with.clone();
        ui.on_edit_end(move || w(&|n| n.start_editing(None)));
        let w = with.clone();
        ui.on_toggle(move |at| w(&|n| n.toggle(index(at))));
        let w = with.clone();
        ui.on_link(move |url| w(&|n| n.outbox.send(NoteEvent::OpenLink(url.to_string()))));
        let w = with.clone();
        ui.on_edited(move || w(&Inner::typed));
        let w = with.clone();
        ui.on_more_format(move |x, shown| w(&|n| n.open_overflow(x, index(shown))));
        let w = with.clone();
        ui.on_format(move |at| {
            w(&|n| {
                if let Some(format) = FORMATS.get(index(at)) {
                    n.click_format(format.0);
                }
            });
        });
    }

    fn wire_strip(&self) {
        let (ui, with) = (&self.ui, self.guarded());
        let w = with.clone();
        ui.on_drag(move || w(&|n| native::drag(n.ui.window())));
        let w = with.clone();
        ui.on_roll(move || w(&Inner::toggle_roll));
        let w = with.clone();
        ui.on_pin(move || w(&Inner::toggle_pin));
        let w = with.clone();
        ui.on_dismiss(move || w(&|n| n.outbox.send(NoteEvent::Close)));
        let w = with.clone();
        ui.on_color_menu(move |x| w(&|n| n.open_picker(x)));
        let w = with.clone();
        ui.on_more_menu(move |x| w(&|n| n.open_more(x)));
    }

    fn wire_keys(&self) {
        let ui = &self.ui;
        let this = self.this.clone();
        ui.on_key(move |event, in_editor| {
            let mut used = false;
            if let Some(inner) = this.upgrade() {
                let held = Held {
                    ctrl: event.modifiers.control,
                    shift: event.modifiers.shift,
                    alt: event.modifiers.alt,
                };
                inner.repeating.set(event.repeat);
                inner
                    .outbox
                    .run(|| used = inner.key(&event.text, held, in_editor));
            }
            used
        });
        let this = self.this.clone();
        ui.window().on_close_requested(move || {
            if let Some(inner) = this.upgrade() {
                inner.outbox.send(NoteEvent::Close);
            }
            // the engine drops the window
            CloseRequestResponse::KeepWindowShown
        });
    }
}
