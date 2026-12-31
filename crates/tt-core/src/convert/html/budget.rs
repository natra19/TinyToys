//! The output cap. Text is charged when it is first written, and wrappers (quotes, lists,
//! tables) charge what they add, so all strings alive together stay near the cap.

use std::cell::Cell;

use crate::convert::MAX_TEXT_BYTES;

pub(super) struct Budget {
    /// `None` once something did not fit.
    left: Cell<Option<usize>>,
}

impl Budget {
    pub fn new() -> Self {
        Budget {
            left: Cell::new(Some(MAX_TEXT_BYTES)),
        }
    }

    /// Takes `bytes`. `false` means the output is too large and the caller must not build it.
    pub fn charge(&self, bytes: usize) -> bool {
        self.left
            .set(self.left.get().and_then(|left| left.checked_sub(bytes)));
        !self.is_exhausted()
    }

    /// Whether `bytes` more would fit, without taking them.
    pub fn fits(&self, bytes: usize) -> bool {
        self.left.get().is_some_and(|left| bytes <= left)
    }

    pub fn is_exhausted(&self) -> bool {
        self.left.get().is_none()
    }
}
