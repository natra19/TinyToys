//! The game overlay: a click-through window that never takes the focus, and a watcher of the
//! foreground window.
//!
//! Nothing here opens another process or loads code into one. The window is not excluded from
//! screen capture.

mod facts;
mod style;
mod watch;

pub use facts::{ForegroundFacts, FrontMonitor, facts_of, foreground_facts};
pub use style::{OverlayStyle, alpha};
pub use watch::{WatchError, WatchEvent, Watcher};

#[cfg(feature = "test-support")]
pub use watch::live_hooks;
