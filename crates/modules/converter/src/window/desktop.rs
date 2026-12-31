//! What the window needs from outside: the clock, the locale, the clipboard, the keyboard
//! focus and one timer. The real one is in `module::live`; tests use `fake`.

use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use tt_core::units::Separators;

use crate::ui::ConverterWindow;

pub(crate) trait Desktop {
    fn now(&self) -> Timestamp;
    fn local_zone(&self) -> TimeZone;
    fn separators(&self) -> Separators;
    /// Writes `text` as a normal clipboard entry, off the UI thread; the answer comes back
    /// through `Converter::copied`.
    fn copy(&self, text: String);
    /// Notes which window has the keyboard, before this one opens.
    fn remember_focus(&self);
    fn return_focus(&self);
    fn has_keyboard(&self, window: &slint::Window) -> bool;
    fn activate(&self, window: &slint::Window);
    /// Places the shown window, themes its title bar and gives it the keyboard.
    fn present(&self, ui: &ConverterWindow, dark: bool);
    fn retheme(&self, ui: &ConverterWindow, dark: bool);
    /// Replaces the one timer.
    fn arm(&self, after: Duration, fire: Box<dyn FnOnce()>);
    fn disarm(&self);
}
