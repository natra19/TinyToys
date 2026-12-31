//! Scrolling capture as the user sees it: what the panel says, where it and the frame go, and
//! what its keys and buttons do. The capture itself runs in [`tt_win::scroll`]; here it is a
//! [`Capture`], so that all of this is tested without a desktop.

mod face;
mod place;
mod session;
mod state;
mod thumb;
mod windows;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use face::Face;
#[cfg(test)]
pub(crate) use face::PanelMode;
pub(crate) use place::home;
pub(crate) use session::{Capture, Message, Next, ScrollView, Session, Started};
pub(crate) use state::Command;
pub(crate) use thumb::Thumbnails;
pub(crate) use windows::Panel;
#[cfg(test)]
pub(crate) use {
    place::{chip, edges, panel},
    state::State,
    windows::{set_face, tips},
};

/// The smallest region that can be joined.
pub(crate) const MIN_HEIGHT: u32 = tt_core::capture::stitch::MIN_HEIGHT;
pub(crate) const TOO_SHORT: &str = "Select a taller part.";
