//! What the History view holds: the range, the loaded records, the pointed time and the one
//! load under way. No Slint; the answers come from outside.

use super::source::Loaded;
use crate::record::view_model::range::{PRESETS_MS, TimeRange};
use crate::record::view_model::{MAX_STEP_MS, Timeline};

mod cursor;

const DAY_MS: i64 = 86_400_000;
/// The times a load covers, both included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) from_ms: i64,
    pub(crate) to_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Purpose {
    View,
    /// Looking for a high point before this time.
    Previous(i64),
    Next(i64),
    /// Looking for the oldest record.
    Home,
}

struct Pending {
    request: u64,
    span: Span,
    purpose: Purpose,
    /// The span ends now.
    live: bool,
}

pub(crate) struct Data {
    pub(crate) loaded: Loaded,
    span: Span,
    live: bool,
    /// Tells one load from another, for the cached columns.
    pub(crate) generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cursor {
    pub(crate) time_ms: i64,
    pub(crate) pinned: bool,
    /// Set with the pointer: it goes when the pointer leaves.
    pointed: bool,
}

struct Drag {
    from: f64,
    range: TimeRange,
    moved: bool,
}

/// What became of an answer.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Taken {
    /// Not the load waited for.
    Stale,
    Shown,
    /// Load this next, for the same search.
    Again(Span, u64),
    /// A search ended without a high point.
    NotFound,
}

pub(crate) struct State {
    pub(crate) range: TimeRange,
    /// The range ends now and moves on with it.
    follow: bool,
    pub(crate) data: Option<Data>,
    pending: Option<Pending>,
    /// The files changed since the data was read.
    stale: bool,
    pub(crate) cursor: Option<Cursor>,
    drag: Option<Drag>,
    /// The oldest record, once a load reached it.
    first_ms: Option<i64>,
    requests: u64,
    /// Columns of the plots: their width in physical pixels.
    pub(crate) width: u32,
}

impl State {
    pub(crate) fn new(now_ms: i64) -> Self {
        Self {
            range: TimeRange::ending(now_ms, PRESETS_MS[0]),
            follow: true,
            data: None,
            pending: None,
            stale: false,
            cursor: None,
            drag: None,
            first_ms: None,
            requests: 0,
            width: 0,
        }
    }

    /// Frees the records. The range and whether it follows now stay.
    pub(crate) fn drop_data(&mut self) {
        self.data = None;
        self.pending = None;
        self.stale = false;
        self.cursor = None;
        self.drag = None;
        self.first_ms = None;
    }

    pub(crate) fn files_changed(&mut self, now_ms: i64) {
        self.stale = true;
        self.first_ms = None;
        if self.follow {
            self.range = self.range.latest(now_ms);
        }
    }

    pub(crate) fn preset(&self) -> Option<usize> {
        PRESETS_MS
            .iter()
            .position(|&len| len == self.range.len_ms())
    }

    fn oldest(&self) -> Option<i64> {
        let day = self.data.as_ref()?.loaded.oldest_day_ms?;
        Some(self.first_ms.unwrap_or(day))
    }

    fn set_range(&mut self, range: TimeRange, now_ms: i64) {
        self.range = range;
        self.follow = range.end_ms >= now_ms;
    }

    pub(crate) fn choose_preset(&mut self, index: usize, now_ms: i64) {
        let Some(&length) = PRESETS_MS.get(index) else {
            return;
        };
        let end = if self.follow {
            now_ms
        } else {
            self.range.end_ms
        };
        self.set_range(TimeRange::ending(end, length), now_ms);
    }

    pub(crate) fn latest(&mut self, now_ms: i64) {
        self.cursor = None;
        self.set_range(self.range.latest(now_ms), now_ms);
    }

    pub(crate) fn zoom(&mut self, factor: f64, anchor: f64, now_ms: i64) {
        self.set_range(self.range.zoom(factor, anchor, now_ms), now_ms);
    }

    /// Where `+` and `-` zoom around: the pointed time, else the right edge.
    pub(crate) fn anchor(&self) -> f64 {
        let at = self.cursor.map(|cursor| self.fraction(cursor.time_ms));
        at.filter(|at| (0.0..=1.0).contains(at)).unwrap_or(1.0)
    }

    /// Moves by half a view.
    pub(crate) fn page(&mut self, direction: i64, now_ms: i64) {
        let by = direction * self.range.len_ms() / 2;
        let oldest = self.oldest().unwrap_or(self.range.start_ms);
        self.set_range(self.range.pan(by, oldest, now_ms), now_ms);
    }

    /// The load the view needs now, unless one is under way or the data will do.
    pub(crate) fn wanted(&mut self, now_ms: i64) -> Option<(Span, u64)> {
        if self.pending.is_some() {
            return None;
        }
        let TimeRange { start_ms, end_ms } = self.range;
        let length = self.range.len_ms();
        let enough = self.data.as_ref().is_some_and(|data| {
            let covered = data.span.from_ms <= start_ms
                && (data.span.to_ms >= end_ms || (data.live && !self.stale));
            // after zooming in, what a long range held is let go
            let held = data.span.to_ms - data.span.from_ms;
            covered && !self.stale && (held <= DAY_MS || held <= 4 * length)
        });
        if enough {
            return None;
        }
        let margin = length / 4;
        let to_ms = (end_ms + margin).min(now_ms);
        let span = Span {
            from_ms: start_ms - margin - MAX_STEP_MS,
            to_ms,
        };
        self.stale = false;
        Some((span, self.ask(span, Purpose::View, to_ms >= now_ms)))
    }

    fn ask(&mut self, span: Span, purpose: Purpose, live: bool) -> u64 {
        self.requests += 1;
        self.pending = Some(Pending {
            request: self.requests,
            span,
            purpose,
            live,
        });
        self.requests
    }

    /// The pinned time, else the edge of the view the search starts from.
    fn reference(&self, direction: i64) -> i64 {
        match self.cursor {
            Some(cursor) if cursor.pinned => cursor.time_ms,
            _ if direction < 0 => self.range.end_ms + 1,
            _ => self.range.start_ms - 1,
        }
    }

    /// Previous or next high. What is loaded answers at once; else a day more is to be
    /// loaded.
    pub(crate) fn jump(&mut self, direction: i64, now_ms: i64) -> Option<(Span, u64)> {
        let reference = self.reference(direction);
        let data = self.data.as_ref()?;
        let found = high(&data.loaded.timeline, direction, reference);
        if let Some(time) = found {
            self.show_high(time, now_ms);
            return None;
        }
        let purpose = if direction < 0 {
            Purpose::Previous(reference)
        } else {
            Purpose::Next(reference)
        };
        let from = data.span;
        let span = beyond(purpose, from, data.loaded.oldest_day_ms?, now_ms)?;
        Some((span, self.ask(span, purpose, false)))
    }

    /// `Home`: the oldest record.
    pub(crate) fn home(&mut self, now_ms: i64) -> Option<(Span, u64)> {
        if let Some(first) = self.first_ms {
            self.set_range(self.range.home(first, now_ms), now_ms);
            return None;
        }
        let day = self.data.as_ref()?.loaded.oldest_day_ms?;
        let span = Span {
            from_ms: day,
            to_ms: day + DAY_MS - 1,
        };
        Some((span, self.ask(span, Purpose::Home, false)))
    }

    /// Whether nothing is found beyond what is loaded, for the message of a jump.
    pub(crate) fn searching(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| p.purpose != Purpose::View)
    }

    fn show_high(&mut self, time_ms: i64, now_ms: i64) {
        self.set_range(self.range.showing(time_ms, now_ms), now_ms);
        self.cursor = Some(Cursor {
            time_ms,
            pinned: true,
            pointed: false,
        });
    }

    pub(crate) fn take(&mut self, request: u64, loaded: Loaded, now_ms: i64) -> Taken {
        if self.pending.as_ref().is_none_or(|p| p.request != request) {
            return Taken::Stale;
        }
        let Some(pending) = self.pending.take() else {
            return Taken::Stale;
        };
        let span = pending.span;
        match pending.purpose {
            Purpose::View => {
                self.keep(span, pending.live, loaded);
                Taken::Shown
            }
            Purpose::Previous(reference) | Purpose::Next(reference) => {
                let direction = match pending.purpose {
                    Purpose::Previous(_) => -1,
                    _ => 1,
                };
                if let Some(time) = high(&loaded.timeline, direction, reference) {
                    self.show_high(time, now_ms);
                    return Taken::Shown;
                }
                let next = loaded
                    .oldest_day_ms
                    .and_then(|oldest| beyond(pending.purpose, span, oldest, now_ms));
                match next {
                    Some(next) => Taken::Again(next, self.ask(next, pending.purpose, false)),
                    None => Taken::NotFound,
                }
            }
            Purpose::Home => {
                if let Some(first) = loaded.timeline.oldest_ms() {
                    self.first_ms = Some(first);
                    self.set_range(self.range.home(first, now_ms), now_ms);
                } else if span.to_ms < now_ms {
                    // a day without one record that can be read
                    let next = Span {
                        from_ms: span.from_ms + DAY_MS,
                        to_ms: span.to_ms + DAY_MS,
                    };
                    return Taken::Again(next, self.ask(next, Purpose::Home, false));
                }
                Taken::Shown
            }
        }
    }

    fn keep(&mut self, span: Span, live: bool, loaded: Loaded) {
        if loaded.oldest_day_ms.is_some_and(|day| span.from_ms <= day) {
            self.first_ms = loaded.timeline.oldest_ms();
        }
        if loaded.oldest_day_ms.is_none() {
            self.first_ms = None;
        }
        self.data = Some(Data {
            loaded,
            span,
            live,
            generation: self.requests,
        });
    }
}

fn high(timeline: &Timeline, direction: i64, reference: i64) -> Option<i64> {
    let index = if direction < 0 {
        timeline.previous_high(reference)
    } else {
        timeline.next_high(reference)
    }?;
    timeline.records().get(index).map(|r| r.time_ms)
}

/// The day beyond `searched` in the direction of the search, if there can be records.
fn beyond(purpose: Purpose, searched: Span, oldest_day_ms: i64, now_ms: i64) -> Option<Span> {
    match purpose {
        Purpose::Previous(_) if searched.from_ms > oldest_day_ms => Some(Span {
            from_ms: (searched.from_ms - DAY_MS).max(oldest_day_ms),
            to_ms: searched.from_ms - 1,
        }),
        Purpose::Next(_) if searched.to_ms < now_ms => Some(Span {
            from_ms: searched.to_ms + 1,
            to_ms: (searched.to_ms + DAY_MS).min(now_ms),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
