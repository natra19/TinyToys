//! The overlay without its window: metrics and their texts, history, plots, placement, when it
//! is shown, and what it asks of the sampler. The window is behind [`OverlayWindow`].

mod arrange;
mod content;
mod demand;
pub(crate) mod fps;
mod history;
mod metrics;
mod native;
mod place;
mod plot;
pub(crate) mod runtime;
mod scene;
mod visibility;
mod window;

pub use arrange::{Arrangement, Cell, Measure, arrange};
pub use content::{Content, Field, NO_DATA, compose, compose_with, example_text, preview_content};
pub use demand::{INTERVAL, demand_for};
pub use history::{History, MAX_SAMPLES, SamplePoint};
pub use metrics::{
    HIGH_LOAD_PERCENT, Metric, SLOW_FRAME_MS, SampleValue, State, Value, chosen, is_graphed,
    ordered, read,
};
pub use native::native_overlay;
pub use place::{MARGIN, Screen, choose, position};
pub use plot::{PlotSpec, TRACE_HEIGHT, TRACE_WIDTH};
pub use scene::{Color, Scene, SceneItem, Surroundings, compose_scene, measure_text};
pub use visibility::{Event, Foreground, NOTICE, Visibility};
pub use window::{OverlayError, OverlayEvent, OverlayReport, OverlayWindow};

pub use crate::module::MakeOverlay;

#[cfg(test)]
pub(crate) mod fake;
