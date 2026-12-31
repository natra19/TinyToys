//! Geometry of the window, the "Index": a grouped list in one or two lanes and one preview
//! slot that never moves. Logical px relative to the window; previews in physical px.

pub(crate) mod columns;
pub(crate) mod fold;
pub(crate) mod grid;
#[cfg(test)]
mod tests;

use crate::settings::SwitcherLayout;
pub use columns::{ColumnBox, ColumnsLayout, ColumnsMetrics, column_preview_slot};
pub use fold::{CHILD_INDENT, FoldedAppBox, FoldedLayout, MAX_UNFOLDED_ROWS, MORE_LINE_H};
pub use grid::GridMetrics;

/// Maximum tab rows shown under the active (selected) window in `Columns`.
pub const MAX_COL_TABS_ACTIVE: usize = 8;
/// Maximum tab rows shown under each other window in the opened `Columns` group.
pub const MAX_COL_TABS_OTHER: usize = 3;
/// Maximum tab rows shown under the selected window in `List` and `Compact`.
pub const MAX_LIST_TABS: usize = 6;
/// Height of one tab row (excluding vertical gap).
pub const TAB_ROW_HEIGHT: f32 = 24.0;
/// Vertical step between consecutive tab rows.
pub const TAB_ROW_STEP: f32 = 26.0;
/// Height of the "+N more" line under a capped tab strip.
pub const TAB_MORE_H: f32 = 20.0;
/// Extra indent of tab rows inside a wide `Columns` row rect.
pub const TAB_INDENT_COL: f32 = 16.0;
/// Second-level indent of tab rows under a child window row in `List` / `Compact`.
pub const TAB_INDENT_LIST: f32 = 76.0;

/// One placed tab row beneath its parent window row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabRowBox {
    /// Position inside the window's visible tab list (`0..visible_tabs.len()`).
    pub tab_index: usize,
    pub rect: RectF,
}

/// Placed visible tabs (and optional overflow indicator) beneath one window row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowTabsBox {
    pub rows: Vec<TabRowBox>,
    /// Optional `"+N more"` / `"↑ A · ↓ B more"` rect and `(above, below)` counts.
    pub more: Option<(RectF, usize, usize)>,
}

pub(crate) const HEADER: f32 = 68.0;
/// Left and right of the body.
const SIDE: f32 = 20.0;
/// Between the list and the preview's separator.
const GAP: f32 = 16.0;
const LINE: f32 = 1.0;
/// Right of the preview's separator.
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
/// The narrowest preview pane.
const PANE_LEAST: f32 = 220.0;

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
    pub mode: SwitcherLayout,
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
    /// Grid sizing in [`SwitcherLayout::Thumbnails`].
    pub grid: Option<GridMetrics>,
    /// Column sizing in [`SwitcherLayout::Columns`].
    pub columns: Option<ColumnsMetrics>,
}

/// What is kept between two arrangements so that scrolling stays minimal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scroll {
    pub(super) first: usize,
    pub(super) first_column: usize,
    pub(super) row_column: usize,
    pub(super) first_row: usize,
    pub(super) tab_window: (usize, usize),
    pub(super) first_tab: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub rect: RectF,
    /// A group starts here, below another one in the same lane.
    pub rule: bool,
    /// Thumbnail slot in [`SwitcherLayout::Thumbnails`], inset inside `rect`.
    pub slot: Option<RectF>,
}

/// Paging indicator for [`SwitcherLayout::Thumbnails`] when not all cards fit on one page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageInfo {
    /// Zero-based current page.
    pub page: usize,
    pub pages: usize,
    /// Number of windows after the current page.
    pub more: usize,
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
    /// `Some` when a paged grid does not fit all cards on one page.
    pub page: Option<PageInfo>,
    /// `Some` in [`SwitcherLayout::Columns`].
    pub columns: Option<ColumnsLayout>,
    /// `Some` in [`SwitcherLayout::List`] and [`SwitcherLayout::Compact`].
    pub folded: Option<FoldedLayout>,
}

impl Frame {
    /// `work_width` and `work_height` are the work area in logical px, `windows_per_app`
    /// the unfiltered group sizes. Uses the default [`SwitcherLayout::List`] layout.
    pub fn new(work_width: f32, work_height: f32, windows_per_app: &[usize]) -> Self {
        Self::for_layout(
            SwitcherLayout::List,
            work_width,
            work_height,
            windows_per_app,
        )
    }

    /// Sizes one opening for the chosen [`SwitcherLayout`].
    pub fn for_layout(
        layout: SwitcherLayout,
        work_width: f32,
        work_height: f32,
        windows_per_app: &[usize],
    ) -> Self {
        Self::for_layout_with_tabs(layout, work_width, work_height, windows_per_app, 0)
    }

    /// Sizes one opening for the chosen [`SwitcherLayout`], leaving room for tab rows when
    /// `max_tab_app_windows > 0` (the window count of the largest tab-capable app; `0` means
    /// no tab-capable windows are listed and keeps the non-tab sizing unchanged).
    pub fn for_layout_with_tabs(
        layout: SwitcherLayout,
        work_width: f32,
        work_height: f32,
        windows_per_app: &[usize],
        max_tab_app_windows: usize,
    ) -> Self {
        match layout {
            SwitcherLayout::List | SwitcherLayout::Compact => fold::frame(
                layout,
                work_width,
                work_height,
                windows_per_app,
                max_tab_app_windows > 0,
            ),
            SwitcherLayout::Thumbnails => {
                grid::frame(work_width, work_height, windows_per_app.iter().sum())
            }
            SwitcherLayout::Columns => columns::frame(
                work_width,
                work_height,
                windows_per_app,
                max_tab_app_windows,
            ),
        }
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
        match self.mode {
            SwitcherLayout::Thumbnails => grid::arrange(self, windows, selected, scroll),
            SwitcherLayout::Columns => {
                let pos = flat_to_col_row(counts, selected);
                columns::arrange_with_tabs(
                    self,
                    counts,
                    &[],
                    false,
                    pos,
                    None,
                    &[],
                    None,
                    false,
                    scroll,
                )
            }
            SwitcherLayout::List | SwitcherLayout::Compact => {
                let pos = flat_to_col_row(counts, selected);
                let unfolded: Vec<usize> = pos.map(|(c, _)| c).into_iter().collect();
                fold::arrange_with_tabs(
                    self,
                    counts,
                    &[],
                    &unfolded,
                    false,
                    pos,
                    None,
                    &[],
                    false,
                    false,
                    scroll,
                )
            }
        }
    }

    /// Arranges [`SwitcherLayout::Columns`] with an optional separate `open_column` (so a
    /// hovered slim column can delay widening without moving the selection marker).
    pub fn arrange_columns(
        &self,
        counts: &[usize],
        selected: Option<(usize, usize)>,
        open_column: Option<usize>,
        scroll: &mut Scroll,
    ) -> Layout {
        columns::arrange_with_tabs(
            self,
            counts,
            &[],
            false,
            selected,
            None,
            &[],
            open_column,
            false,
            scroll,
        )
    }

    /// Arranges [`SwitcherLayout::Columns`] with per-window visible tab counts.
    ///
    /// `open_tabs` names the `(column, row)` of the windows that show the longer tab list;
    /// empty means the selected one. With `pin_scroll` nothing scrolls, so that what lies
    /// under a pointer stays there.
    #[allow(clippy::too_many_arguments)]
    pub fn arrange_columns_with_tabs(
        &self,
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
        columns::arrange_with_tabs(
            self,
            counts,
            tab_counts,
            searching,
            selected,
            selected_tab,
            open_tabs,
            open_column,
            pin_scroll,
            scroll,
        )
    }

    /// Arranges folded [`SwitcherLayout::List`] or [`SwitcherLayout::Compact`] with explicit
    /// unfolded groups, search state, and optional scroll pinning (for hover unfold).
    #[allow(clippy::too_many_arguments)]
    pub fn arrange_folded(
        &self,
        counts: &[usize],
        unfolded: &[usize],
        searching: bool,
        selected: Option<(usize, usize)>,
        on_app_line: bool,
        pin_scroll: bool,
        scroll: &mut Scroll,
    ) -> Layout {
        fold::arrange_with_tabs(
            self,
            counts,
            &[],
            unfolded,
            searching,
            selected,
            None,
            &[],
            on_app_line,
            pin_scroll,
            scroll,
        )
    }

    /// Arranges folded [`SwitcherLayout::List`] or [`SwitcherLayout::Compact`] with
    /// per-window visible tab counts; `open_tabs` as in [`Self::arrange_columns_with_tabs`],
    /// naming every window whose tabs are shown.
    #[allow(clippy::too_many_arguments)]
    pub fn arrange_folded_with_tabs(
        &self,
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
        fold::arrange_with_tabs(
            self,
            counts,
            tab_counts,
            unfolded,
            searching,
            selected,
            selected_tab,
            open_tabs,
            on_app_line,
            pin_scroll,
            scroll,
        )
    }

    pub(super) fn pane(&self) -> Pane {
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

fn flat_to_col_row(counts: &[usize], flat: usize) -> Option<(usize, usize)> {
    let mut seen = 0;
    for (col, &count) in counts.iter().enumerate() {
        if flat < seen + count {
            return Some((col, flat - seen));
        }
        seen += count;
    }
    None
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
