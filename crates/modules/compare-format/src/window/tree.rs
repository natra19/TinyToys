//! The tree view: the viewer over a [`Tree`], search, expand, and what is copied from it.

mod source;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::{Arc, RwLock};

use slint::ComponentHandle;

use self::source::TreeSource;
use super::shell::Shell;
use crate::jobs::Slot;
use crate::ui::FormatData;
use crate::viewer::{Content, Side, Viewer};
use tt_format::tree::{Hits, Tree};
use tt_format::{Error, Indent};

const TREE_VIEWER: u8 = 11;

#[derive(Default)]
struct Search {
    query: String,
    hits: Hits,
    at: usize,
}

pub(crate) struct TreeView {
    me: Weak<TreeView>,
    shell: Rc<Shell>,
    pub(crate) viewer: Viewer,
    tree: RefCell<Option<Arc<RwLock<Tree>>>>,
    search: RefCell<Search>,
    focus: Cell<i32>,
}

impl TreeView {
    pub(crate) fn new(shell: &Rc<Shell>) -> Rc<Self> {
        let view = Rc::new_cyclic(|me| Self {
            me: me.clone(),
            shell: shell.clone(),
            viewer: Viewer::new("Tree"),
            tree: RefCell::default(),
            search: RefCell::default(),
            focus: Cell::new(0),
        });
        let install = view.me.clone();
        shell.wire_viewer(
            &view.viewer,
            TREE_VIEWER,
            |ui, shown| ui.global::<FormatData<'_>>().set_tree_view(shown),
            move |indexed| {
                if let Some(view) = install.upgrade() {
                    view.viewer.install(indexed);
                }
            },
        );
        view
    }

    pub(crate) fn has_tree(&self) -> bool {
        self.tree.borrow().is_some()
    }

    pub(crate) fn set(&self, tree: Option<Tree>) {
        self.cancel();
        let old = self.tree.replace(tree.map(|t| Arc::new(RwLock::new(t))));
        {
            let mut search = self.search.borrow_mut();
            search.hits = Hits::default();
            search.at = 0;
        }
        self.show(None);
        if let Some(old) = old {
            self.shell.jobs.discard(old);
        }
        self.data(|data| data.set_has_node(self.has_tree()));
        let query = self.search.borrow().query.clone();
        if query.is_empty() || !self.has_tree() {
            self.show_count();
        } else {
            self.search(&query);
        }
    }

    pub(crate) fn cancel(&self) {
        self.shell.jobs.cancel(Slot::Search);
    }

    fn data(&self, work: impl FnOnce(FormatData<'_>)) {
        if let Some(ui) = self.shell.ui.upgrade() {
            work(ui.global::<FormatData<'_>>());
        }
    }

    /// Gives the viewer the tree as it is now; the caret goes to `row`.
    fn show(&self, row: Option<usize>) {
        let content = self.tree.borrow().as_ref().map(|tree| {
            let hits = self.search.borrow().hits.set.clone();
            Content {
                documents: [None, None],
                rows: Arc::new(TreeSource::new(tree.clone(), hits)),
            }
        });
        self.viewer.set_content(content);
        if let Some(row) = row {
            let line = u32::try_from(row).unwrap_or(u32::MAX);
            self.viewer.reveal(Side::Left, line, 0);
        }
    }

    pub(crate) fn search(&self, query: &str) {
        self.search.borrow_mut().query = query.to_owned();
        self.data(|data| data.set_search(query.into()));
        let tree = self.tree.borrow().clone();
        let Some(tree) = tree else { return };
        let needle = query.to_owned();
        let me = self.me.clone();
        self.shell.submit(
            Slot::Search,
            move |cancel| {
                let tree = tree.read().ok()?;
                tree.hits(&needle, cancel).ok()
            },
            move |hits| {
                if let (Some(view), Ok(Some(hits))) = (me.upgrade(), hits) {
                    view.found(hits);
                }
            },
        );
    }

    fn found(&self, hits: Hits) {
        let first = hits.list.first().copied();
        {
            let mut search = self.search.borrow_mut();
            search.hits = hits;
            search.at = 0;
        }
        let row = first.and_then(|id| self.change(|tree| tree.reveal(id)).flatten());
        self.show(row);
        self.show_count();
    }

    /// Next (1) or previous (-1) hit, around the ends.
    pub(crate) fn step(&self, by: i32) {
        let id = {
            let mut search = self.search.borrow_mut();
            let count = search.hits.list.len();
            if count == 0 {
                return;
            }
            search.at = (search.at + if by < 0 { count - 1 } else { 1 }) % count;
            search.hits.list[search.at]
        };
        let row = self.change(|tree| tree.reveal(id)).flatten();
        self.show(row);
        self.show_count();
    }

    fn show_count(&self) {
        let text = {
            let search = self.search.borrow();
            match (search.query.is_empty(), search.hits.list.len()) {
                (true, _) => String::new(),
                (false, 0) => "0 of 0".to_owned(),
                (false, count) => format!("{} of {count}", search.at + 1),
            }
        };
        self.data(|data| data.set_search_count(text.into()));
    }

    pub(crate) fn focus_search(&self) {
        self.focus.set(self.focus.get().wrapping_add(1));
        let serial = self.focus.get();
        self.data(|data| data.set_search_serial(serial));
    }

    /// `false` when there was no search.
    pub(crate) fn clear_search(&self) -> bool {
        if self.search.borrow().query.is_empty() {
            return false;
        }
        self.cancel();
        *self.search.borrow_mut() = Search::default();
        self.data(|data| data.set_search("".into()));
        self.show(Some(self.viewer.selected_row()));
        self.show_count();
        self.shell.settle();
        true
    }

    /// Changes the tree; `None` while a search or a copy reads it.
    fn change<T>(&self, work: impl FnOnce(&mut Tree) -> T) -> Option<T> {
        let tree = self.tree.borrow().clone()?;
        let mut tree = tree.try_write().ok()?;
        Some(work(&mut tree))
    }

    pub(crate) fn expand_all(&self) {
        match self.change(Tree::expand_all) {
            Some(Ok(())) => self.show(None),
            Some(Err(error)) => self.shell.toast(&error.to_string()),
            None => {}
        }
    }

    pub(crate) fn collapse_all(&self) {
        self.change(Tree::collapse_all);
        self.show(None);
    }

    pub(crate) fn copy_path(&self) -> bool {
        let row = self.viewer.selected_row();
        let tree = self.tree.borrow().clone();
        let path = tree.and_then(|tree| tree.read().ok()?.path(row));
        if let Some(path) = &path {
            self.shell.desktop().copy(path.clone());
        }
        path.is_some()
    }

    pub(crate) fn copy_value(&self, indent: Indent) -> bool {
        let row = self.viewer.selected_row();
        let Some(tree) = self.tree.borrow().clone() else {
            return false;
        };
        let shell = self.shell.weak();
        self.shell.submit(
            Slot::CopyValue,
            move |_| {
                let tree = tree.read().map_err(|_| Error::Crashed)?;
                tree.copy_value(row, indent)
            },
            move |value| {
                let Some(shell) = shell.upgrade() else { return };
                match value.unwrap_or(Err(Error::Crashed)) {
                    Ok(value) => shell.desktop().copy(value),
                    Err(error) => shell.notice(error.to_string()),
                }
            },
        );
        true
    }
}
