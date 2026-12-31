//! Safe wrappers over the Win32 and WinRT calls TinyToys needs.
//!
//! This is the only crate with `unsafe`. No raw pointer leaves it; windows are
//! identified by their handle value as `isize`.

mod alt_mask;
pub mod app_tabs;
pub mod atomic_file;
pub mod autostart;
pub mod backdrop;
pub mod capture_keys;
pub mod capture_overlay;
pub mod cert_store;
pub mod clipboard;
pub mod clipboard_history;
pub mod clock;
pub mod compose;
pub mod dpapi;
pub mod dpi_drag;
pub mod drag;
pub mod file_dialog;
pub mod final_path;
pub mod flyout;
pub mod focus;
pub mod fps_access;
pub mod fps_capture;
pub mod frozen;
pub mod grab;
mod handle;
pub mod hotkeys;
pub mod http;
pub mod image_clip;
pub mod imaging;
pub mod input;
pub mod known_folders;
mod lane;
pub mod locale;
pub mod menu;
pub mod monitors;
pub mod net_tables;
pub mod ocr;
pub mod overlay_window;
pub mod package;
pub mod perf;
pub mod pins;
pub mod png_file;
pub mod power;
pub mod process;
pub mod record;
pub mod recycle;
mod registry;
pub mod restart_manager;
pub mod screen_pick;
pub mod scroll;
pub mod session_watch;
pub mod shell;
pub mod shell_items;
pub mod single_instance;
pub mod sound;
pub mod system_colors;
pub mod system_info;
pub mod system_window;
#[cfg(feature = "test-support")]
pub mod test_support;
pub mod text_input;
pub mod text_raster;
pub mod thumbnail;
mod win_event;
pub mod window_at;
pub mod window_style;
pub mod windows_list;
mod wipe;

pub use alt_mask::block_key_menu;
/// The raw Windows error carried by this crate's error types.
pub use windows::core::Error as OsError;
