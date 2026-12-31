//! Geometry for the `Columns` layout ("Spotlight columns"): one column per app,
//! with the selected column opened wide and the others slim.
//!
//! Invariants:
//! - When all columns fit in one row at a readable width, use one row; when they do not,
//!   wrap into a second row (never a third) before paging sideways.
//! - Both rows have the exact same height. The row without the selection shares its width
//!   evenly among its slim columns.
//! - Total strip width of each row stays constant whether that row holds the selection or not,
//!   so an opened column always contains the horizontal range where it was slim (both within
//!   a row and when moving from one row to the other), and every row keeps its exact `y`.
//! - Only whole columns are shown; when even two rows cannot fit every app, page sideways by
//!   whole pages/bands and report how many more apps lie on each side.
//! - One app only stays at the wide column width (never stretched across the screen).

use super::{
    Frame, HEADER, Kind, Layout, MARGIN, MAX_COL_TABS_ACTIVE, MAX_COL_TABS_OTHER, RectF, SIDE,
    Scroll, TAB_INDENT_COL, TAB_MORE_H, TAB_ROW_HEIGHT, TAB_ROW_STEP, TabRowBox, WindowTabsBox,
    rect,
};
use crate::settings::SwitcherLayout;

const BODY_TOP: f32 = 14.0;
const BODY_BOTTOM: f32 = 14.0;
const GAP: f32 = 8.0;
const ROW_BAND_GAP: f32 = 10.0;
const ROW_HEIGHT: f32 = 34.0;
const ROW_STEP: f32 = 36.0;
const ROW_INSET: f32 = 6.0;
const MAX_ROWS_ONE_BAND: usize = 11;
const MAX_ROWS_TWO_BANDS: usize = 6;
const WIDE_HEADER_H: f32 = 36.0;
const PREVIEW_TOP: f32 = 40.0;
const PREVIEW_HEIGHT_ONE: f32 = 200.0;
const PREVIEW_HEIGHT_TWO: f32 = 152.0;
const PREVIEW_HEIGHT_MIN: f32 = 56.0;
const PREVIEW_INSET: f32 = 12.0;
const PREVIEW_TO_ROWS: f32 = 8.0;
const COL_BOTTOM_PLAIN: f32 = 8.0;
const COL_BOTTOM_MORE: f32 = 22.0;
const PAGE_BAR: f32 = 24.0;
const SLIM_MIN: f32 = 124.0;
const SLIM_MAX: f32 = 168.0;
const WIDE_MIN: f32 = 360.0;
const WIDE_MAX: f32 = 440.0;
const WIDE_WANTED: f32 = 380.0;
const MIN_WIDTH: f32 = 640.0;
const MAX_WIDTH_COMPACT: f32 = 1340.0;
const MAX_WIDTH_LARGE: f32 = 1480.0;
const LARGE_FROM: f32 = 1500.0;
const EMPTY_W: f32 = 760.0;
const EMPTY_H: f32 = 360.0;
/// Maximum share of the work-area height reserved for tab-capable columns.
const TAB_WORK_HEIGHT_FRACTION: f32 = 0.70;
/// Maximum share of a column's height given to the preview when growing into spare room.
const TAB_PREVIEW_MAX_SHARE: f32 = 0.45;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnsMetrics {
    /// Width of each slim column in a full row (`0.0` when only 1 app fits or exists).
    pub slim: f32,
    /// Width of the opened wide column in a full row.
    pub wide: f32,
    /// Total strip width of a full row.
    pub full_strip: f32,
    /// Maximum whole columns per row band.
    pub cols_per_row: usize,
    /// Number of column row bands (`1` or `2`, never `3`).
    pub band_rows: usize,
    /// Maximum whole columns visible at once (`cols_per_row * band_rows`).
    pub max_visible_cols: usize,
    /// Maximum window rows shown inside each column before vertical scrolling.
    pub visible_rows: usize,
    /// Y offset from column top to the first row (identical for slim and wide columns).
    pub rows_top: f32,
    /// Y offset from column top to the preview slot.
    pub preview_top: f32,
    /// Height of the preview slot inside the wide column.
    pub preview_height: f32,
    /// Gap between adjacent columns.
    pub gap: f32,
    /// Height of one window row.
    pub row_height: f32,
    /// Vertical step between consecutive window rows.
    pub row_step: f32,
    /// Height of each column band (identical for upper and lower bands).
    pub band_height: f32,
    /// Bottom bar height reserved for sideways paging indicators (`0.0` when all columns fit).
    pub page_bar: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColumnBox {
    /// Index into the arranged `counts` slice (i.e. `View::columns`).
    pub index: usize,
    /// `0` for the upper band (or the only band), `1` for the lower band.
    pub band: usize,
    /// Position of this column within its band (`0..band_len`).
    pub band_col: usize,
    /// Full column card rect in logical window coordinates.
    pub rect: RectF,
    /// Preview slot centred between the single-line header and rows (16:9 at most),
    /// present on every visible column (small when slim, large when wide).
    pub preview: RectF,
    pub wide: bool,
    /// Index inside this column of the first visible window row (or first entry when tabs show).
    pub first_row: usize,
    /// Total windows in this column.
    pub total_rows: usize,
    /// Visible whole window row rectangles in logical window coordinates.
    pub rows: Vec<RectF>,
    /// Visible window rows paired with their `row_idx` inside this column.
    pub window_rows: Vec<(usize, RectF)>,
    /// Visible tab strips beneath each window row in the wide column.
    pub window_tabs: Vec<(usize, WindowTabsBox)>,
    /// Number of vertical entries hidden above the column viewport.
    pub hidden_above: usize,
    /// Number of vertical entries hidden below the column viewport.
    pub hidden_below: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColumnsLayout {
    /// Index of the first visible column in `counts`.
    pub first_column: usize,
    /// Number of visible columns in the upper band (for Up/Down band jumps).
    pub top_count: usize,
    /// Number of visible columns in the lower band (`0` when single-band).
    pub bottom_count: usize,
    /// Number of hidden columns to the left.
    pub more_left: usize,
    /// Number of hidden columns to the right.
    pub more_right: usize,
    /// Visible whole columns only.
    pub columns: Vec<ColumnBox>,
    /// Preview slot inside the wide column.
    pub preview: Option<RectF>,
}

/// Computes the preview slot centred between the single-line header and rows inside a column
/// at `(col_x, band_y)` of width `col_w`, capped at 16:9 aspect with `PREVIEW_INSET` horizontal
/// margin so the preview stays inside the column at both slim and wide widths.
pub fn column_preview_slot(
    col_x: f32,
    band_y: f32,
    col_w: f32,
    preview_top: f32,
    preview_height: f32,
) -> RectF {
    let avail_w = (col_w - 2.0 * PREVIEW_INSET).max(1.0);
    let avail_h = preview_height.max(1.0);
    let slot_h = (avail_w * 9.0 / 16.0).min(avail_h).max(1.0);
    let slot_w = (slot_h * 16.0 / 9.0).min(avail_w).max(1.0);
    rect(
        col_x + (col_w - slot_w) * 0.5,
        band_y + preview_top + (avail_h - slot_h) * 0.5,
        slot_w,
        slot_h,
    )
}

/// Computes `(strip_w, slim_selected, wide_selected, even_unselected)` for a band holding
/// `k` columns within `max_strip`.
///
/// Guarantees:
/// - `wide_selected + (k - 1) * (slim_selected + GAP) == strip_w` (within 0 px)
/// - `k * even_unselected + (k - 1) * GAP == strip_w` (within 0 px)
/// - `slim_selected <= even_unselected <= wide_selected`
///
/// Because both states share the EXACT same `strip_w` and `slim <= even <= wide`, any column
/// `i` transitioning from unselected (`even`) or slim (`slim`) to wide (`wide`) strictly
/// contains its previous horizontal span!
fn band_widths(k: usize, max_strip: f32, default_slim: f32, default_wide: f32) -> (f32, f32, f32) {
    if k <= 1 {
        let w = default_wide.min(max_strip).max(1.0);
        return (w, 0.0, w);
    }
    let others = (k - 1) as f32;
    let gaps = others * GAP;
    let cap = WIDE_MAX + others * (SLIM_MAX + GAP);
    let strip = max_strip.min(cap).max(1.0);
    // Keep slim <= even <= wide cleanly even on tight widths.
    let slim = default_slim
        .min(((strip - WIDE_MIN - gaps) / others).floor().max(1.0))
        .max(1.0);
    let wide = (strip - others * (slim + GAP)).max(slim);
    let actual_strip = wide + others * (slim + GAP);
    (actual_strip, slim, wide)
}

pub(super) fn frame(
    work_width: f32,
    work_height: f32,
    counts: &[usize],
    max_tab_app_windows: usize,
) -> Frame {
    let room_w = (work_width - 2.0 * MARGIN).floor().max(1.0);
    let room_h = (work_height - 2.0 * MARGIN).floor().max(1.0);

    if counts.is_empty() || counts.iter().sum::<usize>() == 0 {
        return Frame {
            mode: SwitcherLayout::Columns,
            width: EMPTY_W.min(room_w),
            height: EMPTY_H.min(room_h),
            kind: Kind::Empty,
            dense: false,
            pitch: ROW_STEP,
            pane: 0.0,
            top: BODY_TOP,
            bottom: BODY_BOTTOM,
            grid: None,
            columns: None,
        };
    }

    let apps = counts.len();
    let max_cap = if work_width >= LARGE_FROM {
        MAX_WIDTH_LARGE
    } else {
        MAX_WIDTH_COMPACT
    };
    let max_popup_w = max_cap.min(room_w);
    let max_inner_w = (max_popup_w - 2.0 * SIDE).max(1.0);

    // How many whole columns fit in one row at their slimmest readable width?
    let wide_floor = WIDE_MIN.min(max_inner_w);
    let max_others = if apps <= 1 || max_inner_w <= wide_floor {
        0
    } else {
        ((max_inner_w - wide_floor) / (SLIM_MIN + GAP))
            .floor()
            .max(0.0) as usize
    };
    let max_per_row = (max_others + 1).max(1);

    // Use a second row when all apps do not fit in one row AND there is enough vertical room
    // for two readable bands (each band needs at least header + min preview + 1 row + footer).
    let min_one_band_h =
        PREVIEW_TOP + PREVIEW_HEIGHT_MIN + PREVIEW_TO_ROWS + ROW_STEP + COL_BOTTOM_MORE;
    let base_chrome = HEADER + BODY_TOP + BODY_BOTTOM;
    let can_two_bands = (room_h - base_chrome - PAGE_BAR - ROW_BAND_GAP) >= 2.0 * min_one_band_h;
    let band_rows = if apps > max_per_row && can_two_bands {
        2
    } else {
        1
    };

    // For two bands that hold all apps without paging, balance columns across the two rows
    // (e.g. 9 apps -> 5 + 4 instead of 7 + 2). When paging is needed, fill `max_per_row` per row.
    let cols_per_row = if band_rows == 1 {
        apps.min(max_per_row)
    } else if apps <= 2 * max_per_row {
        apps.div_ceil(2)
    } else {
        max_per_row
    };
    let max_visible_cols = (cols_per_row * band_rows).min(apps).max(1);
    let has_col_paging = max_visible_cols < apps;
    let page_bar = if has_col_paging { PAGE_BAR } else { 0.0 };

    let (slim, wide) = if cols_per_row == 1 {
        (0.0, WIDE_MAX.min(max_inner_w).floor().max(1.0))
    } else {
        let others = (cols_per_row - 1) as f32;
        let slim = ((max_inner_w - WIDE_WANTED - others * GAP) / others)
            .floor()
            .clamp(SLIM_MIN, SLIM_MAX);
        let wide = (max_inner_w - others * (slim + GAP))
            .floor()
            .clamp(wide_floor, WIDE_MAX)
            .min((max_inner_w - others * (slim + GAP)).floor().max(1.0));
        (slim, wide)
    };
    let full_strip = wide + cols_per_row.saturating_sub(1) as f32 * (slim + GAP);
    let popup_w = (full_strip + 2.0 * SIDE)
        .max(MIN_WIDTH.min(room_w))
        .min(room_w)
        .floor();

    // Vertical sizing: both bands share the exact same height.
    let most = counts.iter().copied().max().unwrap_or(1).max(1);
    let chrome = HEADER + BODY_TOP + BODY_BOTTOM + page_bar;
    let band_gaps = if band_rows == 2 { ROW_BAND_GAP } else { 0.0 };
    let max_band_h = ((room_h - chrome - band_gaps) / band_rows as f32)
        .floor()
        .max(1.0);
    let target_preview_h = if band_rows == 2 {
        PREVIEW_HEIGHT_TWO
    } else {
        PREVIEW_HEIGHT_ONE
    };
    let max_rows_cap = if band_rows == 2 {
        MAX_ROWS_TWO_BANDS
    } else {
        MAX_ROWS_ONE_BAND
    };

    let base_top = PREVIEW_TOP + target_preview_h + PREVIEW_TO_ROWS;
    let fit_plain = ((max_band_h - base_top - COL_BOTTOM_PLAIN) / ROW_STEP)
        .floor()
        .max(0.0) as usize;
    let will_overflow_rows = most > max_rows_cap || most > fit_plain;
    let col_bottom = if will_overflow_rows {
        COL_BOTTOM_MORE
    } else {
        COL_BOTTOM_PLAIN
    };

    let base_preview_height = {
        let needed_for_one_row = PREVIEW_TOP + PREVIEW_TO_ROWS + ROW_STEP + col_bottom;
        let avail_preview = (max_band_h - needed_for_one_row).floor();
        if avail_preview >= target_preview_h {
            target_preview_h
        } else {
            avail_preview.clamp(
                PREVIEW_HEIGHT_MIN.min(avail_preview.max(1.0)),
                target_preview_h,
            )
        }
    };
    let base_rows_top = PREVIEW_TOP + base_preview_height + PREVIEW_TO_ROWS;
    let fit_rows = ((max_band_h - base_rows_top - col_bottom) / ROW_STEP)
        .floor()
        .max(1.0) as usize;
    let base_visible_rows = most.min(max_rows_cap).min(fit_rows).max(1);
    let actual_bottom = if most > base_visible_rows || max_tab_app_windows > 0 {
        COL_BOTTOM_MORE
    } else {
        COL_BOTTOM_PLAIN
    };
    let rows_area_h = base_visible_rows as f32 * ROW_STEP;

    // With no browser/tab-capable app, keep the exact non-tab geometry unchanged.
    // With tab-capable apps, reserve for the windows of the largest tab-capable app plus
    // 8 tab rows (capped at ~70% of the work area), and give spare height to the preview
    // up to ~45% of the column height while a 16:9 window still fits the preview width.
    let (preview_height, band_height) = if max_tab_app_windows > 0 {
        let max_tab_popup_h = (work_height * TAB_WORK_HEIGHT_FRACTION).floor().min(room_h);
        let max_tab_band_h = ((max_tab_popup_h - chrome - band_gaps) / band_rows as f32)
            .floor()
            .max(1.0);
        let plain_band_h = (base_rows_top + rows_area_h + actual_bottom)
            .ceil()
            .min(max_band_h);
        let cap_band_h = max_tab_band_h.max(plain_band_h).min(max_band_h);

        let tab_win_rows = max_tab_app_windows.min(max_rows_cap).max(1);
        let tab_rows_h =
            tab_win_rows as f32 * ROW_STEP + MAX_COL_TABS_ACTIVE as f32 * TAB_ROW_STEP + TAB_MORE_H;
        let target_rows_h = rows_area_h.max(tab_rows_h);
        let fixed_h = PREVIEW_TOP + PREVIEW_TO_ROWS + target_rows_h + actual_bottom;

        let preview_w = (wide - 2.0 * PREVIEW_INSET).max(1.0);
        let aspect_16_9_h = (preview_w * 9.0 / 16.0).floor();

        if fixed_h + base_preview_height <= cap_band_h {
            let spare_for_preview = (cap_band_h - fixed_h).floor();
            let max_by_share =
                (fixed_h * TAB_PREVIEW_MAX_SHARE / (1.0 - TAB_PREVIEW_MAX_SHARE)).floor();
            let max_preview = spare_for_preview.min(max_by_share).min(aspect_16_9_h);
            let grown = base_preview_height.max(max_preview);
            let bh = (fixed_h + grown).ceil().min(cap_band_h);
            (grown, bh)
        } else {
            let bh = cap_band_h;
            let max_by_share = (bh * TAB_PREVIEW_MAX_SHARE).floor();
            let max_for_one_row = (bh - PREVIEW_TOP - PREVIEW_TO_ROWS - ROW_STEP - actual_bottom)
                .floor()
                .max(1.0);
            let ph = base_preview_height
                .min(max_by_share.max(PREVIEW_HEIGHT_MIN))
                .min(max_for_one_row)
                .max(PREVIEW_HEIGHT_MIN.min(max_for_one_row));
            (ph, bh)
        }
    } else {
        let bh = (base_rows_top + rows_area_h + actual_bottom)
            .ceil()
            .min(max_band_h);
        (base_preview_height, bh)
    };
    let rows_top = PREVIEW_TOP + preview_height + PREVIEW_TO_ROWS;
    let fit_rows_final = ((band_height - rows_top - actual_bottom) / ROW_STEP)
        .floor()
        .max(1.0) as usize;
    let visible_rows = most.min(max_rows_cap).min(fit_rows_final).max(1);
    let popup_h = (chrome + band_rows as f32 * band_height + band_gaps)
        .min(room_h)
        .floor();

    Frame {
        mode: SwitcherLayout::Columns,
        width: popup_w,
        height: popup_h,
        kind: Kind::List,
        dense: false,
        pitch: ROW_STEP,
        pane: 0.0,
        top: BODY_TOP,
        bottom: BODY_BOTTOM,
        grid: None,
        columns: Some(ColumnsMetrics {
            slim,
            wide,
            full_strip,
            cols_per_row,
            band_rows,
            max_visible_cols,
            visible_rows,
            rows_top,
            preview_top: PREVIEW_TOP,
            preview_height,
            gap: GAP,
            row_height: ROW_HEIGHT,
            row_step: ROW_STEP,
            band_height,
            page_bar,
        }),
    }
}

#[derive(Clone, Copy)]
enum ColEntry {
    Window {
        row_idx: usize,
    },
    Tab {
        row_idx: usize,
        tab_pos: usize,
    },
    TabMore {
        row_idx: usize,
        above: usize,
        below: usize,
    },
}

impl ColEntry {
    fn height(self, row_step: f32) -> f32 {
        match self {
            ColEntry::Window { .. } => row_step,
            ColEntry::Tab { .. } => TAB_ROW_STEP,
            ColEntry::TabMore { .. } => TAB_MORE_H,
        }
    }
}

/// Arranges visible whole columns in 1 or 2 bands, placing indented tab rows beneath each
/// window in the opened wide column when `tab_counts` is populated.
#[allow(clippy::too_many_arguments)]
pub(super) fn arrange_with_tabs(
    frame: &Frame,
    counts: &[usize],
    tab_counts: &[Vec<usize>],
    searching: bool,
    selected: Option<(usize, usize)>,
    selected_tab: Option<usize>,
    open_tabs: &[(usize, usize)],
    open_column: Option<usize>,
    pin_scroll: bool,
    scroll: &mut Scroll,
) -> Layout {
    let Some(m) = frame.columns else {
        *scroll = Scroll::default();
        return Layout::default();
    };
    if counts.is_empty() || counts.iter().sum::<usize>() == 0 {
        *scroll = Scroll::default();
        return Layout::default();
    }

    let n = counts.len();
    let (sel_col, sel_row) = selected.unwrap_or((0, 0));
    let sel_col = sel_col.min(n - 1);
    let sel_row = sel_row.min(counts[sel_col].saturating_sub(1));
    let wide_col = open_column.unwrap_or(sel_col).min(n - 1);

    // Sideways paging by whole columns (never partial columns).
    let shown = n.min(m.max_visible_cols);
    let mut first_col = scroll.first_column.min(n - shown);
    if sel_col < first_col {
        first_col = sel_col;
    } else if sel_col >= first_col + shown {
        first_col = sel_col + 1 - shown;
    }
    scroll.first_column = first_col;

    let wide_col = if wide_col >= first_col && wide_col < first_col + shown {
        wide_col
    } else {
        sel_col
    };

    let same_column = scroll.row_column == wide_col;
    if !same_column {
        scroll.row_column = wide_col;
        scroll.first_row = 0;
    }

    // Update inner tab scrolling for the selected window in the wide column.
    let wide_count = counts[wide_col];
    let wide_has_tabs = tab_counts
        .get(wide_col)
        .is_some_and(|v| v.iter().any(|&c| c > 0));
    if sel_col == wide_col && !searching && !(pin_scroll && same_column) {
        let tc = tab_counts
            .get(wide_col)
            .and_then(|v| v.get(sel_row))
            .copied()
            .unwrap_or(0);
        if tc > MAX_COL_TABS_ACTIVE {
            if scroll.tab_window != (wide_col, sel_row) {
                scroll.tab_window = (wide_col, sel_row);
                scroll.first_tab = 0;
            }
            if let Some(tab_pos) = selected_tab {
                let lowest = (tab_pos + 1).saturating_sub(MAX_COL_TABS_ACTIVE);
                scroll.first_tab = scroll
                    .first_tab
                    .clamp(lowest, tab_pos)
                    .min(tc.saturating_sub(MAX_COL_TABS_ACTIVE));
            } else {
                scroll.first_tab = scroll.first_tab.min(tc.saturating_sub(MAX_COL_TABS_ACTIVE));
            }
        }
    }

    // Split visible columns across 1 or 2 bands (balanced when fewer than a full page).
    let (top_count, bottom_count) = if m.band_rows == 1 || shown <= m.cols_per_row {
        (shown, 0)
    } else {
        let top = shown.div_ceil(2).min(m.cols_per_row);
        (top, shown - top)
    };

    let body = frame.body();
    let max_inner = (frame.width - 2.0 * SIDE).max(1.0);
    let band_specs: [(usize, usize, usize); 2] = [
        (0, first_col, top_count),
        (1, first_col + top_count, bottom_count),
    ];

    let mut columns = Vec::with_capacity(shown);
    let mut preview = None;

    for (band, start, band_len) in band_specs {
        if band_len == 0 {
            continue;
        }
        let band_y = body.y + band as f32 * (m.band_height + ROW_BAND_GAP);
        let has_wide = wide_col >= start && wide_col < start + band_len;
        let (strip_w, slim_w, wide_w) =
            band_widths(band_len, m.full_strip.min(max_inner), m.slim, m.wide);
        let origin = ((frame.width - strip_w) / 2.0).floor().max(SIDE);
        let even_w = if band_len > 0 {
            (strip_w - band_len.saturating_sub(1) as f32 * m.gap) / band_len as f32
        } else {
            0.0
        };

        let mut x = origin;
        for local in 0..band_len {
            let col_idx = start + local;
            let wide = has_wide && col_idx == wide_col;
            let width = if has_wide {
                if wide { wide_w } else { slim_w }
            } else if local + 1 == band_len {
                (origin + strip_w - x).max(1.0)
            } else {
                even_w
            };
            let total_rows = counts[col_idx];
            let rows_y0 = band_y + m.rows_top;

            if wide && wide_has_tabs {
                let mut entries: Vec<ColEntry> = Vec::new();
                let mut sel_entry: Option<usize> = None;
                for row_idx in 0..wide_count {
                    let win_entry = entries.len();
                    entries.push(ColEntry::Window { row_idx });
                    let is_sel_win = sel_col == wide_col && sel_row == row_idx;
                    if is_sel_win && selected_tab.is_none() {
                        sel_entry = Some(win_entry);
                    }
                    let tc = tab_counts
                        .get(wide_col)
                        .and_then(|v| v.get(row_idx))
                        .copied()
                        .unwrap_or(0);
                    let is_open = if open_tabs.is_empty() {
                        is_sel_win
                    } else {
                        open_tabs.contains(&(wide_col, row_idx))
                    };
                    if tc > 0 {
                        let cap = if searching {
                            tc
                        } else if is_open {
                            MAX_COL_TABS_ACTIVE
                        } else {
                            MAX_COL_TABS_OTHER
                        };
                        let (first_tab, take) = if !searching && is_open && tc > cap {
                            let ft = if scroll.tab_window == (wide_col, row_idx) {
                                scroll.first_tab.min(tc - cap)
                            } else {
                                0
                            };
                            (ft, cap)
                        } else {
                            (0, tc.min(cap))
                        };
                        for tab_pos in first_tab..first_tab + take {
                            let e_idx = entries.len();
                            entries.push(ColEntry::Tab { row_idx, tab_pos });
                            if is_sel_win && selected_tab == Some(tab_pos) {
                                sel_entry = Some(e_idx);
                            }
                        }
                        if !searching && tc > cap {
                            entries.push(ColEntry::TabMore {
                                row_idx,
                                above: first_tab,
                                below: tc.saturating_sub(first_tab + take),
                            });
                        }
                    }
                }

                let total_h: f32 = entries.iter().map(|e| e.height(m.row_step)).sum();
                let plain_avail = (m.band_height - m.rows_top - COL_BOTTOM_PLAIN).max(m.row_step);
                let avail_h = if total_h <= plain_avail + 0.01 {
                    plain_avail
                } else {
                    (m.band_height - m.rows_top - COL_BOTTOM_MORE).max(m.row_step)
                };

                let fits_from = |start_e: usize| -> usize {
                    let mut used = 0.0;
                    let mut end_e = start_e;
                    while end_e < entries.len() {
                        let h = entries[end_e].height(m.row_step);
                        if end_e > start_e && used + h > avail_h + 0.01 {
                            break;
                        }
                        used += h;
                        end_e += 1;
                    }
                    end_e
                };

                let mut first_e = scroll.first_row.min(entries.len().saturating_sub(1));
                if !(pin_scroll && same_column) {
                    if let Some(target) = sel_entry {
                        if target < first_e {
                            first_e = target;
                        }
                        while first_e < target && fits_from(first_e) <= target {
                            first_e += 1;
                        }
                    }
                    while first_e > 0 && fits_from(first_e - 1) == entries.len() {
                        first_e -= 1;
                    }
                }
                scroll.first_row = first_e;
                let end_e = fits_from(first_e);

                let mut window_rows: Vec<(usize, RectF)> = Vec::new();
                let mut window_tabs: Vec<(usize, WindowTabsBox)> = Vec::new();
                let mut y = rows_y0;
                let row_w = (width - 2.0 * ROW_INSET).max(1.0);
                let tab_x = x + ROW_INSET + TAB_INDENT_COL;
                let tab_w = (row_w - TAB_INDENT_COL).max(1.0);

                for &entry in &entries[first_e..end_e] {
                    match entry {
                        ColEntry::Window { row_idx } => {
                            window_rows
                                .push((row_idx, rect(x + ROW_INSET, y, row_w, m.row_height)));
                            y += m.row_step;
                        }
                        ColEntry::Tab { row_idx, tab_pos } => {
                            let r = rect(tab_x, y, tab_w, TAB_ROW_HEIGHT);
                            if let Some((_, wt)) =
                                window_tabs.iter_mut().find(|(ri, _)| *ri == row_idx)
                            {
                                wt.rows.push(TabRowBox {
                                    tab_index: tab_pos,
                                    rect: r,
                                });
                            } else {
                                window_tabs.push((
                                    row_idx,
                                    WindowTabsBox {
                                        rows: vec![TabRowBox {
                                            tab_index: tab_pos,
                                            rect: r,
                                        }],
                                        more: None,
                                    },
                                ));
                            }
                            y += TAB_ROW_STEP;
                        }
                        ColEntry::TabMore {
                            row_idx,
                            above,
                            below,
                        } => {
                            let r = rect(tab_x, y, tab_w, TAB_MORE_H - 2.0);
                            if let Some((_, wt)) =
                                window_tabs.iter_mut().find(|(ri, _)| *ri == row_idx)
                            {
                                wt.more = Some((r, above, below));
                            } else {
                                window_tabs.push((
                                    row_idx,
                                    WindowTabsBox {
                                        rows: Vec::new(),
                                        more: Some((r, above, below)),
                                    },
                                ));
                            }
                            y += TAB_MORE_H;
                        }
                    }
                }
                let rows: Vec<RectF> = window_rows.iter().map(|(_, r)| *r).collect();
                let first_vis_win = window_rows.first().map_or(0, |(ri, _)| *ri);
                let ph = m
                    .preview_height
                    .min((m.band_height - WIDE_HEADER_H).max(1.0));
                let col_preview = column_preview_slot(x, band_y, width, m.preview_top, ph);
                preview = Some(col_preview);
                columns.push(ColumnBox {
                    index: col_idx,
                    band,
                    band_col: local,
                    rect: rect(x, band_y, width, m.band_height),
                    preview: col_preview,
                    wide: true,
                    first_row: first_vis_win,
                    total_rows,
                    rows,
                    window_rows,
                    window_tabs,
                    hidden_above: first_e,
                    hidden_below: entries.len().saturating_sub(end_e),
                });
            } else {
                if wide {
                    if sel_col == wide_col {
                        let lowest = (sel_row + 1).saturating_sub(m.visible_rows);
                        scroll.first_row = scroll
                            .first_row
                            .clamp(lowest, sel_row)
                            .min(wide_count.saturating_sub(m.visible_rows));
                    } else {
                        scroll.first_row = scroll
                            .first_row
                            .min(wide_count.saturating_sub(m.visible_rows));
                    }
                }
                let first_row = if wide { scroll.first_row } else { 0 };
                let visible_count = total_rows.saturating_sub(first_row).min(m.visible_rows);
                let window_rows: Vec<(usize, RectF)> = (0..visible_count)
                    .map(|i| {
                        (
                            first_row + i,
                            rect(
                                x + ROW_INSET,
                                rows_y0 + i as f32 * m.row_step,
                                (width - 2.0 * ROW_INSET).max(1.0),
                                m.row_height,
                            ),
                        )
                    })
                    .collect();
                let rows: Vec<RectF> = window_rows.iter().map(|(_, r)| *r).collect();
                let ph = m
                    .preview_height
                    .min((m.band_height - WIDE_HEADER_H).max(1.0));
                let col_preview = column_preview_slot(x, band_y, width, m.preview_top, ph);
                if wide {
                    preview = Some(col_preview);
                }
                columns.push(ColumnBox {
                    index: col_idx,
                    band,
                    band_col: local,
                    rect: rect(x, band_y, width, m.band_height),
                    preview: col_preview,
                    wide,
                    first_row,
                    total_rows,
                    rows,
                    window_rows,
                    window_tabs: Vec::new(),
                    hidden_above: first_row,
                    hidden_below: total_rows.saturating_sub(first_row + visible_count),
                });
            }
            x += width + m.gap;
        }
    }

    Layout {
        first: 0,
        rows: Vec::new(),
        lane_line: None,
        pane: None,
        page: None,
        columns: Some(ColumnsLayout {
            first_column: first_col,
            top_count,
            bottom_count,
            more_left: first_col,
            more_right: n.saturating_sub(first_col + shown),
            columns,
            preview,
        }),
        folded: None,
    }
}
