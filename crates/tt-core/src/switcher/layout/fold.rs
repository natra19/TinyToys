//! Folding list geometry for `List` and `Compact` layouts.
//!
//! - One header line per app (with window title when the app has 1 window, or app name +
//!   count badge when it has 2+ windows).
//! - Unfolded multi-window apps show indented child window rows beneath, capped at 6 visible
//!   rows (with a "+N more" line when there are others) while not searching; during search,
//!   folding is off and all matching windows appear unfolded.
//! - Popup size is chosen once on open for all apps folded plus one unfolded group of the
//!   largest size that will be shown.
//! - On hover unfold, groups above the hovered app keep their height so the line under a
//!   resting pointer never moves.

use super::{
    Frame, GAP, HEADER, Kind, LARGE_FROM, LINE, Layout, MARGIN, MAX_LIST_TABS, MIN_HEIGHT,
    PANE_INSET, PANE_LEAST, Pane, ROW_SPACE, RectF, SIDE, Scroll, TAB_INDENT_LIST, TAB_MORE_H,
    TAB_ROW_HEIGHT, TAB_ROW_STEP, TabRowBox, WindowTabsBox, rect,
};
use crate::settings::SwitcherLayout;

/// Maximum indented child window rows shown per unfolded app when not searching.
pub const MAX_UNFOLDED_ROWS: usize = 6;
/// Horizontal indent of child window rows beneath their app line (clears digit + icon + connector).
pub const CHILD_INDENT: f32 = 56.0;
/// Height of the "+N more" overflow footer under a capped unfolded group.
pub const MORE_LINE_H: f32 = 24.0;

const COMPACT_ONE_W: f32 = 540.0;
const LARGE_ONE_W: f32 = 600.0;
const COMPACT_MIN_H: f32 = 220.0;
const COMPACT_EMPTY_H: f32 = 240.0;
const LIST_FEW_W: f32 = 850.0;
const LIST_FEW_PANE: f32 = 421.0;
const LIST_COMPACT_W: f32 = 999.0;
const LIST_COMPACT_PANE: f32 = 455.0;
const LIST_LARGE_W: f32 = 1179.0;
const LIST_LARGE_PANE: f32 = 585.0;
const SINGLE_W: f32 = 669.0;
const SINGLE_PANE: f32 = 620.0;
const SINGLE_H: f32 = 558.0;
const LANE_WANTED: f32 = 360.0;
const BODY_TOP: f32 = 16.0;
const BODY_BOTTOM: f32 = 16.0;
const GROUP_GAP: f32 = 3.0;

/// One placed app line in the folded list.
#[derive(Clone, Debug, PartialEq)]
pub struct FoldedAppBox {
    /// Column index in `View::columns`.
    pub col_index: usize,
    /// App header line rectangle in logical window coordinates.
    pub rect: RectF,
    /// Number of visible windows in this app (`1` = never unfolds).
    pub count: usize,
    /// True when this multi-window app is currently expanded.
    pub unfolded: bool,
    /// First visible child row index inside this app.
    pub first_child: usize,
    /// Visible child row rectangles (indented beneath `rect`), paired with their child index.
    pub children: Vec<(usize, RectF)>,
    /// Visible tab rows (second indented level) beneath windows of this app.
    pub window_tabs: Vec<(usize, WindowTabsBox)>,
    /// Optional "+N more" rect and `(above, below)` counts when the app has more than 6 windows.
    pub more: Option<(RectF, usize, usize)>,
}

/// Complete folded list arrangement for `List` and `Compact`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FoldedLayout {
    pub apps: Vec<FoldedAppBox>,
    /// Indented child row height (excluding 2 px gap).
    pub child_height: f32,
    /// Preview pane (`Some` in `List`, `None` in `Compact`).
    pub pane: Option<Pane>,
    /// Hidden app/child rows above the viewport.
    pub hidden_above: usize,
    /// Hidden app/child rows below the viewport.
    pub hidden_below: usize,
}

fn child_pitch(app_pitch: f32) -> f32 {
    (app_pitch - 4.0).max(28.0)
}

/// Computes the opening frame for `List` or `Compact` with app folding:
/// sized for all apps folded plus one unfolded group of the largest size that will be shown.
pub(super) fn frame(
    mode: SwitcherLayout,
    work_width: f32,
    work_height: f32,
    counts: &[usize],
    has_tab_capable: bool,
) -> Frame {
    let room_w = (work_width - 2.0 * MARGIN).floor().max(1.0);
    let room_h = (work_height - 2.0 * MARGIN).floor().max(1.0);
    let windows: usize = counts.iter().sum();
    let is_list = mode == SwitcherLayout::List;
    let large = work_width >= LARGE_FROM;

    if windows == 0 {
        let width = if is_list {
            if large { LIST_LARGE_W } else { LIST_COMPACT_W }
        } else if large {
            LARGE_ONE_W
        } else {
            COMPACT_ONE_W
        }
        .min(room_w);
        let height = if is_list { MIN_HEIGHT } else { COMPACT_EMPTY_H }.min(room_h);
        return Frame {
            mode,
            width,
            height,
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

    if is_list && windows == 1 {
        let width = SINGLE_W.min(room_w);
        let pane = (width - (SINGLE_W - SINGLE_PANE)).max(1.0);
        let height = SINGLE_H.min(room_h);
        return Frame {
            mode,
            width,
            height,
            kind: Kind::Single,
            dense: false,
            pitch: 38.0,
            pane,
            top: BODY_TOP,
            bottom: BODY_BOTTOM,
            grid: None,
            columns: None,
        };
    }

    let apps = counts.len();
    let largest_multi = counts
        .iter()
        .copied()
        .filter(|&c| c >= 2)
        .max()
        .unwrap_or(0);
    let extra_children = if largest_multi >= 2 {
        largest_multi.min(MAX_UNFOLDED_ROWS)
    } else {
        0
    };
    let has_more_line = largest_multi > MAX_UNFOLDED_ROWS;

    // Pick popup width and preview pane width.
    let (want_w, want_pane) = if !is_list {
        (if large { LARGE_ONE_W } else { COMPACT_ONE_W }, 0.0)
    } else if windows <= 3 && apps <= 3 {
        (LIST_FEW_W, LIST_FEW_PANE)
    } else if large && LIST_LARGE_W <= room_w {
        (LIST_LARGE_W, LIST_LARGE_PANE)
    } else {
        (LIST_COMPACT_W, LIST_COMPACT_PANE)
    };
    let width = want_w.min(room_w);
    let pane = if !is_list {
        0.0
    } else {
        let fixed = 2.0 * SIDE + GAP + LINE + PANE_INSET;
        let nominal_lane = (want_w - fixed - want_pane).min(LANE_WANTED);
        (width - fixed - nominal_lane).clamp(PANE_LEAST.min(width * 0.45), want_pane)
    };

    // Pick the largest comfortable row pitch that fits all apps folded + largest unfolded group.
    let pitches: &[f32] = if large {
        &[42.0, 38.0, 34.0, 30.0]
    } else {
        &[38.0, 34.0, 30.0]
    };
    let chrome = HEADER + BODY_TOP + BODY_BOTTOM;
    let avail_h = (room_h - chrome).max(1.0);
    let tab_extra = if has_tab_capable {
        MAX_LIST_TABS as f32 * TAB_ROW_STEP + TAB_MORE_H
    } else {
        0.0
    };
    let needed_for = |pitch: f32| {
        let cp = child_pitch(pitch);
        let apps_h = apps as f32 * pitch + apps.saturating_sub(1) as f32 * GROUP_GAP;
        let children_h = extra_children as f32 * cp + if has_more_line { MORE_LINE_H } else { 0.0 };
        apps_h + children_h + tab_extra
    };
    let pitch = pitches
        .iter()
        .copied()
        .find(|&p| needed_for(p) <= avail_h)
        .unwrap_or(*pitches.last().unwrap_or(&30.0));
    let needed = chrome + needed_for(pitch);
    let min_h = if is_list { MIN_HEIGHT } else { COMPACT_MIN_H };
    let height = needed.max(min_h).ceil().min(room_h);

    Frame {
        mode,
        width,
        height,
        kind: if is_list && windows <= 3 {
            Kind::Few
        } else {
            Kind::List
        },
        dense: pitch <= 30.0,
        pitch,
        pane,
        top: BODY_TOP,
        bottom: BODY_BOTTOM,
        grid: None,
        columns: None,
    }
}

/// One logical vertical item in the folded list before viewport clipping.
#[derive(Clone, Copy)]
enum Entry {
    App {
        col: usize,
        count: usize,
        unfolded: bool,
        height: f32,
    },
    Child {
        col: usize,
        win_idx: usize,
        height: f32,
    },
    Tab {
        col: usize,
        win_idx: usize,
        tab_pos: usize,
        indent: f32,
        height: f32,
    },
    TabMore {
        col: usize,
        win_idx: usize,
        above: usize,
        below: usize,
        indent: f32,
        height: f32,
    },
    More {
        col: usize,
        above: usize,
        below: usize,
        height: f32,
    },
}

impl Entry {
    fn height(self) -> f32 {
        match self {
            Entry::App { height, .. }
            | Entry::Child { height, .. }
            | Entry::Tab { height, .. }
            | Entry::TabMore { height, .. }
            | Entry::More { height, .. } => height,
        }
    }
}

/// Arranges the folded list for `List` or `Compact`, placing second-level indented tab rows
/// beneath the selected window (or beneath every matching window during search).
#[allow(clippy::too_many_arguments)]
pub(super) fn arrange_with_tabs(
    frame: &Frame,
    counts: &[usize],
    tab_counts: &[Vec<usize>],
    unfolded: &[usize],
    searching: bool,
    selected: Option<(usize, usize)>,
    selected_tab: Option<usize>,
    open_tabs: &[(usize, usize)],
    on_app_line: bool,
    pin_scroll: bool,
    scroll: &mut Scroll,
) -> Layout {
    let windows: usize = counts.iter().sum();
    if windows == 0 {
        *scroll = Scroll::default();
        return Layout::default();
    }

    let pane = (frame.mode == SwitcherLayout::List).then(|| frame.pane());
    let has_any_tabs = tab_counts.iter().any(|v| v.iter().any(|&c| c > 0));
    if frame.kind == Kind::Single && !searching && !has_any_tabs {
        return Layout {
            pane,
            folded: Some(FoldedLayout {
                pane,
                child_height: child_pitch(frame.pitch) - ROW_SPACE,
                ..FoldedLayout::default()
            }),
            ..Layout::default()
        };
    }

    let body = frame.body();
    let lane_w = if frame.mode == SwitcherLayout::List {
        (frame.width - 2.0 * SIDE - GAP - (LINE + PANE_INSET + frame.pane)).max(1.0)
    } else {
        (frame.width - 2.0 * SIDE).max(1.0)
    };
    let app_pitch = frame.pitch;
    let c_pitch = child_pitch(app_pitch);

    // Update inner child scrolling for the selected unfolded app when it has > MAX_UNFOLDED_ROWS.
    if !searching
        && !pin_scroll
        && let Some((sel_col, sel_row)) = selected
    {
        let count = counts.get(sel_col).copied().unwrap_or(0);
        if count > MAX_UNFOLDED_ROWS && unfolded.contains(&sel_col) && !on_app_line {
            if scroll.row_column != sel_col {
                scroll.row_column = sel_col;
                scroll.first_row = 0;
            }
            let lowest = (sel_row + 1).saturating_sub(MAX_UNFOLDED_ROWS);
            scroll.first_row = scroll
                .first_row
                .clamp(lowest, sel_row)
                .min(count.saturating_sub(MAX_UNFOLDED_ROWS));
        }
        // Update inner tab scrolling for the selected window when it has > MAX_LIST_TABS.
        let tc = tab_counts
            .get(sel_col)
            .and_then(|v| v.get(sel_row))
            .copied()
            .unwrap_or(0);
        if tc > MAX_LIST_TABS && !on_app_line {
            if scroll.tab_window != (sel_col, sel_row) {
                scroll.tab_window = (sel_col, sel_row);
                scroll.first_tab = 0;
            }
            if let Some(tab_pos) = selected_tab {
                let lowest = (tab_pos + 1).saturating_sub(MAX_LIST_TABS);
                scroll.first_tab = scroll
                    .first_tab
                    .clamp(lowest, tab_pos)
                    .min(tc.saturating_sub(MAX_LIST_TABS));
            } else {
                scroll.first_tab = scroll.first_tab.min(tc.saturating_sub(MAX_LIST_TABS));
            }
        }
    }

    let push_window_tabs = |entries: &mut Vec<Entry>,
                            sel_entry: &mut Option<usize>,
                            col: usize,
                            win_idx: usize,
                            indent: f32,
                            scroll: &Scroll| {
        let is_sel_win = !on_app_line && selected == Some((col, win_idx));
        let is_open = if open_tabs.is_empty() {
            is_sel_win
        } else {
            open_tabs.contains(&(col, win_idx))
        };
        if !searching && !is_open {
            return;
        }
        let tc = tab_counts
            .get(col)
            .and_then(|v| v.get(win_idx))
            .copied()
            .unwrap_or(0);
        if tc == 0 {
            return;
        }
        let (first_tab, take) = if searching || tc <= MAX_LIST_TABS {
            (0, tc)
        } else {
            let ft = if scroll.tab_window == (col, win_idx) {
                scroll.first_tab.min(tc - MAX_LIST_TABS)
            } else {
                0
            };
            (ft, MAX_LIST_TABS)
        };
        for tab_pos in first_tab..first_tab + take {
            let idx = entries.len();
            entries.push(Entry::Tab {
                col,
                win_idx,
                tab_pos,
                indent,
                height: TAB_ROW_STEP,
            });
            if is_sel_win && selected_tab == Some(tab_pos) {
                *sel_entry = Some(idx);
            }
        }
        if !searching && tc > MAX_LIST_TABS {
            entries.push(Entry::TabMore {
                col,
                win_idx,
                above: first_tab,
                below: tc.saturating_sub(first_tab + take),
                indent,
                height: TAB_MORE_H,
            });
        }
    };

    // Build flat sequence of logical entries.
    let mut entries: Vec<Entry> = Vec::new();
    let mut sel_entry: Option<usize> = None;
    for (col, &count) in counts.iter().enumerate() {
        let is_unfolded = count >= 2 && (searching || unfolded.contains(&col));
        let app_idx = entries.len();
        entries.push(Entry::App {
            col,
            count,
            unfolded: is_unfolded,
            height: app_pitch + if col > 0 { GROUP_GAP } else { 0.0 },
        });
        if selected.is_some_and(|(sc, _)| sc == col)
            && (!is_unfolded || on_app_line)
            && selected_tab.is_none()
        {
            sel_entry = Some(app_idx);
        }
        if count == 1 {
            push_window_tabs(&mut entries, &mut sel_entry, col, 0, CHILD_INDENT, scroll);
        } else if is_unfolded {
            let (first_child, take_count) = if searching || count <= MAX_UNFOLDED_ROWS {
                (0, count)
            } else {
                let first = if scroll.row_column == col {
                    scroll.first_row.min(count - MAX_UNFOLDED_ROWS)
                } else {
                    0
                };
                (first, MAX_UNFOLDED_ROWS)
            };
            for win_idx in first_child..first_child + take_count {
                let idx = entries.len();
                entries.push(Entry::Child {
                    col,
                    win_idx,
                    height: c_pitch,
                });
                if !on_app_line && selected == Some((col, win_idx)) && selected_tab.is_none() {
                    sel_entry = Some(idx);
                }
                push_window_tabs(
                    &mut entries,
                    &mut sel_entry,
                    col,
                    win_idx,
                    TAB_INDENT_LIST,
                    scroll,
                );
            }
            if !searching && count > MAX_UNFOLDED_ROWS {
                let above = first_child;
                let below = count.saturating_sub(first_child + take_count);
                if above > 0 || below > 0 {
                    entries.push(Entry::More {
                        col,
                        above,
                        below,
                        height: MORE_LINE_H,
                    });
                }
            }
        }
    }

    // Viewport scrolling by whole entries. When `pin_scroll` is true (hover unfold), keep
    // `scroll.first` unchanged so the hovered line stays at its exact `y`!
    let fits_from = |start: usize| -> usize {
        let mut used = 0.0;
        let mut end = start;
        while end < entries.len() {
            let mut h = entries[end].height();
            // First visible entry does not need leading group gap.
            if end == start && matches!(entries[end], Entry::App { col, .. } if col > 0) {
                h -= GROUP_GAP;
            }
            if end > start && used + h > body.height + 0.01 {
                break;
            }
            used += h;
            end += 1;
        }
        end
    };

    let mut first = scroll.first.min(entries.len().saturating_sub(1));
    if !pin_scroll {
        if let Some(target) = sel_entry {
            if target < first {
                first = target;
            }
            while first < target && fits_from(first) <= target {
                first += 1;
            }
        }
        // Pull back if empty space opened at the bottom.
        while first > 0 && fits_from(first - 1) == entries.len() {
            first -= 1;
        }
    }
    scroll.first = first;
    let end = fits_from(first);

    // Place visible entries into FoldedAppBox structs.
    let mut apps_out: Vec<FoldedAppBox> = Vec::new();
    let mut y = body.y;
    for (idx, &entry) in entries[first..end].iter().enumerate() {
        let is_first = idx == 0;
        match entry {
            Entry::App {
                col,
                count,
                unfolded,
                ..
            } => {
                if !is_first && col > 0 {
                    y += GROUP_GAP;
                }
                let r = rect(SIDE, y, lane_w, app_pitch - ROW_SPACE);
                let first_child =
                    if !searching && count > MAX_UNFOLDED_ROWS && scroll.row_column == col {
                        scroll.first_row.min(count - MAX_UNFOLDED_ROWS)
                    } else {
                        0
                    };
                apps_out.push(FoldedAppBox {
                    col_index: col,
                    rect: r,
                    count,
                    unfolded,
                    first_child,
                    children: Vec::new(),
                    window_tabs: Vec::new(),
                    more: None,
                });
                y += app_pitch;
            }
            Entry::Child { col, win_idx, .. } => {
                let r = rect(
                    SIDE + CHILD_INDENT,
                    y,
                    (lane_w - CHILD_INDENT).max(1.0),
                    c_pitch - ROW_SPACE,
                );
                if let Some(app_box) = apps_out.iter_mut().find(|a| a.col_index == col) {
                    app_box.children.push((win_idx, r));
                } else {
                    // Viewport started mid-group after scrolling: create a synthetic holder with
                    // empty header rect so visible child rows still render cleanly.
                    apps_out.push(FoldedAppBox {
                        col_index: col,
                        rect: RectF::default(),
                        count: counts[col],
                        unfolded: true,
                        first_child: win_idx,
                        children: vec![(win_idx, r)],
                        window_tabs: Vec::new(),
                        more: None,
                    });
                }
                y += c_pitch;
            }
            Entry::Tab {
                col,
                win_idx,
                tab_pos,
                indent,
                ..
            } => {
                let r = rect(SIDE + indent, y, (lane_w - indent).max(1.0), TAB_ROW_HEIGHT);
                let app_box = if let Some(pos) = apps_out.iter().position(|a| a.col_index == col) {
                    &mut apps_out[pos]
                } else {
                    apps_out.push(FoldedAppBox {
                        col_index: col,
                        rect: RectF::default(),
                        count: counts[col],
                        unfolded: true,
                        first_child: win_idx,
                        children: Vec::new(),
                        window_tabs: Vec::new(),
                        more: None,
                    });
                    apps_out.last_mut().expect("pushed")
                };
                if let Some((_, wt)) = app_box.window_tabs.iter_mut().find(|(w, _)| *w == win_idx) {
                    wt.rows.push(TabRowBox {
                        tab_index: tab_pos,
                        rect: r,
                    });
                } else {
                    app_box.window_tabs.push((
                        win_idx,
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
            Entry::TabMore {
                col,
                win_idx,
                above,
                below,
                indent,
                ..
            } => {
                let r = rect(
                    SIDE + indent,
                    y,
                    (lane_w - indent).max(1.0),
                    TAB_MORE_H - ROW_SPACE,
                );
                if let Some(app_box) = apps_out.iter_mut().find(|a| a.col_index == col) {
                    if let Some((_, wt)) =
                        app_box.window_tabs.iter_mut().find(|(w, _)| *w == win_idx)
                    {
                        wt.more = Some((r, above, below));
                    } else {
                        app_box.window_tabs.push((
                            win_idx,
                            WindowTabsBox {
                                rows: Vec::new(),
                                more: Some((r, above, below)),
                            },
                        ));
                    }
                }
                y += TAB_MORE_H;
            }
            Entry::More {
                col, above, below, ..
            } => {
                let r = rect(
                    SIDE + CHILD_INDENT,
                    y,
                    (lane_w - CHILD_INDENT).max(1.0),
                    MORE_LINE_H - ROW_SPACE,
                );
                if let Some(app_box) = apps_out.iter_mut().find(|a| a.col_index == col) {
                    app_box.more = Some((r, above, below));
                }
                y += MORE_LINE_H;
            }
        }
    }

    Layout {
        first: 0,
        rows: Vec::new(),
        lane_line: None,
        pane,
        page: None,
        columns: None,
        folded: Some(FoldedLayout {
            apps: apps_out,
            child_height: c_pitch - ROW_SPACE,
            pane,
            hidden_above: first,
            hidden_below: entries.len().saturating_sub(end),
        }),
    }
}
