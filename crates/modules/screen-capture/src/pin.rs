//! Pinned pictures: small windows on top, moved by dragging, scaled by the wheel. They hold
//! the flattened picture, so nothing hidden is in them, and they go with the module.

pub(crate) mod state;
mod window;

pub(crate) use state::{Budget, Refused, Slot};
pub(crate) use window::{Pin, PinEvent, Spot};
