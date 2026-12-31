//! Pure logic of Quick Access: the layout file, the pins of
//! Start, the board's grid, folder tiles, drop hit-testing, naming, All apps directory & letter
//! index, unified search, Recent apps merging, popup geometry, keyboard moves, edits and window
//! matching.
//! No file IO and no Win32: callers pass text, rectangles, clocks and lookups in.

mod actions;
mod directory;
mod drop;
mod edit;
mod filter;
mod folders;
mod gallery;
mod geometry;
mod model;
mod naming;
mod navigate;
mod parse;
mod recent;
mod running;
mod start_layout;
pub mod text;
mod write;

pub use actions::{PINNED_GROUP_NAME, RAIL_ACTIONS, ToolAction, pinned_group};
pub use directory::{
    Directory, DirectoryApp, InstalledApp, LetterBucket, PinnedMatch, SearchResults,
    build_directory, letter_bucket, search_all,
};
pub use drop::{
    CENTRE_RATIO, DropTarget, FolderDrop, TileHit, hit_board, hit_folder_panel, hit_pinned_tab,
    insert_slot_index, reorder_slot_index,
};
pub use edit::{AddError, Added, Editor, FolderError, Grouped, ItemRef, MAX_UNDO};
pub use filter::{Filtered, FilteredGroup, filter, matches_name};
pub use folders::{KNOWN_FOLDERS, expand_path, shorten_path};
pub use gallery::{
    ArrangedTiles, COLUMN_GAP, FOLDER_PANEL_COLS, FOLDER_PANEL_HEADER, FOLDER_PANEL_MAX_ROWS,
    FOLDER_PANEL_PAD, FOLDER_PANEL_ROW, FOLDER_PANEL_ROW_GAP, FolderPanelLayout, HEADING,
    MIN_TILE_WIDTH, Metrics, Style, arrange_folder_panel, arrange_tiles, columns_for_width,
};
pub use geometry::{
    HEADER_HEIGHT, Point, RAIL_WIDTH, Rect, VIEWS_HEIGHT, place_popup, popup_height, popup_width,
};
pub use model::{Board, BoardSlot, Color, Group, Icon, Item, Size, Target, View};
pub use naming::{
    FOLDER_COLOR_ORDER, MAX_COMBINED_NAME, next_folder_color, next_numbered_name,
    propose_folder_name,
};
pub use navigate::{Direction, Move, navigate};
pub use parse::{FileAction, FileState, Loaded, ReadOnly, load};
pub use recent::{
    MAX_RECENT, RecentEntry, RecentLaunch, format_relative_time, merge_recent, parse_recent,
    record_launch, remove_launch, to_toml_recent,
};
pub use running::{OpenWindow, Pinned, can_be_running, matching_windows};
pub use start_layout::{Pin, parse_pins};
pub use write::to_toml;
