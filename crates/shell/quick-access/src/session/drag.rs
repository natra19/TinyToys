//! Dragging with the pointer, and scrolling a long board while it is held at an edge.

use std::time::Duration;

use slint::TimerMode;

use super::Session;
use crate::state::{Sel, Source};
use crate::ui::Place;
use crate::view::Scrolls;

/// How close to the top or bottom of the board a drag scrolls it.
const EDGE: f32 = 22.0;
const SCROLL_STEP: f32 = 12.0;
const SCROLL_EVERY: Duration = Duration::from_millis(40);

impl Session {
    pub(super) fn drag_move(&self, place: Place, index: i32, x: f32, y: f32) {
        if self.read_only.get().is_some() {
            return;
        }
        // what is dragged is settled by the first move: the views may change under it
        let held = self.state.borrow().as_ref().and_then(|s| {
            let drag = s.drag.as_ref()?;
            Some(drag.source.clone())
        });
        let source = held.or_else(|| match (place, self.sel_at(place, index)?) {
            (Place::Board, Sel::Slot(slot)) => Some(Source::Tile(slot)),
            (Place::Folder, Sel::Slot(tt_core::quick_access::BoardSlot::Pin(at))) => {
                Some(Source::Member(at))
            }
            (Place::List, Sel::App(id)) => {
                let pinned = self.state.borrow().as_ref()?.pin_of(&id).is_some();
                (!pinned).then_some(Source::App(id))
            }
            _ => None,
        });
        let Some(source) = source else {
            return;
        };
        self.commit_name();
        let (scroll, inner) = (-self.ui.scroll(), -self.ui.folder_scroll());
        self.change(|state| state.drag_to(source, x, y, scroll, inner));
        self.scroll_at_edge(x, y);
    }

    fn scroll_at_edge(&self, x: f32, y: f32) {
        let area = self.state.borrow().as_ref().and_then(|s| {
            let room = s.height - s.board_y() - 6.0;
            let most = (s.tiles().height - room).max(0.0);
            (!s.listing() && s.open.is_none() && s.dragging() && most > 0.0)
                .then(|| (s.board_y(), s.height - 6.0, most))
        });
        let step = area.and_then(|(top, bottom, most)| {
            if y >= top && y < top + EDGE {
                Some((SCROLL_STEP, most))
            } else if y > bottom - EDGE {
                Some((-SCROLL_STEP, most))
            } else {
                None
            }
        });
        let Some((step, most)) = step else {
            self.scroll_timer.stop();
            return;
        };
        if self.scroll_timer.running() {
            return;
        }
        let this = self.this.clone();
        self.scroll_timer
            .start(TimerMode::Repeated, SCROLL_EVERY, move || {
                let Some(session) = this.upgrade() else {
                    return;
                };
                let next = (session.ui.scroll() + step).clamp(-most, 0.0);
                if next == session.ui.scroll() {
                    return session.scroll_timer.stop();
                }
                session.ui.set_scroll(next);
                session.change(|state| {
                    if let Some(drag) = &state.drag {
                        let source = drag.source.clone();
                        state.drag_to(source, x, y, -next, 0.0);
                    }
                });
            });
    }

    pub(super) fn drag_end(&self, cancel: bool) {
        self.scroll_timer.stop();
        if cancel {
            self.change(|state| state.cancel_drag());
        }
        self.edit_board(|state| state.drop_drag());
        // a new folder's name is being asked
        self.render();
    }
}
