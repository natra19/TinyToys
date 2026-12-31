//! One input: the Input of Format, or Left or Right of Compare. Up to 200 KB it is typed in
//! the text box, which holds the text; above that the app holds it and the viewer shows it.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use slint::SharedString;

use super::shell::Shell;
use crate::jobs::Slot;
use crate::text::{Encoding, MAX_BYTES, TextError};
use crate::ui::{PaneState, ViewerEvent, ViewerView};
use crate::viewer::{Content, Document, Language, Side, Viewer};

/// Above this many bytes of UTF-8 the input is read-only.
pub(crate) const TYPED_LIMIT: usize = 200 * 1024;
/// The longest file name shown; the middle of a longer one is cut.
const NAME_CHARS: usize = 36;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneId {
    Input,
    Left,
    Right,
}

impl PaneId {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Input => "Input",
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }

    pub(crate) fn slot(self) -> Slot {
        match self {
            Self::Input => Slot::Input,
            Self::Left => Slot::Left,
            Self::Right => Slot::Right,
        }
    }
}

/// The properties of one `InputPane`.
pub(crate) trait PaneUi {
    fn state(&self) -> PaneState;
    fn set_state(&self, state: PaneState);
    fn text(&self) -> SharedString;
    fn set_text(&self, text: SharedString);
    /// The anchor and the caret, in bytes.
    fn selection(&self) -> (usize, usize);
    fn set_view(&self, view: ViewerView);
    /// Takes the keyboard off the input before it is replaced.
    fn hold_keyboard(&self);
}

/// Where held or typed text came from: the opened file, if any.
#[derive(Clone, Debug, Default)]
pub(crate) struct Source {
    pub(crate) name: Option<String>,
    pub(crate) encoding: Encoding,
}

impl Source {
    pub(crate) fn extension(&self) -> Option<&str> {
        let (stem, extension) = self.name.as_deref()?.rsplit_once('.')?;
        // `.config` is a name, not a stem and an extension
        Some(if stem.is_empty() { "" } else { extension })
    }
}

pub(crate) struct Pane {
    me: Weak<Pane>,
    id: PaneId,
    ui: Box<dyn PaneUi>,
    shell: Weak<Shell>,
    viewer: Viewer,
    /// The text while it is too large to type; `None`: the text box has it.
    held: RefCell<Option<Arc<str>>>,
    /// What the viewer shows of it, kept to free it off the UI thread.
    shown: RefCell<Option<Content>>,
    source: RefCell<Source>,
}

impl Pane {
    pub(crate) fn new(id: PaneId, ui: Box<dyn PaneUi>, shell: &Rc<Shell>) -> Rc<Self> {
        let pane = Rc::new_cyclic(|me| Self {
            me: me.clone(),
            id,
            ui,
            shell: shell.weak(),
            viewer: Viewer::new(id.title()),
            held: RefCell::default(),
            shown: RefCell::default(),
            source: RefCell::default(),
        });
        let (view, install) = (Rc::downgrade(&pane), Rc::downgrade(&pane));
        shell.wire_viewer(
            &pane.viewer,
            id as u8,
            move |_, shown| {
                if let Some(pane) = view.upgrade() {
                    pane.ui.set_view(shown);
                }
            },
            move |indexed| {
                if let Some(pane) = install.upgrade() {
                    pane.viewer.install(indexed);
                }
            },
        );
        pane.show_title();
        pane
    }

    pub(crate) fn text(&self) -> Arc<str> {
        match &*self.held.borrow() {
            Some(held) => held.clone(),
            None => self.ui.text().as_str().into(),
        }
    }

    pub(crate) fn len(&self) -> usize {
        match &*self.held.borrow() {
            Some(held) => held.len(),
            None => self.ui.text().len(),
        }
    }

    pub(crate) fn source(&self) -> Source {
        self.source.borrow().clone()
    }

    pub(crate) fn event(&self, event: ViewerEvent) -> bool {
        self.viewer.event(event)
    }

    /// Replaces everything, as Open file does.
    pub(crate) fn load(&self, text: String, source: Source) {
        *self.source.borrow_mut() = source;
        if text.len() > TYPED_LIMIT {
            self.hold(text.into());
        } else {
            let end = 0;
            self.type_text(text.into(), end, end);
        }
        self.show_title();
    }

    /// Puts pasted text at the caret; held content is replaced.
    pub(crate) fn paste(&self, pasted: &str) -> Result<(), TextError> {
        crate::text::check_size(pasted)?;
        if self.held.borrow().is_some() {
            self.load(pasted.to_owned(), Source::default());
            return Ok(());
        }
        let old = self.ui.text();
        let (anchor, caret) = self.ui.selection();
        let from = floor(&old, anchor.min(caret));
        let to = floor(&old, anchor.max(caret));
        let length = old.len() - (to - from) + pasted.len();
        if length > MAX_BYTES {
            return Err(TextError::TooLarge);
        }
        let new = [&old[..from], pasted, &old[to..]].concat();
        // nothing of the old text stays: nor does its file
        if from == 0 && to == old.len() {
            *self.source.borrow_mut() = Source::default();
            self.show_title();
        }
        if new.len() > TYPED_LIMIT {
            self.hold(new.into());
        } else {
            let at = from + pasted.len();
            self.type_text(new.into(), at, at);
        }
        Ok(())
    }

    /// The text box changed; past the limit its text is held.
    pub(crate) fn typed(&self) {
        // typing wins over a file still being read
        if let Some(shell) = self.shell.upgrade() {
            shell.jobs.cancel(self.id.slot());
        }
        let text = self.ui.text();
        if text.len() > TYPED_LIMIT {
            self.hold(text.as_str().into());
        }
    }

    pub(crate) fn clear(&self) {
        *self.source.borrow_mut() = Source::default();
        self.type_text(SharedString::new(), 0, 0);
        self.show_title();
    }

    /// Gives the input the keyboard.
    pub(crate) fn focus(&self) {
        let (anchor, caret) = self.ui.selection();
        self.select(anchor, caret);
    }

    pub(crate) fn select(&self, anchor: usize, caret: usize) {
        let state = self.ui.state();
        let int = |at: usize| i32::try_from(at).unwrap_or(i32::MAX);
        self.ui.set_state(PaneState {
            focus_serial: state.focus_serial.wrapping_add(1),
            select_anchor: int(anchor),
            select_caret: int(caret),
            ..state
        });
    }

    /// Puts the caret on a 1-based line and character column.
    pub(crate) fn go_to(&self, line: usize, column: usize) {
        if self.held.borrow().is_some() {
            let line = u32::try_from(line.saturating_sub(1)).unwrap_or(u32::MAX);
            self.viewer
                .reveal(Side::Left, line, column.saturating_sub(1));
            self.focus();
            return;
        }
        let at = offset_of(&self.ui.text(), line, column);
        self.select(at, at);
    }

    /// Drops the selection of the text box; `false` when there is none.
    pub(crate) fn drop_selection(&self) -> bool {
        let (anchor, caret) = self.ui.selection();
        let selected = self.held.borrow().is_none() && anchor != caret;
        if selected {
            self.select(caret, caret);
        }
        selected
    }

    /// Forgets the content and frees it on the worker.
    pub(crate) fn release(&self) {
        self.viewer.set_content(None);
        let held = self.held.borrow_mut().take();
        let shown = self.shown.borrow_mut().take();
        if let Some(shell) = self.shell.upgrade()
            && (held.is_some() || shown.is_some())
        {
            shell.jobs.discard((held, shown));
        }
    }

    fn type_text(&self, text: SharedString, anchor: usize, caret: usize) {
        if let Some(shell) = self.shell.upgrade() {
            shell.jobs.cancel(self.id.slot());
            shell.jobs.cancel(Slot::Held(self.id as u8));
        }
        if self.held.borrow().is_some() {
            self.ui.hold_keyboard();
            self.release();
        }
        self.ui.set_text(text);
        self.ui.set_state(PaneState {
            large: false,
            ..self.ui.state()
        });
        self.select(anchor, caret);
    }

    fn hold(&self, text: Arc<str>) {
        let Some(shell) = self.shell.upgrade() else {
            return;
        };
        self.ui.hold_keyboard();
        self.release();
        *self.held.borrow_mut() = Some(text.clone());
        self.ui.set_text(SharedString::new());
        self.ui.set_state(PaneState {
            large: true,
            ..self.ui.state()
        });
        self.select(0, 0);
        let language = language_of(&text);
        let pane = self.me.clone();
        // a file still being read would overwrite this
        shell.jobs.cancel(self.id.slot());
        shell.submit(
            Slot::Held(self.id as u8),
            move |cancel| Document::new(text, language, cancel).map(Content::plain),
            move |content| {
                if let (Ok(Some(content)), Some(pane)) = (content, pane.upgrade()) {
                    pane.show(content);
                }
            },
        );
    }

    fn show(&self, content: Content) {
        self.viewer.set_content(Some(content.clone()));
        *self.shown.borrow_mut() = Some(content);
    }

    fn show_title(&self) {
        let title = match &self.source.borrow().name {
            Some(name) => cut_middle(name),
            None => self.id.title().to_owned(),
        };
        self.ui.set_state(PaneState {
            title: title.into(),
            ..self.ui.state()
        });
    }
}

/// The colouring of a held input, from its first character.
fn language_of(text: &str) -> Language {
    match text.trim_start().chars().next() {
        Some('<') => Language::Xml,
        Some('{' | '[') => Language::Json,
        _ => Language::Plain,
    }
}

fn floor(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The byte of a 1-based line and character column; a lone `\r` also ends a line.
pub(crate) fn offset_of(text: &str, line: usize, column: usize) -> usize {
    let (mut at_line, mut at_column) = (1, 1);
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if at_line == line && at_column == column {
            return at;
        }
        let ends = c == '\n' || (c == '\r' && chars.peek().is_none_or(|next| next.1 != '\n'));
        if ends {
            // a column past the end of its line stays on it
            if at_line == line {
                return at;
            }
            at_line += 1;
            at_column = 1;
        } else {
            at_column += 1;
        }
    }
    text.len()
}

fn cut_middle(name: &str) -> String {
    let count = name.chars().count();
    if count <= NAME_CHARS {
        return name.to_owned();
    }
    let half = (NAME_CHARS - 1) / 2;
    let head: String = name.chars().take(half).collect();
    let tail: String = name.chars().skip(count - half).collect();
    format!("{head}…{tail}")
}
