//! Colour Picker logic: the four text formats, the recent colours and the magnifier.

mod format;
pub mod loupe;
mod recent;

pub use format::{format, parse_hex};
pub use recent::{Recent, RecentError};
