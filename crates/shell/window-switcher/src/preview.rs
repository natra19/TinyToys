//! When the live preview is registered: after the opening fade, then at once ("Previews").

use std::any::Any;
use std::time::Duration;

use slint::{Timer, TimerMode};
use tt_core::switcher::RectF;

/// The selected window's preview as the layout wants it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Wish {
    pub(crate) window: isize,
    pub(crate) area: RectF,
}

/// Until the opening fade is over.
const OPENING: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(crate) struct Preview {
    wish: Option<Wish>,
    place: Option<RectF>,
    live: Option<(isize, Box<dyn Any>)>,
    settle: Timer,
}

impl Preview {
    pub(crate) fn is_live(&self) -> bool {
        self.live.is_some()
    }

    pub(crate) fn wish(&self) -> Option<Wish> {
        self.wish
    }

    /// Removes the thumbnail and forgets where it was.
    pub(crate) fn release(&mut self) {
        self.settle.stop();
        self.wish = None;
        self.place = None;
        self.live = None;
    }

    /// Takes the new wish. `settled` is called later when the preview has to wait for the
    /// opening fade; it then calls [`Preview::show`]. True when `show` should run now.
    pub(crate) fn update(
        &mut self,
        wish: Option<Wish>,
        motion: bool,
        settled: impl Fn() + 'static,
    ) -> bool {
        let Some(wish) = wish else {
            // nothing to show for this selection; the slot stays where it was
            self.wish = None;
            self.live = None;
            return false;
        };
        let opening = self.place.is_none();
        if self.place != Some(wish.area) {
            self.live = None;
            self.place = Some(wish.area);
            if opening && motion {
                self.wish = Some(wish);
                self.settle.start(TimerMode::SingleShot, OPENING, settled);
                return false;
            }
            self.settle.stop();
        }
        self.wish = Some(wish);
        !self.settle.running() && self.live.as_ref().map(|live| live.0) != Some(wish.window)
    }

    /// The thumbnail `made` for the current wish; `None` when there is nothing to show.
    pub(crate) fn show(&mut self, made: Option<Box<dyn Any>>) {
        let window = self.wish.map(|wish| wish.window);
        self.live = window.zip(made);
    }

    /// The old thumbnail goes before the next one is made.
    pub(crate) fn clear(&mut self) {
        self.live = None;
    }
}
