//! Processes: the system snapshot, what a handle tells about one, and the actions on one.
//!
//! A process is addressed by [`ProcessIdentity`] (PID plus creation time), never by PID alone.
//! Command lines, paths and names returned here are never logged.

mod action;
mod apps;
mod details;
mod facts;
mod icon;
mod open;
mod own;
mod snapshot;

pub use action::{Rights, Target};
pub use details::details;
pub use facts::facts;
pub use icon::{Icon, icon};
pub use own::{own_image_path, windows_directory};
pub use snapshot::Snapshot;
pub use tt_core::perf::ProcessIdentity;

use crate::OsError;

#[derive(Debug, thiserror::Error)]
pub enum ProcessError {
    /// It exited, or its PID now belongs to another process.
    #[error("the process already ended")]
    Gone,
    #[error("Windows denies access to the process")]
    AccessDenied,
    /// Windows or TinyToys needs it; nothing was done.
    #[error("the process is needed and is left alone")]
    Critical,
    /// Windows accepted the change and did not apply it.
    #[error("the change was not applied")]
    NotApplied,
    /// The snapshot does not have the layout this code was written for.
    #[error("unexpected process list layout")]
    Layout,
    #[error("process: {0}")]
    Os(#[from] OsError),
}
