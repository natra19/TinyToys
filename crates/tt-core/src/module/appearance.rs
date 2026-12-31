//! What a window needs to know to colour itself.

/// An sRGB colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// System colours of the active high-contrast theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HighContrast {
    pub background: Rgb,
    pub text: Rgb,
    pub highlight: Rgb,
    pub highlight_text: Rgb,
    pub disabled: Rgb,
}

/// The theme in force: the user's choice combined with what Windows says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Appearance {
    pub dark: bool,
    pub accent: Rgb,
    pub high_contrast: Option<HighContrast>,
}

impl Appearance {
    /// Black or white, whichever reads better on the accent.
    pub fn on_accent(&self) -> Rgb {
        let Rgb(r, g, b) = self.accent;
        let linear = |c: u8| {
            let c = f32::from(c) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let luminance = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
        // contrast against black beats contrast against white above this luminance
        if luminance > 0.179 {
            Rgb(0, 0, 0)
        } else {
            Rgb(255, 255, 255)
        }
    }
}
