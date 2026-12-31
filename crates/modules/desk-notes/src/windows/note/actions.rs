//! What keys, buttons and menus do with the text and the look of a note.

use std::time::Duration;

use slint::{ComponentHandle, TimerMode};
use tt_core::notes::{Format, MAX_TEXT_SIZE, MIN_TEXT_SIZE, NoteColor, TooLarge};

use super::{Inner, ui_color};
use crate::windows::keys::{Command, Held, command};
use crate::windows::{NoteEvent, rows};

/// Typing that pauses this long starts a new undo step.
const PAUSE: Duration = Duration::from_millis(700);

impl Inner {
    /// Tells the editor where the caret is, which the text field alone knows.
    pub(in crate::windows) fn sync_selection(&self) {
        if !self.editing() {
            return;
        }
        let at = |offset: i32| usize::try_from(offset).unwrap_or(0);
        self.editor
            .borrow_mut()
            .select(at(self.ui.get_anchor()), at(self.ui.get_cursor()));
    }

    /// The user changed the text field.
    pub(in crate::windows) fn typed(&self) {
        let at = |offset: i32| usize::try_from(offset).unwrap_or(0);
        let text = self.ui.get_source();
        let (anchor, cursor) = (at(self.ui.get_anchor()), at(self.ui.get_cursor()));
        let before = self.editor.borrow().text().len();
        let taken = self
            .editor
            .borrow_mut()
            .changed_by_ui(&text, anchor, cursor);
        if taken.is_err() {
            tracing::info!(bytes = before, "a note is full");
            self.show_text();
            self.refuse();
            return;
        }
        self.refused.set(false);
        self.ui.set_empty(text.is_empty());
        self.outbox
            .send(NoteEvent::TextChanged(text.as_str().to_owned()));
        let this = self.this.clone();
        self.pause_timer
            .start(TimerMode::SingleShot, PAUSE, move || {
                if let Some(inner) = this.upgrade() {
                    inner.editor.borrow_mut().break_undo();
                }
            });
    }

    /// Runs an editor action, then shows and reports its result.
    fn edit<T>(&self, run: impl FnOnce(&mut tt_core::notes::Editor) -> T) -> T {
        self.sync_selection();
        let (result, changed) = {
            let mut editor = self.editor.borrow_mut();
            let before = editor.text().to_owned();
            let result = run(&mut editor);
            let changed = (editor.text() != before).then(|| editor.text().to_owned());
            (result, changed)
        };
        self.show_text();
        if let Some(text) = changed {
            self.refused.set(false);
            self.outbox.send(NoteEvent::TextChanged(text));
        }
        result
    }

    /// Says that a change was too large: once for each attempt, so a held key says it once.
    fn refuse(&self) {
        if !(self.refused.replace(true) && self.repeating.get()) {
            self.outbox.send(NoteEvent::TooLarge);
        }
    }

    /// A paste; the caller of [`NoteWindow::insert_text`](crate::windows::NoteWindow) reports
    /// a refusal itself.
    pub(in crate::windows) fn insert(&self, text: &str) -> Result<(), TooLarge> {
        let taken = self.edit(|editor| editor.insert(text));
        self.refused.set(taken.is_err());
        taken
    }

    /// A formatting button or menu row: always a new attempt.
    pub(in crate::windows) fn click_format(&self, format: Format) {
        self.repeating.set(false);
        self.format(format);
    }

    pub(in crate::windows) fn format(&self, format: Format) {
        if self.edit(|editor| editor.apply(format)).is_err() {
            self.refuse();
        }
        self.ui.invoke_focus_editor();
    }

    pub(in crate::windows) fn toggle(&self, line: usize) {
        self.edit(|editor| editor.toggle_check(line));
    }

    pub(in crate::windows) fn edit_line(&self, line: usize) {
        let end = rows::line_end(self.editor.borrow().text(), line);
        self.start_editing(Some(end));
    }

    /// True when the key is used up.
    pub(in crate::windows) fn key(&self, text: &str, held: Held, in_editor: bool) -> bool {
        // before the text field moves the caret or inserts: an undo step starts from here
        if in_editor {
            self.sync_selection();
        }
        match command(text, held, in_editor, self.editing()) {
            Some(command) => {
                self.run(command);
                true
            }
            None => false,
        }
    }

    pub(in crate::windows) fn run(&self, command: Command) {
        match command {
            Command::Format(format) => self.format(format),
            Command::Undo => {
                self.edit(|editor| editor.undo());
            }
            Command::Redo => {
                self.edit(|editor| editor.redo());
            }
            Command::Enter => {
                if self.edit(|editor| editor.enter()).is_err() {
                    self.refuse();
                }
            }
            Command::LineBreak => {
                if self.edit(|editor| editor.insert("\n")).is_err() {
                    self.refuse();
                }
            }
            Command::Edit => self.start_editing(None),
            Command::Escape if self.editing() => self.stop_editing(),
            Command::Escape => self.outbox.send(NoteEvent::EscapeToPrevious),
            // a held Ctrl+V into a full note asks only once
            Command::Paste if self.repeating.get() && self.refused.get() => {}
            Command::Paste => self.outbox.send(NoteEvent::PasteWanted),
            Command::New => self.outbox.send(NoteEvent::New),
            Command::Close => self.outbox.send(NoteEvent::Close),
            Command::Delete => self.outbox.send(NoteEvent::Delete),
            Command::AllNotes => self.outbox.send(NoteEvent::AllNotes),
            Command::Pin => self.toggle_pin(),
            Command::Bigger => self.step_text_size(1),
            Command::Smaller => self.step_text_size(-1),
        }
    }

    pub(in crate::windows) fn step_text_size(&self, by: i32) {
        let old = self.ui.get_text_size();
        let new = (old + by).clamp(MIN_TEXT_SIZE.into(), MAX_TEXT_SIZE.into());
        if new == old {
            return;
        }
        self.ui.set_text_size(new);
        self.outbox.send(NoteEvent::TextSize(
            u8::try_from(new).unwrap_or(MIN_TEXT_SIZE),
        ));
    }

    pub(in crate::windows) fn choose_color(&self, color: NoteColor) {
        self.ui.set_note_color(ui_color(color));
        self.dress_later();
        self.outbox.send(NoteEvent::Color(color));
    }

    pub(in crate::windows) fn toggle_pin(&self) {
        let pinned = !self.ui.get_pinned();
        self.pin(pinned);
        self.outbox.send(NoteEvent::Pin(pinned));
    }

    pub(in crate::windows) fn pin(&self, pinned: bool) {
        self.ui.set_pinned(pinned);
        self.dress_later();
    }

    pub(in crate::windows) fn toggle_roll(&self) {
        let rolled = !self.ui.get_rolled();
        self.roll(rolled);
        self.outbox.send(NoteEvent::Roll(rolled));
    }

    pub(in crate::windows) fn roll(&self, rolled: bool) {
        if rolled == self.ui.get_rolled() {
            return;
        }
        self.stop_editing();
        self.ui.set_rolled(rolled);
        self.show_text();
        self.apply_rect_later();
    }

    /// The position of a menu button, as logical pixels from the window's left edge.
    pub(in crate::windows) fn window_scale(&self) -> f32 {
        self.ui.window().scale_factor()
    }
}
