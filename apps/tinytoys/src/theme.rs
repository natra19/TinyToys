//! The colours Windows asks for, combined with the user's theme choice.

use tt_core::settings::Theme as Choice;
use tt_core::{Appearance, HighContrast, Rgb};
use tt_win::system_colors::{
    AppTheme, accent, app_theme, contrast_colors, high_contrast, taskbar_theme,
};

const DEFAULT_ACCENT: Rgb = Rgb(0x00, 0x5F, 0xB8);

fn system_dark() -> bool {
    app_theme().is_ok_and(|theme| theme == AppTheme::Dark)
}

/// The taskbar has its own mode; dark when it cannot be read, as Windows does.
pub(crate) fn taskbar_dark() -> bool {
    taskbar_theme().map_or(true, |theme| theme == AppTheme::Dark)
}

fn rgb(color: tt_win::system_colors::Rgb) -> Rgb {
    Rgb(color.r, color.g, color.b)
}

pub(crate) fn current(choice: Choice) -> Appearance {
    let contrast = high_contrast().unwrap_or(false);
    let dark = match choice {
        // a high-contrast theme overrides the choice
        _ if contrast => system_dark(),
        Choice::Light => false,
        Choice::Dark => true,
        Choice::System => system_dark(),
    };
    let high_contrast = contrast.then(|| {
        let system = contrast_colors();
        HighContrast {
            background: rgb(system.window),
            text: rgb(system.text),
            highlight: rgb(system.highlight),
            highlight_text: rgb(system.highlight_text),
            disabled: rgb(system.disabled_text),
        }
    });
    Appearance {
        dark,
        accent: accent().map_or(DEFAULT_ACCENT, rgb),
        high_contrast,
    }
}
