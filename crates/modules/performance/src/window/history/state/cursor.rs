//! The pointed time: the pointer, the keys, pinning, and the drag that pans instead.

use super::{Cursor, Drag, State};
use crate::record::view_model::Column;

/// A drag shorter than this many columns is a click.
const DRAG_SLACK: f64 = 4.0;

impl State {
    pub(crate) fn press(&mut self, fraction: f64) {
        self.drag = Some(Drag {
            from: fraction,
            range: self.range,
            moved: false,
        });
    }

    pub(crate) fn drag(&mut self, fraction: f64, now_ms: i64) {
        let oldest = self.oldest();
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        drag.moved |= (fraction - drag.from).abs() * f64::from(self.width) > DRAG_SLACK;
        if !drag.moved {
            return;
        }
        let by = ((drag.from - fraction) * drag.range.len_ms() as f64).round() as i64;
        let range = drag
            .range
            .pan(by, oldest.unwrap_or(drag.range.start_ms), now_ms);
        self.set_range(range, now_ms);
    }

    /// The end of a press: a click pins, or pins somewhere else.
    pub(crate) fn release(&mut self, fraction: f64) {
        if self.drag.take().is_some_and(|drag| !drag.moved) {
            self.cursor = Some(Cursor {
                time_ms: self.column_time(self.column_of_fraction(fraction)),
                pinned: true,
                pointed: true,
            });
        }
    }

    pub(super) fn fraction(&self, time_ms: i64) -> f64 {
        (time_ms - self.range.start_ms) as f64 / self.range.len_ms() as f64
    }

    fn column_of_fraction(&self, fraction: f64) -> u32 {
        let width = f64::from(self.width.max(1));
        (fraction.clamp(0.0, 1.0) * width).floor().min(width - 1.0) as u32
    }

    /// The time at the middle of a column.
    fn column_time(&self, column: u32) -> i64 {
        let width = i64::from(self.width.max(1));
        self.range.start_ms + (2 * i64::from(column) + 1) * self.range.len_ms() / (2 * width)
    }

    /// The column of the pointed time, if it is in view.
    pub(crate) fn cursor_column(&self) -> Option<u32> {
        let time = self.cursor?.time_ms;
        if self.width == 0 || time <= self.range.start_ms || time > self.range.end_ms {
            return None;
        }
        // a record stands for the time that ends at its own
        let into = time - 1 - self.range.start_ms;
        let column = into * i64::from(self.width) / self.range.len_ms();
        u32::try_from(column).ok().map(|c| c.min(self.width - 1))
    }

    pub(crate) fn point(&mut self, fraction: f64) {
        if self.cursor.is_some_and(|cursor| cursor.pinned) {
            return;
        }
        self.cursor = Some(Cursor {
            time_ms: self.column_time(self.column_of_fraction(fraction)),
            pinned: false,
            pointed: true,
        });
    }

    pub(crate) fn pointer_left(&mut self) {
        if self.cursor.is_some_and(|c| !c.pinned && c.pointed) {
            self.cursor = None;
        }
    }

    /// Left and Right: the next record, or the next column of a gap.
    pub(crate) fn step(&mut self, direction: i64, columns: &[Column]) {
        let last = columns.len() as i64 - 1;
        if last < 0 {
            return;
        }
        let pinned = self.cursor.is_some_and(|c| c.pinned);
        let next = match self.cursor_column() {
            None => last,
            Some(at) => {
                let shown = columns.get(at as usize).and_then(|c| c.peak);
                let mut next = (i64::from(at) + direction).clamp(0, last);
                while shown.is_some()
                    && columns[next as usize].peak == shown
                    && (0..=last).contains(&(next + direction))
                {
                    next += direction;
                }
                next
            }
        };
        self.cursor = Some(Cursor {
            time_ms: self.column_time(next as u32),
            pinned,
            pointed: false,
        });
    }

    /// Enter pins the pointed time, or the newest column when nothing is pointed at.
    pub(crate) fn pin(&mut self) {
        let time_ms = self
            .cursor
            .map(|c| c.time_ms)
            .unwrap_or_else(|| self.column_time(self.width.saturating_sub(1)));
        self.cursor = Some(Cursor {
            time_ms,
            pinned: true,
            pointed: false,
        });
    }

    /// Returns whether something was pinned.
    pub(crate) fn unpin(&mut self) -> bool {
        let pinned = self.cursor.is_some_and(|c| c.pinned);
        if pinned {
            self.cursor = None;
        }
        pinned
    }
}
