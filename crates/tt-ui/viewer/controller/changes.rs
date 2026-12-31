//! The changes of a comparison in the view: the change map and the frame around a jump.

use std::ops::Range;

use super::{ROW_HEIGHT, State, Viewer};
use crate::ui::MapMark;
use crate::viewer::map;

/// Rows kept above a change that was jumped to.
const ABOVE: usize = 3;

impl State {
    /// The changes as visual rows.
    fn spans(&self) -> Vec<Range<usize>> {
        let Some(shown) = &self.shown else {
            return Vec::new();
        };
        let visual = |row: usize| shown.index.first(row);
        self.changes
            .iter()
            .map(|r| visual(r.start)..visual(r.end))
            .filter(|r| r.start < shown.index.len())
            .collect()
    }

    /// The rows the change map stands for: a short result is not stretched over the strip.
    fn mapped_rows(&self) -> usize {
        let rows = self.shown.as_ref().map_or(0, |s| s.index.len());
        rows.max(self.page())
    }

    pub(super) fn remap(&mut self) {
        let spans = self.spans();
        self.map = map::marks(&spans, self.mapped_rows(), self.height, self.change)
            .into_iter()
            .map(|m| MapMark {
                y: m.y,
                h: m.h,
                current: m.current,
            })
            .collect();
    }
}

impl Viewer {
    /// Marks change `change` on the map; `jump` also scrolls it near the top and frames it.
    pub fn show_change(&self, change: usize, jump: bool) {
        {
            let mut state = self.0.state.borrow_mut();
            state.change = Some(change);
            state.remap();
            if jump && let Some(span) = state.spans().get(change).cloned() {
                state.scroll_to(span.start.saturating_sub(ABOVE) as f32 * ROW_HEIGHT);
                let rows = span.end.saturating_sub(span.start).max(1);
                state.flash = (span.start as f32 * ROW_HEIGHT, rows as f32 * ROW_HEIGHT);
                state.flash_serial = state.flash_serial.wrapping_add(1);
            }
        }
        if jump {
            self.refresh();
        }
        self.publish();
    }

    /// The change nearest to a point of the change map, as a share of its height.
    pub fn change_at(&self, share: f32) -> Option<usize> {
        let state = self.0.state.borrow();
        let row = (share.clamp(0.0, 1.0) * state.mapped_rows() as f32) as usize;
        map::nearest(&state.spans(), row)
    }
}
