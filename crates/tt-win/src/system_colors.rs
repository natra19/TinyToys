//! Accent colour, high contrast and light or dark app mode.

use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW,
    COLOR_WINDOWTEXT, GetSysColor, SYS_COLOR_INDEX,
};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};

use crate::registry;

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppTheme {
    Light,
    Dark,
}

#[derive(Debug, thiserror::Error)]
#[error("system colors: {0}")]
pub struct ColorError(#[from] windows::core::Error);

fn color(kind: UIColorType) -> Result<Rgb, ColorError> {
    let value = UISettings::new()?.GetColorValue(kind)?;
    Ok(Rgb {
        r: value.R,
        g: value.G,
        b: value.B,
    })
}

pub fn accent() -> Result<Rgb, ColorError> {
    color(UIColorType::Accent)
}

/// The colours of the active Windows theme that a high-contrast UI must use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContrastColors {
    pub window: Rgb,
    pub text: Rgb,
    pub highlight: Rgb,
    pub highlight_text: Rgb,
    pub disabled_text: Rgb,
    pub button_face: Rgb,
}

fn system_color(index: SYS_COLOR_INDEX) -> Rgb {
    // SAFETY: no preconditions. The value is 0x00BBGGRR.
    let [r, g, b, _] = unsafe { GetSysColor(index) }.to_le_bytes();
    Rgb { r, g, b }
}

/// Meaningful while [`high_contrast`] is true; otherwise the classic colours.
pub fn contrast_colors() -> ContrastColors {
    ContrastColors {
        window: system_color(COLOR_WINDOW),
        text: system_color(COLOR_WINDOWTEXT),
        highlight: system_color(COLOR_HIGHLIGHT),
        highlight_text: system_color(COLOR_HIGHLIGHTTEXT),
        disabled_text: system_color(COLOR_GRAYTEXT),
        button_face: system_color(COLOR_BTNFACE),
    }
}

/// Light or dark taskbar and tray, which Windows sets apart from the app mode.
pub fn taskbar_theme() -> Result<AppTheme, ColorError> {
    let light = registry::read_dword(PERSONALIZE, "SystemUsesLightTheme")?;
    // Without the value the taskbar is dark.
    Ok(if light.unwrap_or(0) == 0 {
        AppTheme::Dark
    } else {
        AppTheme::Light
    })
}

/// The app mode shows in the system background colour: black in dark mode.
pub fn app_theme() -> Result<AppTheme, ColorError> {
    let background = color(UIColorType::Background)?;
    let dark = u16::from(background.r) + u16::from(background.g) + u16::from(background.b) < 384;
    Ok(if dark {
        AppTheme::Dark
    } else {
        AppTheme::Light
    })
}

pub fn high_contrast() -> Result<bool, ColorError> {
    let size = size_of::<HIGHCONTRASTW>() as u32;
    let mut info = HIGHCONTRASTW {
        cbSize: size,
        ..Default::default()
    };
    // SAFETY: `info` is the struct this action expects, with its size set.
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            size,
            Some((&raw mut info).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }?;
    Ok(info.dwFlags.0 & HCF_HIGHCONTRASTON.0 != 0)
}

#[cfg(test)]
mod tests;
