//! Always On Top: keeps chosen windows above the others.
//!
//! `policy` decides what the hotkey does, `engine` keeps the pinned list, `module` connects
//! both to the app. The Win32 work (topmost, borders, hooks) is `tt_win::pins`.

mod backend;
mod engine;
mod module;
mod policy;
mod style;

pub use engine::PinnedWindow;
pub use module::{AlwaysOnTopModule, Shared};
