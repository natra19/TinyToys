//! The boundary to the real window. It lives on the UI thread.

use std::rc::Rc;

use tt_win::window_style::Point;

use super::content::Content;
use super::place::Screen;
use super::visibility::Foreground;

/// What the window sees while it exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverlayEvent {
    Foreground(Foreground),
    /// The session was locked or unlocked.
    Locked(bool),
    /// The drawn window has another size than [`OverlayWindow::show`] said, in physical
    /// pixels: its native window came later, or it moved to a monitor of another DPI.
    Sized((i32, i32)),
    /// The native window could not be set up.
    Failed,
}

/// Reports an event, on the UI thread. Never call it from inside a method of
/// [`OverlayWindow`]: post it.
pub type OverlayReport = Rc<dyn Fn(OverlayEvent)>;

#[derive(Debug, thiserror::Error)]
#[error("the overlay window failed: {0}")]
pub struct OverlayError(pub String);

/// Made when the overlay is switched on and dropped when it is switched off; while it
/// exists it watches the foreground window and the session, also when nothing is drawn.
pub trait OverlayWindow {
    /// The facts as they are now.
    fn foreground(&mut self) -> Foreground;
    fn screens(&mut self) -> Vec<Screen>;
    /// Creates the window if there is none, draws `content` and returns its size in
    /// physical pixels. It never takes focus or clicks.
    fn show(&mut self, content: &Content) -> Result<(i32, i32), OverlayError>;
    /// Moves the top left corner, in physical pixels.
    fn place(&mut self, at: Point) -> Result<(), OverlayError>;
    /// 70 to 100 percent.
    fn set_opacity(&mut self, percent: u8) -> Result<(), OverlayError>;
    /// Destroys the window; the watching goes on.
    fn hide(&mut self);
}
