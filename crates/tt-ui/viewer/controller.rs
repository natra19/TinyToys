//! The viewer behind one `TextViewer`: it holds the content, the caret and the scroll
//! position, and answers the component's events.

mod changes;
mod index;
mod input;
mod select;
mod state;

use std::cell::RefCell;
use std::rc::Rc;

use slint::{Model, ModelNotify, ModelRc, ModelTracker};

pub use index::{IndexJob, Indexed};
pub(super) use state::{Shown, State};

use super::document::Side;
use super::source::Content;
use super::view::view_row;
use crate::ui::{ViewRow, ViewerEvent, ViewerEventKind, ViewerView};

pub(super) const ROW_HEIGHT: f32 = 20.0;
/// Above this many bytes or logical rows, rows are indexed on the worker the owner gives.
const INLINE_BYTES: usize = 1 << 20;
const INLINE_ROWS: usize = 50_000;

/// A position: logical row and byte of its line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Pos {
    pub(super) row: usize,
    pub(super) byte: usize,
}

struct Rows {
    state: Rc<RefCell<State>>,
    notify: ModelNotify,
}

impl Model for Rows {
    type Data = ViewRow;

    fn row_count(&self) -> usize {
        self.state.borrow().visual_rows()
    }

    fn row_data(&self, visual: usize) -> Option<ViewRow> {
        let state = self.state.borrow();
        let shown = state.shown.as_ref()?;
        view_row(&shown.content, &shown.index, &state.marks(), visual)
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

type Hook<T> = RefCell<Option<Box<dyn Fn(T)>>>;

struct Inner {
    state: Rc<RefCell<State>>,
    rows: Rc<Rows>,
    changed: Hook<ViewerView>,
    copy: Hook<String>,
    background: Hook<IndexJob>,
    moved: Hook<usize>,
}

fn call<T>(hook: &Hook<T>, value: T) {
    if let Some(hook) = &*hook.borrow() {
        hook(value);
    }
}

/// One viewer. Cloning gives another handle to the same one. UI thread only.
#[derive(Clone)]
pub struct Viewer(Rc<Inner>);

impl Viewer {
    /// `name` is the accessible name of the list: `Result`, `Differences` or `Tree`.
    pub fn new(name: &str) -> Self {
        let state = Rc::new(RefCell::new(State {
            name: name.to_owned(),
            ..State::default()
        }));
        let rows = Rc::new(Rows {
            state: state.clone(),
            notify: ModelNotify::default(),
        });
        Self(Rc::new(Inner {
            state,
            rows,
            changed: RefCell::default(),
            copy: RefCell::default(),
            background: RefCell::default(),
            moved: RefCell::default(),
        }))
    }

    /// Where the view goes: set it on the component's `view`. Called once at once.
    pub fn on_change(&self, hook: impl Fn(ViewerView) + 'static) {
        hook(self.view());
        *self.0.changed.borrow_mut() = Some(Box::new(hook));
    }

    /// Text the user copied.
    pub fn on_copy(&self, hook: impl Fn(String) + 'static) {
        *self.0.copy.borrow_mut() = Some(Box::new(hook));
    }

    /// The caret went to another row (the selected node of a tree).
    pub fn on_moved(&self, hook: impl Fn(usize) + 'static) {
        *self.0.moved.borrow_mut() = Some(Box::new(hook));
    }

    /// Runs large indexing elsewhere; give the result to [`Viewer::install`].
    pub fn on_background(&self, hook: impl Fn(IndexJob) + 'static) {
        *self.0.background.borrow_mut() = Some(Box::new(hook));
    }

    pub fn view(&self) -> ViewerView {
        let rows = ModelRc::from(self.0.rows.clone());
        self.0.state.borrow().view(rows)
    }

    /// New content, shown from the top with nothing selected; `None` empties the view.
    pub fn set_content(&self, content: Option<Content>) {
        {
            let mut state = self.0.state.borrow_mut();
            state.cancel();
            state.shown = None;
            state.pending = content;
            state.anchor = Pos::default();
            state.caret = Pos::default();
            state.side = Side::default();
            state.goal = None;
            state.upstream = false;
            state.reveal = None;
            state.go_to_line = false;
            state.dimmed = false;
            state.changes = Vec::new();
            state.change = None;
            state.map = Vec::new();
            state.content_serial += 1;
            state.scroll = 0.0;
            state.scroll_serial += 1;
        }
        self.0.rows.notify.reset();
        self.index(None);
        self.publish();
    }

    /// Text in secondary colour: the result of older input.
    pub fn set_dimmed(&self, dimmed: bool) {
        self.0.state.borrow_mut().dimmed = dimmed;
        self.publish();
    }

    pub fn install(&self, indexed: Indexed) {
        let gap = {
            let mut state = self.0.state.borrow_mut();
            if indexed.generation != state.generation {
                return;
            }
            state.install(indexed)
        };
        self.0.rows.notify.reset();
        self.publish();
        if let Some(row) = gap {
            self.toggle(row);
        }
    }

    /// The logical row of the caret.
    pub fn selected_row(&self) -> usize {
        self.0.state.borrow().caret.row
    }

    /// Puts the caret on a 0-based line and character column of one side and scrolls to it.
    pub fn reveal(&self, side: Side, line: u32, column: usize) {
        let gap = self.0.state.borrow_mut().reveal(side, line, column);
        match gap {
            Some(row) => self.toggle(row),
            None => self.moved(),
        }
    }

    /// Answers the component; `false` leaves a key to the window.
    pub fn event(&self, event: ViewerEvent) -> bool {
        match event.kind {
            ViewerEventKind::Geometry => self.geometry(event.x, event.y, event.cell),
            ViewerEventKind::Scrolled => self.0.state.borrow_mut().scroll = event.y.max(0.0),
            ViewerEventKind::Key => return self.key(&event.text, event.shift, event.ctrl),
            ViewerEventKind::Press => self.press(event.x, event.y, event.shift),
            ViewerEventKind::Drag => self.drag(event.x, event.y),
            ViewerEventKind::GoTo => self.go_to(&event.text),
            ViewerEventKind::GoToCancel => {
                self.0.state.borrow_mut().go_to_line = false;
                self.publish();
            }
        }
        true
    }

    fn geometry(&self, width: f32, height: f32, cell: f32) {
        {
            let mut state = self.0.state.borrow_mut();
            (state.width, state.height, state.cell) = (width, height, cell);
            state.remap();
        }
        self.index(None);
        self.publish();
    }

    /// Indexes the pending content, or the shown one when its width changed.
    fn index(&self, shift: Option<(usize, usize)>) {
        let job = self.0.state.borrow_mut().job(shift);
        let Some(job) = job else { return };
        let background = self.0.background.borrow().is_some();
        let large = job.content.bytes() > INLINE_BYTES || job.content.rows.len() > INLINE_ROWS;
        if background && large {
            call(&self.0.background, job);
        } else if let Some(indexed) = job.run() {
            self.install(indexed);
        }
    }

    fn toggle(&self, row: usize) {
        let shift = {
            let mut state = self.0.state.borrow_mut();
            let Some(shown) = &state.shown else { return };
            let Some(rows) = shown.content.rows.toggled(row) else {
                return;
            };
            let added = rows.len().saturating_sub(shown.content.rows.len());
            // folding removes rows below the caret only
            let content = Content {
                documents: shown.content.documents.clone(),
                rows,
            };
            state.pending = Some(content);
            (row, added)
        };
        self.index(Some(shift));
        self.moved();
    }

    fn publish(&self) {
        let view = self.view();
        call(&self.0.changed, view);
    }

    /// Redraws the rows in sight after the caret or the selection changed.
    fn refresh(&self) {
        let (from, to) = {
            let state = self.0.state.borrow();
            let top = state.top();
            let to = (top + state.page() + 3).min(state.visual_rows());
            (top.saturating_sub(2), to)
        };
        for row in from..to {
            self.0.rows.notify.row_changed(row);
        }
    }

    fn moved(&self) {
        self.refresh();
        self.publish();
        let row = self.selected_row();
        call(&self.0.moved, row);
    }
}

#[cfg(test)]
mod tests;
