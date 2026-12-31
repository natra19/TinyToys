//! Geometry of the window, the "Index": a grouped list in one or two lanes and one preview
//! slot that never moves. Logical px relative to the window; previews in physical px.

mod pack;
#[cfg(test)]
mod tests;

pub(crate) const HEADER: f32 = 68.0;
/// Left and right of the body.
const SIDE: f32 = 20.0;
/// Between the lanes and before the preview's separator.
const GAP: f32 = 16.0;
const LINE: f32 = 1.0;
/// Right of the separator between the lanes, and of the preview's.
const LANE_INSET: f32 = 10.0;
const PANE_INSET: f32 = 24.0;
/// What one row leaves free of its pitch.
const ROW_SPACE: f32 = 2.0;
/// The smallest gap kept to each edge of the work area.
const MARGIN: f32 = 16.0;
const MIN_HEIGHT: f32 = 520.0;
/// The caption above the preview slot and the space between them.
const CAPTION: f32 = 48.0;
const CAPTION_GAP: f32 = 18.0;
const SLOT_ASPECT: f32 = 1.6;
/// Work areas narrower than this get the compact sizes.
const LARGE_FROM: f32 = 1500.0;
/// From this many windows on, two lanes.
const ONE_LANE_MOST: usize = 15;
const FEW_MOST: usize = 3;
/// The narrowest preview pane, and the lane widths kept before the pane shrinks.
const PANE_LEAST: f32 = 220.0;
const PANE_LEAST_TWO: f32 = 260.0;
const LANE_WANTED: f32 = 360.0;
const LANE_WANTED_TWO: f32 = 320.0;
const LANE_LEAST_TWO: f32 = 240.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Physical pixels, relative to the window's client area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> RectF {
    RectF {
        x,
        y,
        width,
        height,
    }
}

/// What the opening shows, fixed by the number of windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Empty,
    /// The preview alone; its caption is the option.
    Single,
    /// A short list, centred.
    Few,
    List,
}

/// The sizes of one opening; they stay while filtering.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub width: f32,
    pub height: f32,
    pub kind: Kind,
    /// Two lanes at most, with the tighter rows.
    pub dense: bool,
    /// Row height and the space under it.
    pub pitch: f32,
    /// The inside of the preview pane: without its separator and inset.
    pane: f32,
    /// Body padding at the top and the bottom.
    top: f32,
    bottom: f32,
}

/// What is kept between two arrangements so that scrolling stays minimal: the first row
/// shown, in flat order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scroll(usize);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub rect: RectF,
    /// A group starts here, below another one in the same lane.
    pub rule: bool,
}

/// The preview's place; the same for every selection of an opening.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pane {
    /// The separator's x, running the height of the body; none with one window.
    pub line: Option<f32>,
    pub caption: RectF,
    pub slot: RectF,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// Flat index of the first row in `rows`.
    pub first: usize,
    pub rows: Vec<Row>,
    /// The x of the separator between two lanes.
    pub lane_line: Option<f32>,
    /// `None` with nothing to show.
    pub pane: Option<Pane>,
}

struct Sizes {
    width: f32,
    pane: f32,
    pitches: &'static [f32],
}

fn sizes(windows: usize, large: bool, two: bool) -> Sizes {
    let pick = |compact: f32, big: f32| if large { big } else { compact };
    let (width, pane, pitches): (f32, f32, &[f32]) = if windows == 0 {
        (pick(999.0, 1179.0), 0.0, &[38.0])
    } else if windows == 1 {
        (669.0, 620.0, &[38.0])
    } else if windows <= FEW_MOST {
        (850.0, 421.0, &[38.0])
    } else if two {
        let pitches: &[f32] = if large { &[38.0] } else { &[29.0] };
        (pick(1239.0, 1483.0), pick(415.0, 525.0), pitches)
    } else {
        let pitches: &[f32] = match (large, windows <= 12) {
            (false, true) => &[38.0, 33.0, 29.0],
            (false, false) => &[33.0, 29.0],
            (true, true) => &[44.0, 42.0, 38.0],
            (true, false) => &[42.0, 38.0],
        };
        (pick(999.0, 1179.0), pick(455.0, 585.0), pitches)
    };
    Sizes {
        width,
        pane,
        pitches,
    }
}

impl Frame {
    /// `work_width` and `work_height` are the work area in logical px, `windows_per_app`
    /// the unfiltered group sizes.
    pub fn new(work_width: f32, work_height: f32, windows_per_app: &[usize]) -> Self {
        let room = (work_width - 2.0 * MARGIN, work_height - 2.0 * MARGIN);
        if work_width >= LARGE_FROM {
            let large = Self::sized(room, windows_per_app, true);
            if let Some(frame) = large {
                return frame;
            }
        }
        Self::sized(room, windows_per_app, false).unwrap_or_default()
    }

    /// `None` when the large sizes do not fit; the compact ones always give a frame.
    fn sized(room: (f32, f32), counts: &[usize], large: bool) -> Option<Self> {
        let windows: usize = counts.iter().sum();
        // one lane while it holds them all, then two where the width allows
        let one = Self::one_lane(room, counts, large);
        if windows <= ONE_LANE_MOST && one.is_some() {
            return one;
        }
        let two_fit = room.0
            >= 2.0 * SIDE
                + 2.0 * GAP
                + LINE
                + LANE_INSET
                + 2.0 * LANE_LEAST_TWO
                + PANE_LEAST_TWO
                + PANE_INSET
                + LINE;
        if two_fit && windows > FEW_MOST {
            let sizes = sizes(windows, large, true);
            let frame = Self::shaped(room, &sizes, sizes.pitches[0], Kind::List, true, large);
            if large && sizes.width > room.0 {
                return None;
            }
            return frame.tall(room.1, counts, large);
        }
        if large {
            return None;
        }
        // as many rows as there is room for, then scrolling
        let sizes = sizes(windows, false, false);
        let pitch = sizes.pitches[sizes.pitches.len() - 1];
        let kind = Kind::of(windows);
        let frame = Self::shaped(room, &sizes, pitch, kind, false, false);
        frame.tall(room.1, counts, false)
    }

    /// The largest pitch whose rows fit in one lane.
    fn one_lane(room: (f32, f32), counts: &[usize], large: bool) -> Option<Self> {
        let windows: usize = counts.iter().sum();
        let sizes = sizes(windows, large, false);
        if large && sizes.width > room.0 {
            return None;
        }
        sizes.pitches.iter().find_map(|&pitch| {
            let kind = Kind::of(windows);
            let mut frame = Self::shaped(room, &sizes, pitch, kind, false, large);
            let needed = match kind {
                Kind::Empty => MIN_HEIGHT,
                Kind::Single => frame.chrome() + CAPTION + CAPTION_GAP + frame.pane / SLOT_ASPECT,
                Kind::Few | Kind::List => {
                    frame.chrome() + pack::height(counts, 0, windows, pitch, frame.dense)
                }
            };
            let height = needed.max(MIN_HEIGHT).ceil();
            frame.height = height.min(room.1.floor());
            // a single preview shrinks to fit instead
            (height <= room.1 || kind == Kind::Single && !large).then_some(frame)
        })
    }

    fn shaped(
        room: (f32, f32),
        sizes: &Sizes,
        pitch: f32,
        kind: Kind,
        dense: bool,
        large: bool,
    ) -> Self {
        let width = sizes.width.min(room.0.floor());
        let pane = match kind {
            Kind::Empty => 0.0,
            Kind::Single => width - (sizes.width - sizes.pane),
            Kind::Few | Kind::List => {
                // the pane gives way first, so that titles keep their width
                let fixed = 2.0 * SIDE + GAP + LINE + PANE_INSET;
                let (lanes, wanted, least) = if dense {
                    (2.0, LANE_WANTED_TWO, PANE_LEAST_TWO)
                } else {
                    (1.0, LANE_WANTED, PANE_LEAST)
                };
                let between = if dense { GAP + LINE + LANE_INSET } else { 0.0 };
                let nominal = (sizes.width - fixed - between - sizes.pane) / lanes;
                let lane = wanted.min(nominal);
                (width - fixed - between - lanes * lane).clamp(least, sizes.pane)
            }
        };
        let tight = dense && !large;
        Self {
            width,
            height: MIN_HEIGHT,
            kind,
            dense,
            pitch,
            pane,
            top: if tight { 13.0 } else { 16.0 },
            bottom: if tight { 15.0 } else { 20.0 },
        }
    }

    /// The height for the rows of a frame with two lanes or with scrolling.
    fn tall(mut self, room: f32, counts: &[usize], large: bool) -> Option<Self> {
        let capacity = room.floor() - self.chrome();
        let windows = counts.iter().sum();
        let needed = match pack::fit(counts, self.pitch, self.dense, capacity) {
            Some(split) => {
                let first = pack::height(counts, 0, split, self.pitch, self.dense);
                let second = pack::height(counts, split, windows, self.pitch, self.dense);
                self.chrome() + first.max(second)
            }
            // the large sizes are not worth a scrolling list
            None if large => return None,
            None => room,
        };
        self.height = needed.max(MIN_HEIGHT).ceil().min(room.floor());
        Some(self)
    }

    /// Everything of the height that is not the list.
    fn chrome(&self) -> f32 {
        HEADER + self.top + self.bottom
    }

    /// The part under the header, inside its padding.
    pub fn body(&self) -> RectF {
        rect(
            SIDE,
            HEADER + self.top,
            self.width - 2.0 * SIDE,
            (self.height - self.chrome()).max(0.0),
        )
    }

    /// `counts` are the group sizes of the shown list, `selected` its flat index.
    pub fn arrange(
        &self,
        counts: &[usize],
        selected: Option<usize>,
        scroll: &mut Scroll,
    ) -> Layout {
        let windows: usize = counts.iter().sum();
        if windows == 0 {
            *scroll = Scroll::default();
            return Layout::default();
        }
        let selected = selected.unwrap_or(0).min(windows - 1);
        let pane = Some(self.pane());
        if self.kind == Kind::Single {
            return Layout {
                pane,
                ..Layout::default()
            };
        }
        let body = self.body();
        let lanes = self.lanes(counts, selected, scroll);
        let two = lanes.len() > 1;
        let free = self.width - 2.0 * SIDE - GAP - (LINE + PANE_INSET + self.pane);
        let lane = if two {
            ((free - GAP - LINE - LANE_INSET) / 2.0).floor()
        } else {
            free
        };
        let mut rows = Vec::new();
        for (i, &(start, end)) in lanes.iter().enumerate() {
            let x = SIDE + i as f32 * (lane + GAP + LINE + LANE_INSET);
            let tall = pack::height(counts, start, end, self.pitch, self.dense);
            let centred = if self.kind == Kind::Few {
                ((body.height - tall) / 2.0).floor().max(0.0)
            } else {
                0.0
            };
            let mut y = body.y + centred;
            for at in start..end {
                let rule = at > start && pack::starts_group(counts, at);
                if rule {
                    y += pack::group_gap(self.dense);
                }
                rows.push(Row {
                    rect: rect(x, y, lane, self.pitch - ROW_SPACE),
                    rule,
                });
                y += self.pitch;
            }
        }
        Layout {
            first: lanes.first().map_or(0, |l| l.0),
            rows,
            lane_line: two.then_some(SIDE + lane + GAP),
            pane,
        }
    }

    /// The flat ranges shown in each lane; keeps `selected` among them.
    fn lanes(&self, counts: &[usize], selected: usize, scroll: &mut Scroll) -> Vec<(usize, usize)> {
        let windows: usize = counts.iter().sum();
        let room = self.body().height;
        let one_fits = pack::height(counts, 0, windows, self.pitch, self.dense) <= room;
        let two = self.dense && (windows > ONE_LANE_MOST || !one_fits);
        if !two && one_fits {
            *scroll = Scroll::default();
            return vec![(0, windows)];
        }
        if two && let Some(split) = pack::fit(counts, self.pitch, true, room) {
            *scroll = Scroll::default();
            return vec![(0, split), (split, windows)];
        }
        let lanes = if two { 2 } else { 1 };
        let shown = |first| pack::fill(counts, first, lanes, self.pitch, self.dense, room);
        let end = |first| shown(first).last().map_or(first, |l| l.1);
        let mut first = scroll.0.min(selected);
        while first < selected && end(first) <= selected {
            first += 1;
        }
        // never leave room empty at the end
        while first > 0 && end(first - 1) == windows {
            first -= 1;
        }
        *scroll = Scroll(first);
        shown(first)
    }

    fn pane(&self) -> Pane {
        let body = self.body();
        let (line, x) = if self.kind == Kind::Single {
            (None, ((self.width - self.pane) / 2.0).floor())
        } else {
            let line = self.width - SIDE - self.pane - PANE_INSET - LINE;
            (Some(line), line + LINE + PANE_INSET)
        };
        let below = body.height - CAPTION - CAPTION_GAP;
        let height = (self.pane / SLOT_ASPECT).min(below).max(0.0);
        let width = self.pane.min(height * SLOT_ASPECT);
        let y = body.y + ((below - height) / 2.0).floor().max(0.0);
        Pane {
            line,
            caption: rect(x, y, self.pane, CAPTION),
            slot: rect(
                x + (self.pane - width) / 2.0,
                y + CAPTION + CAPTION_GAP,
                width,
                height,
            ),
        }
    }
}

impl Kind {
    fn of(windows: usize) -> Self {
        match windows {
            0 => Self::Empty,
            1 => Self::Single,
            2..=FEW_MOST => Self::Few,
            _ => Self::List,
        }
    }
}

/// The thumbnail's destination: `source` (physical px) fitted into `area` keeping its
/// aspect, centred. `None` for an empty source or area.
pub fn fit_preview(area: RectF, scale: f32, source: (i32, i32)) -> Option<PixelRect> {
    let left = (area.x * scale).round();
    let top = (area.y * scale).round();
    let width = (area.width * scale).round();
    let height = (area.height * scale).round();
    let (source_width, source_height) = (source.0 as f32, source.1 as f32);
    if source_width <= 0.0 || source_height <= 0.0 || width < 1.0 || height < 1.0 {
        return None;
    }
    let ratio = (width / source_width).min(height / source_height);
    let fitted_width = (source_width * ratio).round().clamp(1.0, width);
    let fitted_height = (source_height * ratio).round().clamp(1.0, height);
    Some(PixelRect {
        x: (left + ((width - fitted_width) / 2.0).floor()) as i32,
        y: (top + ((height - fitted_height) / 2.0).floor()) as i32,
        width: fitted_width as i32,
        height: fitted_height as i32,
    })
}
