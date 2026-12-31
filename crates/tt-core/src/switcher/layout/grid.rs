//! Grid geometry for the `Thumbnails` layout (Direction C without the large preview pane).
//!
//! Every visible card fits wholly inside the body so live DWM thumbnails are never clipped.
//! Paging moves by whole pages; cards grow larger when there are few windows.

use super::{Frame, HEADER, Kind, Layout, MARGIN, PageInfo, Row, SIDE, Scroll, rect};
use crate::settings::SwitcherLayout;

const BODY_TOP: f32 = 16.0;
const BODY_BOTTOM: f32 = 16.0;
const PAGE_BAR: f32 = 28.0;
const SLOT_ASPECT: f32 = 1.6;
const GAP_NORMAL: f32 = 12.0;
const GAP_TIGHT: f32 = 8.0;
const PAD_NORMAL: f32 = 10.0;
const PAD_TIGHT: f32 = 8.0;
/// Below the thumbnail slot: 6 px gap + 20 px digit/icon row + 4 px gap + 38 px 2-line title.
pub(crate) const CARD_FOOTER: f32 = 68.0;
const MIN_CARD_W: f32 = 156.0;
const MIN_SLOT_H: f32 = 84.0;
const EMPTY_W: f32 = 760.0;
const EMPTY_H: f32 = 360.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridMetrics {
    pub cols: usize,
    pub visible_rows: usize,
    pub card_width: f32,
    pub card_height: f32,
    pub slot_pad: f32,
    pub slot_width: f32,
    pub slot_height: f32,
    pub gap: f32,
    pub has_page_bar: bool,
}

impl GridMetrics {
    pub fn per_page(self) -> usize {
        (self.cols * self.visible_rows).max(1)
    }
}

/// Desired `(cols, target_card_width)` for `windows` before work-area capping.
fn target_grid(windows: usize, room_w: f32) -> (usize, f32) {
    match windows {
        0 | 1 => (1, 540.0),
        2 => (2, 360.0),
        3 => (3, 290.0),
        4 => (2, 320.0),
        5..=6 => (3, 280.0),
        7..=12 => (4, if room_w >= 1300.0 { 268.0 } else { 236.0 }),
        _ => {
            if room_w >= 1200.0 {
                (5, 256.0)
            } else if room_w >= 880.0 {
                (4, 224.0)
            } else if room_w >= 580.0 {
                (3, 200.0)
            } else {
                (2, 180.0)
            }
        }
    }
}

pub(super) fn frame(work_width: f32, work_height: f32, windows: usize) -> Frame {
    let room_w = (work_width - 2.0 * MARGIN).floor().max(1.0);
    let room_h = (work_height - 2.0 * MARGIN).floor().max(1.0);

    if windows == 0 {
        return Frame {
            mode: SwitcherLayout::Thumbnails,
            width: EMPTY_W.min(room_w),
            height: EMPTY_H.min(room_h),
            kind: Kind::Empty,
            dense: false,
            pitch: 38.0,
            pane: 0.0,
            top: BODY_TOP,
            bottom: BODY_BOTTOM,
            grid: None,
            columns: None,
        };
    }

    let gap = if room_w < 700.0 {
        GAP_TIGHT
    } else {
        GAP_NORMAL
    };
    let avail_w = (room_w - 2.0 * SIDE).max(1.0);
    let avail_h = (room_h - HEADER - BODY_TOP - BODY_BOTTOM).max(1.0);

    let (want_cols, want_card_w) = target_grid(windows, room_w);
    let max_cols_w = ((avail_w + gap) / (MIN_CARD_W + gap)).floor().max(1.0) as usize;
    let cols = want_cols.min(max_cols_w).min(windows).max(1);
    let total_rows = windows.div_ceil(cols);

    let max_card_w = ((avail_w - (cols - 1) as f32 * gap) / cols as f32)
        .floor()
        .max(1.0);
    let mut card_w = want_card_w.min(max_card_w);
    let pad = if card_w < 190.0 {
        PAD_TIGHT
    } else {
        PAD_NORMAL
    };
    let v_chrome = 2.0 * pad + CARD_FOOTER;

    // Try fitting every row on a single page first (shrink card height slightly if needed,
    // down to MIN_SLOT_H).
    let slot_w_of = |cw: f32| (cw - 2.0 * pad).max(1.0);
    let natural_card_h = (slot_w_of(card_w) / SLOT_ASPECT).floor() + v_chrome;
    let all_rows_max_card_h =
        ((avail_h - (total_rows - 1) as f32 * gap) / total_rows as f32).floor();

    let (visible_rows, card_h, has_page_bar) = if all_rows_max_card_h >= MIN_SLOT_H + v_chrome {
        let ch = natural_card_h.min(all_rows_max_card_h);
        // Keep card width consistent with height when height was the tighter bound (e.g. 1–3 windows).
        let max_slot_h = (ch - v_chrome).max(1.0);
        let max_cw_from_h = (max_slot_h * SLOT_ASPECT).floor() + 2.0 * pad;
        card_w = card_w.min(max_cw_from_h).max(MIN_CARD_W.min(max_card_w));
        (total_rows, ch, false)
    } else if total_rows == 1 {
        // Extreme low work area with only 1 row: never page a single row, shrink card to fit.
        let ch = avail_h.floor().max(v_chrome + 16.0).min(avail_h.floor());
        (1, ch, false)
    } else {
        // Paged: reserve PAGE_BAR at bottom and pack whole rows only.
        let grid_h = (avail_h - PAGE_BAR).max(1.0);
        let min_row_h = MIN_SLOT_H + v_chrome;
        let max_rows_h = ((grid_h + gap) / (min_row_h + gap)).floor().max(1.0) as usize;
        let visible_rows = max_rows_h.min(total_rows).max(1);
        let max_ch = ((grid_h - (visible_rows - 1) as f32 * gap) / visible_rows as f32)
            .floor()
            .max(1.0);
        let ch = natural_card_h.min(max_ch);
        (visible_rows, ch, visible_rows < total_rows)
    };

    let slot_w = (card_w - 2.0 * pad).max(1.0);
    let slot_h = (card_h - v_chrome)
        .max(1.0)
        .min((slot_w / SLOT_ASPECT).ceil());
    // Re-center width/height tightly around the actual cards.
    let grid_w = cols as f32 * card_w + (cols - 1) as f32 * gap;
    let grid_h = visible_rows as f32 * card_h + (visible_rows - 1) as f32 * gap;
    let page_bar = if has_page_bar { PAGE_BAR } else { 0.0 };

    let width = (2.0 * SIDE + grid_w).min(room_w);
    let height = (HEADER + BODY_TOP + BODY_BOTTOM + grid_h + page_bar).min(room_h);

    Frame {
        mode: SwitcherLayout::Thumbnails,
        width,
        height,
        kind: Kind::List,
        dense: false,
        pitch: card_h,
        pane: 0.0,
        top: BODY_TOP,
        bottom: BODY_BOTTOM,
        grid: Some(GridMetrics {
            cols,
            visible_rows,
            card_width: card_w,
            card_height: card_h,
            slot_pad: pad,
            slot_width: slot_w,
            slot_height: slot_h,
            gap,
            has_page_bar,
        }),
        columns: None,
    }
}

pub(super) fn arrange(
    frame: &Frame,
    windows: usize,
    selected: usize,
    scroll: &mut Scroll,
) -> Layout {
    let Some(g) = frame.grid else {
        *scroll = Scroll::default();
        return Layout::default();
    };
    if windows == 0 {
        *scroll = Scroll::default();
        return Layout::default();
    }
    let per_page = g.per_page();
    let pages = windows.div_ceil(per_page);
    let page = (selected / per_page).min(pages - 1);
    let first = page * per_page;
    let end = (first + per_page).min(windows);
    scroll.first = first;

    let body = frame.body();
    let shown_count = end - first;
    let shown_cols = shown_count.min(g.cols);
    let row_w = shown_cols as f32 * g.card_width + shown_cols.saturating_sub(1) as f32 * g.gap;
    let start_x = body.x + ((body.width - row_w) / 2.0).floor().max(0.0);

    let shown_rows = shown_count.div_ceil(g.cols);
    let page_bar = if pages > 1 { PAGE_BAR } else { 0.0 };
    let grid_avail_h = (body.height - page_bar).max(0.0);
    let grid_h = shown_rows as f32 * g.card_height + shown_rows.saturating_sub(1) as f32 * g.gap;
    let start_y = body.y + ((grid_avail_h - grid_h) / 2.0).floor().max(0.0);

    let mut rows = Vec::with_capacity(shown_count);
    for i in 0..shown_count {
        let r = i / g.cols;
        let c = i % g.cols;
        let x = start_x + c as f32 * (g.card_width + g.gap);
        let y = start_y + r as f32 * (g.card_height + g.gap);
        let slot = rect(x + g.slot_pad, y + g.slot_pad, g.slot_width, g.slot_height);
        rows.push(Row {
            rect: rect(x, y, g.card_width, g.card_height),
            rule: false,
            slot: Some(slot),
        });
    }

    let page_info = (pages > 1).then_some(PageInfo {
        page,
        pages,
        more: windows.saturating_sub(end),
    });

    Layout {
        first,
        rows,
        lane_line: None,
        pane: None,
        page: page_info,
        columns: None,
        folded: None,
    }
}

/// Up/Down navigation in a grid of `cols` columns over `flat`: moves to the nearest card
/// in the next or previous row (wrapping from last row to first and vice versa).
pub(crate) fn vertical_step(flat: &[isize], id: isize, cols: usize, up: bool) -> Option<isize> {
    if flat.is_empty() || cols == 0 {
        return None;
    }
    let idx = flat.iter().position(|&w| w == id)?;
    let total_rows = flat.len().div_ceil(cols);
    if total_rows <= 1 {
        return Some(id);
    }
    let row = idx / cols;
    let col = idx % cols;
    let next_row = if up {
        (row + total_rows - 1) % total_rows
    } else {
        (row + 1) % total_rows
    };
    let target = (next_row * cols + col).min(flat.len() - 1);
    flat.get(target).copied()
}
