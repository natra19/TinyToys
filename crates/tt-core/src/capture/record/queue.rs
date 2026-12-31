//! The bounded queue between the capture and sound threads and the writer.

use std::collections::VecDeque;

/// Pictures waiting for the writer. A new one is dropped when there is no room.
pub const MAX_WAITING_PICTURES: usize = 4;
/// Sound blocks waiting for the writer (about ten seconds of 10 ms blocks). Sound is never
/// dropped while the writer keeps up at all; past this it is stuck.
pub const MAX_WAITING_SOUNDS: usize = 1000;

#[derive(Debug, PartialEq, Eq)]
pub enum Item<P, S> {
    Picture(P),
    Sound(S),
    /// The pause begins at this media time.
    Cut(std::time::Duration),
}

/// Why a push was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Full;

#[derive(Debug)]
pub struct Queue<P, S> {
    items: VecDeque<Item<P, S>>,
    pictures: usize,
    sounds: usize,
}

impl<P, S> Default for Queue<P, S> {
    fn default() -> Self {
        Self {
            items: VecDeque::new(),
            pictures: 0,
            sounds: 0,
        }
    }
}

impl<P, S> Queue<P, S> {
    pub fn push(&mut self, item: Item<P, S>) -> Result<(), Full> {
        match item {
            Item::Picture(_) if self.pictures >= MAX_WAITING_PICTURES => return Err(Full),
            Item::Picture(_) => self.pictures += 1,
            Item::Sound(_) if self.sounds >= MAX_WAITING_SOUNDS => return Err(Full),
            Item::Sound(_) => self.sounds += 1,
            Item::Cut(_) => {}
        }
        self.items.push_back(item);
        Ok(())
    }

    pub fn pop(&mut self) -> Option<Item<P, S>> {
        let item = self.items.pop_front()?;
        match item {
            Item::Picture(_) => self.pictures -= 1,
            Item::Sound(_) => self.sounds -= 1,
            Item::Cut(_) => {}
        }
        Some(item)
    }
}
