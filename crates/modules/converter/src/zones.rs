//! The Time zones tab: the places, their strips, and the selected moment.

mod moment;
mod places;
mod strip;

#[cfg(test)]
mod tests;

pub use moment::{Step, clock_time, copy_text, step, step_day, typed_moment};
pub use places::{MAX_PLACES, Places, PlacesFull, Removed};
pub use strip::{Cell, CellState, Group, Row, View, WorkHours, WorkHoursError, WorkRange, view};
pub use tt_core::settings::Place;
