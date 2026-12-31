//! How the theme values of `tt_core` reach a window's `Tokens` global.

pub use tt_core::{Appearance as Theme, HighContrast, Rgb};

/// Pushes a [`Theme`] into the `Tokens` global of one window.
///
/// Globals are generated per crate, so this is a macro: call it where `Tokens` (re-exported by the
/// window's `.slint` file) is in scope, once per window and again when the system theme changes.
#[macro_export]
macro_rules! apply_theme {
    ($window:expr, $theme:expr) => {{
        let theme: &$crate::Theme = $theme;
        let color = |c: $crate::Rgb| ::slint::Color::from_rgb_u8(c.0, c.1, c.2);
        let tokens = ::slint::ComponentHandle::global::<Tokens<'_>>($window);
        tokens.set_dark(theme.dark);
        tokens.set_accent(color(theme.accent));
        tokens.set_on_accent(color(theme.on_accent()));
        tokens.set_high_contrast(theme.high_contrast.is_some());
        if let Some(system) = theme.high_contrast {
            tokens.set_hc_background(color(system.background));
            tokens.set_hc_text(color(system.text));
            tokens.set_hc_highlight(color(system.highlight));
            tokens.set_hc_highlight_text(color(system.highlight_text));
            tokens.set_hc_disabled(color(system.disabled));
        }
    }};
}

#[cfg(test)]
mod tests;
