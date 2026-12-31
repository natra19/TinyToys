//! Movable global memory, the carrier of clipboard data.

use windows::Win32::Foundation::{GlobalFree, HGLOBAL};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};

/// A copy of the block, or `None` if it is empty, unreadable or over `limit`.
pub(crate) fn read(block: HGLOBAL, limit: usize) -> Option<Vec<u8>> {
    // SAFETY: callers pass blocks that stay alive during the call (owned by the
    // open clipboard or a live stream); the copy is bounded by GlobalSize.
    unsafe {
        let size = GlobalSize(block);
        if size == 0 || size > limit {
            return None;
        }
        let pointer = GlobalLock(block).cast::<u8>();
        if pointer.is_null() {
            return None;
        }
        let data = std::slice::from_raw_parts(pointer, size).to_vec();
        // Reports an error when the lock count reaches zero, which is the goal.
        let _ = GlobalUnlock(block);
        Some(data)
    }
}

pub(crate) fn size(block: HGLOBAL) -> usize {
    // SAFETY: callers pass a live block.
    unsafe { GlobalSize(block) }
}

/// A block holding a copy of bytes, freed on drop unless handed over.
pub(crate) struct Block(pub(crate) HGLOBAL);

impl Block {
    pub(crate) fn new(data: &[u8]) -> windows::core::Result<Self> {
        // SAFETY: the block is at least as long as `data`.
        unsafe {
            let block = Self(GlobalAlloc(GMEM_MOVEABLE, data.len().max(1))?);
            let pointer = GlobalLock(block.0).cast::<u8>();
            if pointer.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), pointer, data.len());
            let _ = GlobalUnlock(block.0);
            Ok(block)
        }
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: still owned by this value. Nothing to do on failure.
        let _ = unsafe { GlobalFree(Some(self.0)) };
    }
}
