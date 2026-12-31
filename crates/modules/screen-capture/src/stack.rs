//! The bottom right corner is shared: while the window of a GIF being made is there, the
//! cards sit above it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use slint::Timer;

thread_local! {
    static TAKEN: Cell<u32> = const { Cell::new(0) };
    static FOLLOWER: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Physical pixels that are taken above the margin of the corner.
pub(crate) fn taken() -> u32 {
    TAKEN.get()
}

/// `moved` puts the cards that are up back in their corner; the newest follower counts.
pub(crate) fn follow(moved: impl Fn() + 'static) {
    FOLLOWER.set(Some(Rc::new(moved)));
}

/// Takes `height` pixels of the corner, or gives them back with 0.
pub(crate) fn set(height: u32) {
    if TAKEN.replace(height) == height {
        return;
    }
    let Some(moved) = FOLLOWER.with_borrow(Clone::clone) else {
        return;
    };
    // later: this is called while a window of the corner is being changed
    Timer::single_shot(Duration::ZERO, move || moved());
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_corner_is_taken_and_given_back() {
        assert_eq!(super::taken(), 0);
        super::set(120);
        assert_eq!(super::taken(), 120);
        super::set(0);
        assert_eq!(super::taken(), 0);
    }
}
