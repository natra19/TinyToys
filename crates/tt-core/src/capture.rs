//! Pure logic of Screen Capture and screen recording: no Win32, no IO.

pub mod audio;
pub mod document;
pub mod geometry;
pub mod gif;
pub mod names;
pub mod picture;
pub mod qr;
pub mod record;
pub mod scroll;
pub mod stitch;
pub mod temp_names;
pub mod tone_map;

pub use geometry::{Point, Rect};
pub use picture::Picture;
