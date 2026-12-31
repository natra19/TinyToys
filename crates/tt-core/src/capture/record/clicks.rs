//! The ring drawn into the video at a mouse button press.

use std::time::Duration;

/// How long a ring is shown.
pub const SHOWN: Duration = Duration::from_millis(400);
/// Rings shown at once; older ones give way.
pub const MAX_RINGS: usize = 4;
/// Outer radius on the screen, in pixels.
pub const RADIUS: f32 = 18.0;

/// Places are pixels of the recorded region.
#[derive(Debug, Default)]
pub struct Clicks(Vec<(i32, i32, Duration)>);

impl Clicks {
    pub fn add(&mut self, x: i32, y: i32, at: Duration) {
        if self.0.len() == MAX_RINGS {
            self.0.remove(0);
        }
        self.0.push((x, y, at));
    }

    /// The rings to draw at `now`; old ones are forgotten.
    pub fn shown(&mut self, now: Duration) -> Vec<(i32, i32)> {
        self.0.retain(|&(_, _, at)| now < at + SHOWN);
        self.0.iter().map(|&(x, y, _)| (x, y)).collect()
    }
}
