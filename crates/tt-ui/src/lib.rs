//! Design tokens, icons and widgets shared by every TinyToys window.
//!
//! In another crate's `build.rs`:
//! `slint_build::CompilerConfiguration::new().with_library_paths(tt_ui::library_paths())`,
//! then `import { .. } from "@tt-ui/widgets.slint";` in `.slint` files.

use std::collections::HashMap;
use std::path::PathBuf;

pub mod pictures;
mod theme;
mod tool_window;
mod typing;

pub use theme::{HighContrast, Rgb, Theme};
pub use tool_window::{ToolWindow, create_tool_window, creating_tool_window};
pub use typing::{char_typer, release_modifiers};

/// The `@tt-ui` library mapping for `slint_build`.
pub fn library_paths() -> HashMap<String, PathBuf> {
    let ui = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui");
    HashMap::from([("tt-ui".to_owned(), ui)])
}
