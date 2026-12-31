//! Where the board's tiles and opened folder panel go: flat tile grid on Pinned, 4-column
//! scrollable panel when a folder is opened, and list rows for All apps / Recent / Search.
//! Board coordinates, logical pixels.

use super::Rect;

#[cfg(test)]
mod tests;

/// Legacy constant kept for compatibility.
pub const HEADING: f32 = 20.0;
/// Between two tiles of one row.
pub const COLUMN_GAP: f32 = 4.0;
/// Minimum tile width when narrowing the popup.
pub const MIN_TILE_WIDTH: f32 = 112.0;

/// How the Pinned board is laid out. It follows from what is pinned, and the popup's size with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Standard 6-column board (> 6 tiles, or folders present).
    Grid,
    /// Up to 6 loose tiles: a smaller 3-column popup (564 x 416).
    Few,
    /// One-column list rows (All apps, Recent, Search).
    List,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// Default width of the board.
    pub width: f32,
    /// Horizontal inset beside the board, inside the main area.
    pub side: f32,
    /// Top padding below the views row.
    pub top: f32,
    pub columns: usize,
    pub row: f32,
    pub row_gap: f32,
    pub icon: f32,
    /// Offsets from the top of a tile.
    pub icon_y: f32,
    pub dash_y: f32,
    pub text_y: f32,
}

impl Style {
    /// Style for a Pinned board with `tiles` total tiles (loose pins + folders) and `folders`
    /// folder count.
    pub fn of_board(tiles: usize, folders: usize) -> Style {
        if tiles <= 6 && folders == 0 {
            Style::Few
        } else {
            Style::Grid
        }
    }

    pub fn metrics(self) -> Metrics {
        let grid = Metrics {
            width: 726.0,
            side: 20.0,
            top: 2.0,
            columns: 6,
            row: 102.0,
            row_gap: 4.0,
            icon: 40.0,
            icon_y: 14.0,
            dash_y: 57.0,
            text_y: 64.0,
        };
        match self {
            Style::Grid => grid,
            Style::Few => Metrics {
                width: 464.0,
                side: 21.0,
                top: 12.0,
                columns: 3,
                row: 110.0,
                row_gap: 12.0,
                icon_y: 18.0,
                dash_y: 61.0,
                text_y: 68.0,
                ..grid
            },
            Style::List => Metrics {
                columns: 1,
                row: 44.0,
                row_gap: 2.0,
                icon: 28.0,
                icon_y: 8.0,
                dash_y: 38.0,
                text_y: 0.0,
                ..grid
            },
        }
    }
}

/// Greatest column count in `1..=max_cols` preserving at least [`MIN_TILE_WIDTH`] per tile
/// with [`COLUMN_GAP`] gaps.
pub fn columns_for_width(width: f32, max_cols: usize) -> usize {
    let cap = max_cols.max(1);
    (1..=cap)
        .rev()
        .find(|&cols| {
            let tile = (width - (cols - 1) as f32 * COLUMN_GAP) / cols as f32;
            tile >= MIN_TILE_WIDTH
        })
        .unwrap_or(1)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArrangedTiles {
    pub columns: usize,
    pub tiles: Vec<Rect>,
    pub height: f32,
}

/// Places `count` tiles in a flat grid of `width`.
pub fn arrange_tiles(count: usize, metrics: &Metrics, width: f32) -> ArrangedTiles {
    let columns = columns_for_width(width, metrics.columns);
    let tile_w = (width - (columns - 1) as f32 * COLUMN_GAP) / columns as f32;
    let tiles: Vec<Rect> = (0..count)
        .map(|i| {
            Rect::new(
                (i % columns) as f32 * (tile_w + COLUMN_GAP),
                (i / columns) as f32 * (metrics.row + metrics.row_gap),
                tile_w,
                metrics.row,
            )
        })
        .collect();
    let rows = count.div_ceil(columns);
    let height = if rows == 0 {
        0.0
    } else {
        rows as f32 * (metrics.row + metrics.row_gap) - metrics.row_gap
    };
    ArrangedTiles {
        columns,
        tiles,
        height,
    }
}

/// Geometry of an opened folder panel over the board (4 columns, up to 3 visible rows,
/// scrollable when > 12 members).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FolderPanelLayout {
    pub panel: Rect,
    pub header_h: f32,
    pub columns: usize,
    pub viewport_h: f32,
    pub content_h: f32,
    /// Tile rectangles in panel-content coordinates (starting at `(0, 0)`).
    pub tiles: Vec<Rect>,
}

pub const FOLDER_PANEL_COLS: usize = 4;
pub const FOLDER_PANEL_MAX_ROWS: usize = 3;
pub const FOLDER_PANEL_PAD: f32 = 12.0;
pub const FOLDER_PANEL_HEADER: f32 = 38.0;
pub const FOLDER_PANEL_ROW: f32 = 102.0;
pub const FOLDER_PANEL_ROW_GAP: f32 = 4.0;

pub fn arrange_folder_panel(
    count: usize,
    board_width: f32,
    board_height: f32,
) -> FolderPanelLayout {
    let panel_w = (board_width - 24.0).clamp(260.0, 504.0);
    let inner_w = panel_w - 2.0 * FOLDER_PANEL_PAD;
    let columns = columns_for_width(inner_w, FOLDER_PANEL_COLS);
    let tile_w = (inner_w - (columns - 1) as f32 * COLUMN_GAP) / columns as f32;
    let tiles: Vec<Rect> = (0..count)
        .map(|i| {
            Rect::new(
                (i % columns) as f32 * (tile_w + COLUMN_GAP),
                (i / columns) as f32 * (FOLDER_PANEL_ROW + FOLDER_PANEL_ROW_GAP),
                tile_w,
                FOLDER_PANEL_ROW,
            )
        })
        .collect();
    let total_rows = count.div_ceil(columns).max(1);
    let content_h = if count == 0 {
        56.0
    } else {
        total_rows as f32 * (FOLDER_PANEL_ROW + FOLDER_PANEL_ROW_GAP) - FOLDER_PANEL_ROW_GAP
    };
    let visible_rows = total_rows.min(FOLDER_PANEL_MAX_ROWS);
    let max_viewport = if count == 0 {
        56.0
    } else {
        visible_rows as f32 * (FOLDER_PANEL_ROW + FOLDER_PANEL_ROW_GAP) - FOLDER_PANEL_ROW_GAP
    };
    let max_panel_h = (board_height - 24.0).max(140.0);
    let chrome = FOLDER_PANEL_HEADER + 2.0 * FOLDER_PANEL_PAD + 8.0;
    let viewport_h = max_viewport.min((max_panel_h - chrome).max(FOLDER_PANEL_ROW));
    let panel_h = chrome + viewport_h;
    let panel_x = ((board_width - panel_w) / 2.0).max(8.0);
    let panel_y = ((board_height - panel_h) / 2.0).max(8.0);
    FolderPanelLayout {
        panel: Rect::new(panel_x, panel_y, panel_w, panel_h),
        header_h: FOLDER_PANEL_HEADER,
        columns,
        viewport_h,
        content_h,
        tiles,
    }
}
