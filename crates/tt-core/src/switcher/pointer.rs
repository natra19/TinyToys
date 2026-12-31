//! Pointer-movement guard for hover-selects-preview in Quick Switch.
//!
//! A pointer resting where the popup opens, or rows moving under a still pointer during
//! search/paging/reflow, must never change selection. Only real movement beyond 4 logical px
//! from the first pointer position arms hover selection.

/// Logical pixels the pointer must move from its initial position before hover selects.
pub const HOVER_THRESHOLD: f32 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PointerGuard {
    origin: Option<(f32, f32)>,
    last: Option<(f32, f32)>,
    armed: bool,
}

impl PointerGuard {
    /// Records a real pointer move in logical client pixels. Returns `true` when hover
    /// hit-testing should update selection.
    pub fn on_move(&mut self, x: f32, y: f32) -> bool {
        let Some((ox, oy)) = self.origin else {
            self.origin = Some((x, y));
            self.last = Some((x, y));
            return false;
        };
        if !self.armed {
            let dx = x - ox;
            let dy = y - oy;
            self.last = Some((x, y));
            if dx * dx + dy * dy < HOVER_THRESHOLD * HOVER_THRESHOLD {
                return false;
            }
            self.armed = true;
            return true;
        }
        if self.last == Some((x, y)) {
            return false;
        }
        self.last = Some((x, y));
        true
    }

    pub fn is_armed(&self) -> bool {
        self.armed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resting_pointer_and_sub_threshold_jitter_do_not_arm() {
        let mut guard = PointerGuard::default();
        assert!(!guard.on_move(100.0, 200.0));
        assert!(!guard.on_move(100.0, 200.0));
        assert!(!guard.on_move(103.0, 202.0)); // hypot ~3.6 < 4.0
        assert!(!guard.is_armed());
        assert!(guard.on_move(104.0, 200.0)); // exact 4.0 arms
        assert!(guard.is_armed());
        // Duplicate coordinate after arming is ignored; any new coordinate fires.
        assert!(!guard.on_move(104.0, 200.0));
        assert!(guard.on_move(105.0, 200.0));
    }
}
