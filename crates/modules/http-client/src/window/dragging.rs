//! Dragging a row of the tree to reorder it or to move it into a folder, with the same calls
//! as the row menu.

use tt_http::store::RelPath;

use super::Inner;
use super::books::Change;
use super::state::State;
use crate::collections::Target;
use crate::collections::drag::{Drag, Drop, drop_at, reordered};
use crate::collections::tree;
use crate::trust::text;
use crate::ui::HttpData;

impl Inner {
    /// `drag-start` with a row, `drag-move` with a position, `drag-drop`.
    pub(super) fn act_on_drag(&self, name: &str, value: i32) -> bool {
        match name {
            "drag-start" => {
                let rows = tree::rows(&self.state.borrow().books).0;
                let row = usize::try_from(value).ok().and_then(|at| rows.get(at));
                let mut state = self.state.borrow_mut();
                // a filtered tree has no order to change
                let movable = state.books.query.trim().is_empty();
                state.drag = row
                    .filter(|row| movable && matches!(row.kind, tree::FOLDER | tree::REQUEST))
                    .map(|row| Drag {
                        target: row.target.clone(),
                        name: row.name.clone(),
                        drop: None,
                    });
            }
            "drag-move" => {
                let mut state = self.state.borrow_mut();
                let state = &mut *state;
                if let Some(drag) = &mut state.drag {
                    let rows = tree::rows(&state.books).0;
                    drag.drop = drop_at(&rows, &drag.target, value);
                }
            }
            "drag-drop" => {
                let drag = self.state.borrow_mut().drag.take();
                if let Some(Drag {
                    target,
                    drop: Some(drop),
                    ..
                }) = drag
                {
                    self.drop_row(&target, drop);
                }
            }
            _ => return false,
        }
        true
    }

    /// The names of a folder's children, in their order.
    fn children(&self, root: &std::path::Path, folder: &RelPath) -> Vec<String> {
        let state = self.state.borrow();
        let Some(book) = state.books.get(root) else {
            return Vec::new();
        };
        let nodes = if folder.is_root() {
            &book.tree.children[..]
        } else {
            book.folder(folder).map_or(&[][..], |f| &f.children[..])
        };
        nodes
            .iter()
            .map(|node| node.path().name().to_owned())
            .collect()
    }

    fn drop_row(&self, target: &Target, drop: Drop) {
        let Some(root) = target.root() else { return };
        let rel = target.rel();
        let names = self.children(root, &drop.parent);
        if drop.parent == rel.parent() {
            let Some(order) = reordered(&names, rel.name(), drop.before.as_deref()) else {
                return;
            };
            let parent = drop.parent;
            self.operate(root, move |dir, _| {
                dir.reorder(&parent, &order).map(|()| Change::Nothing)
            });
            return;
        }
        let index = drop
            .before
            .and_then(|before| names.iter().position(|name| *name == before));
        let parent = drop.parent;
        self.operate(root, move |dir, data| {
            let moved = dir.move_to(&rel, &parent, index, data)?;
            Ok(Change::Moved {
                from: moved.from,
                to: moved.to,
                rewritten: None,
            })
        });
    }

    pub(super) fn sync_drag(&self, data: &HttpData<'_>, state: &State) {
        let drop = state.drag.as_ref().and_then(|drag| drag.drop.as_ref());
        let line = drop.and_then(|drop| drop.line);
        data.set_drag_line(line.map_or(-1, |(at, _)| at as i32));
        data.set_drag_depth(line.map_or(0, |(_, depth)| depth));
        data.set_drag_into(drop.and_then(|d| d.into).map_or(-1, |at| at as i32));
        let label = state
            .drag
            .as_ref()
            .map_or_else(String::new, |drag| text::name(&drag.name));
        data.set_drag_label(label.into());
    }
}
