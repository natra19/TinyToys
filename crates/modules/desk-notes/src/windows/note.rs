//! One note window: the editor state, the two views and what the engine may change.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::{Rc, Weak};

use slint::winit_030::winit::keyboard::ModifiersState;
use slint::{ComponentHandle, ModelRc, Timer};
use tt_core::Appearance;
use tt_core::notes::place::Rect;
use tt_core::notes::{Editor, MAX_NOTE_BYTES, NoteColor, TooLarge, summary};
use tt_ui::{ToolWindow, apply_theme, create_tool_window};

use super::outbox::Outbox;
use super::popups::Popup;
use super::ui::{self, NoteState, NoteWindowUi, Tokens};
use super::{Guard, NoteEvent, NoteView, native, rows};

mod actions;
mod frame;
mod wire;

pub(in crate::windows) use wire::FORMATS;

/// A note window. Dropping it destroys the window.
pub struct NoteWindow {
    pub(super) inner: Rc<Inner>,
}

pub(super) struct Inner {
    pub(super) ui: NoteWindowUi,
    pub(super) outbox: Rc<Outbox<NoteEvent>>,
    editor: RefCell<Editor>,
    lines: Rc<rows::Lines>,
    /// Physical, of the note when not rolled up.
    rect: Cell<Rect>,
    /// Where the window was last put or seen, so that our own moves are not reported.
    seen: Cell<Rect>,
    pub(super) popup: RefCell<Option<Popup>>,
    pub(super) appearance: RefCell<Appearance>,
    /// The note or one of its menus has the keyboard.
    focused: Cell<bool>,
    /// What an input method is composing; the text field does not hold it yet.
    pub(super) composing: RefCell<String>,
    /// A change was refused as too large, and none has been taken since.
    pub(super) refused: Cell<bool>,
    /// The key being handled is one that is held down.
    pub(super) repeating: Cell<bool>,
    /// The modifiers, for keys read below Slint.
    pub(super) held: Cell<ModifiersState>,
    move_timer: Timer,
    pause_timer: Timer,
    this: Weak<Inner>,
}

fn state_of(editing: bool) -> NoteState {
    if editing {
        NoteState::Editing
    } else {
        NoteState::Reading
    }
}

/// A note keeps its colour, so everything on it is drawn for light paper in the dark theme
/// too. A contrast theme is the user's own choice of colours and stays.
fn on_paper(appearance: &Appearance) -> Appearance {
    Appearance {
        dark: appearance.dark && appearance.high_contrast.is_some(),
        ..*appearance
    }
}

impl NoteWindow {
    pub fn open(
        view: NoteView,
        appearance: &Appearance,
        guard: Guard,
        on_event: impl Fn(NoteEvent) + 'static,
    ) -> Result<Self, slint::PlatformError> {
        let kind = if view.activate {
            ToolWindow::Active
        } else {
            ToolWindow::Inactive
        };
        let ui = create_tool_window(kind, NoteWindowUi::new)?;
        let appearance = on_paper(appearance);
        // before the first frame, so that it is never drawn in the wrong theme
        apply_theme!(&ui, &appearance);
        let lines = Rc::new(rows::Lines::default());
        ui.set_lines(ModelRc::from(lines.clone()));
        let inner = Rc::new_cyclic(|this| Inner {
            ui,
            outbox: Outbox::new(guard, on_event),
            editor: RefCell::new(Editor::new(view.text.clone())),
            lines,
            rect: Cell::new(view.rect),
            seen: Cell::new(view.rect),
            popup: RefCell::new(None),
            appearance: RefCell::new(appearance),
            focused: Cell::new(false),
            composing: RefCell::default(),
            refused: Cell::new(false),
            repeating: Cell::new(false),
            held: Cell::default(),
            move_timer: Timer::default(),
            pause_timer: Timer::default(),
            this: this.clone(),
        });
        inner.fill(&view);
        inner.wire();
        inner.present(view.activate)?;
        let window = Self { inner };
        window.try_draw()?;
        Ok(window)
    }

    /// Lays the note out and draws it once, here, where a panic can be contained: from the
    /// event loop it would stop the app. On a panic the window is dropped.
    fn try_draw(&self) -> Result<(), slint::PlatformError> {
        let window = self.inner.ui.window();
        // no picture (some backends give none) is not a failure
        catch_unwind(AssertUnwindSafe(|| drop(window.take_snapshot())))
            .map_err(|_| "the note cannot be drawn".into())
    }

    /// The editor's text as the user sees it, with what an input method is still composing.
    /// Events may be on their way, so read it before dropping the window.
    pub fn text(&self) -> String {
        self.inner.current_text()
    }

    /// New text from outside, such as a reload: the undo history starts again.
    pub fn set_text(&self, text: &str) {
        self.inner.editor.borrow_mut().reset(text);
        self.inner.show_text();
    }

    pub fn set_color(&self, color: NoteColor) {
        self.inner.ui.set_note_color(ui_color(color));
        self.inner.dress_later();
    }

    pub fn set_text_size(&self, size: u8) {
        self.inner.ui.set_text_size(size.into());
    }

    pub fn set_pinned(&self, pinned: bool) {
        self.inner.pin(pinned);
    }

    pub fn set_rolled(&self, rolled: bool) {
        self.inner.roll(rolled);
    }

    pub fn set_not_saved(&self, not_saved: bool) {
        self.inner.ui.set_not_saved(not_saved);
    }

    pub fn set_rect(&self, rect: Rect) {
        self.inner.rect.set(rect);
        self.inner.apply_rect();
    }

    pub fn set_appearance(&self, appearance: &Appearance) {
        let appearance = on_paper(appearance);
        *self.inner.appearance.borrow_mut() = appearance;
        apply_theme!(&self.inner.ui, &appearance);
        self.inner.close_popup();
        self.inner.dress_later();
    }

    /// Brings the note to the front; right after [`open`](NoteWindow::open), once the native
    /// window is there.
    pub fn focus(&self) {
        if native::handle(self.inner.ui.window()).is_some() {
            native::activate(self.inner.ui.window());
        } else {
            native::when_made(self.inner.ui.clone_strong(), |ui, _| {
                native::activate(ui.window());
            });
        }
    }

    /// The answer to [`NoteEvent::PasteWanted`]; replaces the selection.
    pub fn insert_text(&self, text: &str) -> Result<(), TooLarge> {
        self.inner.insert(text)
    }

    pub fn window_id(&self) -> Option<isize> {
        native::handle(self.inner.ui.window())
    }
}

impl Drop for NoteWindow {
    fn drop(&mut self) {
        self.inner.outbox.close();
        self.inner.close_popup();
        tt_ui::release_modifiers(self.inner.ui.window());
        // a shown window stays alive without its handle: hiding destroys it
        if let Err(error) = self.inner.ui.hide() {
            tracing::warn!(%error, "a note window was not closed");
        }
    }
}

pub(super) fn ui_color(color: NoteColor) -> ui::NoteColor {
    match color {
        NoteColor::Straw => ui::NoteColor::Straw,
        NoteColor::Clay => ui::NoteColor::Clay,
        NoteColor::Sage => ui::NoteColor::Sage,
        NoteColor::Mist => ui::NoteColor::Mist,
        NoteColor::Lilac => ui::NoteColor::Lilac,
        NoteColor::Paper => ui::NoteColor::Paper,
    }
}

impl Inner {
    pub(super) fn this(&self) -> Weak<Inner> {
        self.this.clone()
    }

    fn fill(&self, view: &NoteView) {
        let ui = &self.ui;
        ui.set_note_color(ui_color(view.color));
        ui.set_text_size(view.text_size.into());
        ui.set_pinned(view.pinned);
        ui.set_rolled(view.rolled);
        ui.set_not_saved(view.not_saved);
        ui.set_state(state_of(view.editing));
        self.show_text();
    }

    pub(super) fn editing(&self) -> bool {
        self.ui.get_state() == NoteState::Editing
    }

    fn current_text(&self) -> String {
        self.sync_selection();
        let editor = self.editor.borrow();
        let mut text = editor.text().to_owned();
        let composing = self.composing.borrow();
        let fits = text.len() + composing.len() <= MAX_NOTE_BYTES;
        if self.editing() && !composing.is_empty() && fits {
            let mut at = editor.selection().1.min(text.len());
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            text.insert_str(at, &composing);
        }
        text
    }

    /// Puts the editor's text and selection into whichever view is shown.
    fn show_text(&self) {
        let editor = self.editor.borrow();
        let text = editor.text();
        self.ui.set_empty(text.is_empty());
        let summary = summary(text);
        self.ui.set_title_text(summary.title.into());
        self.ui.set_progress(
            summary
                .progress
                .map_or_else(String::new, |(done, total)| format!("{done}/{total}"))
                .into(),
        );
        if self.editing() {
            self.ui.set_source(text.into());
            let (anchor, cursor) = editor.selection();
            self.ui.invoke_select(anchor as i32, cursor as i32);
        } else {
            self.lines.update(text);
        }
    }

    /// Switches to the source with the caret at `caret`, or at the end.
    pub(super) fn start_editing(&self, caret: Option<usize>) {
        if self.ui.get_rolled() {
            return;
        }
        {
            let mut editor = self.editor.borrow_mut();
            let at = caret.unwrap_or(editor.text().len());
            editor.select(at, at);
        }
        let was = self.editing();
        self.ui.set_state(NoteState::Editing);
        self.show_text();
        self.ui.invoke_focus_editor();
        if !was {
            self.outbox.send(NoteEvent::Editing(true));
        }
    }

    pub(super) fn stop_editing(&self) {
        if !self.editing() {
            return;
        }
        self.sync_selection();
        self.composing.borrow_mut().clear();
        self.editor.borrow_mut().break_undo();
        self.ui.set_state(NoteState::Reading);
        self.show_text();
        self.ui.invoke_focus_reading();
        self.outbox.send(NoteEvent::Editing(false));
    }
}
