//! Zeroing buffers that held identifiers (serial numbers, MAC addresses, instance ids).

use std::sync::atomic::{Ordering, compiler_fence};

/// Overwrites every item with its default, in a way the optimiser may not remove.
pub(crate) fn wipe<T: Copy + Default>(buffer: &mut [T]) {
    for item in buffer {
        // SAFETY: a valid, aligned and exclusive reference.
        unsafe { std::ptr::write_volatile(item, T::default()) };
    }
    compiler_fence(Ordering::SeqCst);
}

#[cfg(test)]
mod tests;
