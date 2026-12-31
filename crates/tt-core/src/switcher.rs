//! The pure side of the window switcher: which windows are listed and in what order, the
//! hold and search state machine, selection moves, texts and layout geometry.

mod layout;
mod list;
mod listing;
mod motion;
mod pointer;
mod session;
pub mod text;

pub use layout::{
    CHILD_INDENT, ColumnBox, ColumnsLayout, ColumnsMetrics, FoldedAppBox, FoldedLayout, Frame,
    GridMetrics, Kind, Layout, MAX_COL_TABS_ACTIVE, MAX_COL_TABS_OTHER, MAX_LIST_TABS,
    MAX_UNFOLDED_ROWS, MORE_LINE_H, PageInfo, Pane, PixelRect, RectF, Row, Scroll, TAB_INDENT_COL,
    TAB_INDENT_LIST, TAB_MORE_H, TAB_ROW_HEIGHT, TAB_ROW_STEP, TabRowBox, WindowTabsBox,
    column_preview_slot, fit_preview,
};
pub use list::{
    App, Column, View, Window, WindowList, WindowTab, WindowTabs, app_hue, matching_tabs,
};
pub use listing::{RawWindow, Snapshot, app_identity, app_name, listed, short_title};
pub use motion::{ColumnMotion, ColumnPose, ColumnTarget, LAG_TOLERANCE_MS, MOTION_FRAME_MS};
pub use pointer::{HOVER_THRESHOLD, PointerGuard};
pub use session::{Arrow, Effect, Event, Mode, Open, Session, SwitchFailure};
