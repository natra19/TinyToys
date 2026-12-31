//! Text that reaches a window from outside Slint's own key handling.

use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, SharedString};

/// A function that types a character into what has the keyboard in `ui`'s window, as one press
/// and release. It does nothing once the window is gone.
pub fn char_typer<T: ComponentHandle + 'static>(ui: &T) -> impl Fn(char) + 'static {
    let weak = ui.as_weak();
    move |typed| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let text = SharedString::from(typed.encode_utf8(&mut [0; 4]) as &str);
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text });
    }
}

/// Forgets the modifier keys, before a window goes away. Slint keeps them for the whole app, and
/// a release that comes after the window is gone never reaches it: the next window would take
/// Enter for Ctrl+Enter and would not type. A window that gets the keyboard while a modifier is
/// still held is told so again.
pub fn release_modifiers(window: &slint::Window) {
    for key in [
        Key::Control,
        Key::ControlR,
        Key::Shift,
        Key::ShiftR,
        Key::Alt,
        Key::Meta,
        Key::MetaR,
    ] {
        window.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    }
}
