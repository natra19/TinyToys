//! The overlay without its window: metrics and their texts, placement, when it is shown, and
//! what it asks of the sampler. The window is behind [`OverlayWindow`].

mod content;
mod demand;
pub(crate) mod fps;
mod metrics;
mod native;
mod place;
pub(crate) mod runtime;
mod visibility;
mod window;

pub use content::{Content, Field, NO_DATA, compose};
pub use demand::{INTERVAL, demand_for};
pub use metrics::{Metric, State, Value, chosen, read};
pub use native::native_overlay;
pub use place::{MARGIN, Screen, choose, position};
pub use visibility::{Event, Foreground, NOTICE, Visibility};
pub use window::{OverlayError, OverlayEvent, OverlayReport, OverlayWindow};

pub use crate::module::MakeOverlay;

#[cfg(test)]
pub(crate) mod fake;
