//! The border style the settings and the theme ask for.

use tt_core::settings::{AlwaysOnTop, BorderColor};
use tt_core::{Appearance, Rgb};
use tt_win::pins::BorderStyle;

/// The mid tone of the pin tool, light and dark: `Tokens.pin.mid` in `tt-ui`. A test keeps
/// them equal.
const PIN_MID: (Rgb, Rgb) = (Rgb(0xA2, 0x5A, 0x55), Rgb(0xD8, 0x9D, 0x97));

pub(crate) fn border_style(settings: &AlwaysOnTop, theme: &Appearance) -> BorderStyle {
    let Rgb(r, g, b) = match settings.border_color {
        BorderColor::Tool => match theme.high_contrast {
            Some(system) => system.highlight,
            None if theme.dark => PIN_MID.1,
            None => PIN_MID.0,
        },
        BorderColor::Accent => theme.accent,
        BorderColor::Rgb { red, green, blue } => Rgb(red, green, blue),
    };
    BorderStyle {
        show: settings.show_border,
        color: (r, g, b),
        thickness: settings.border_thickness,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(dark: bool) -> Appearance {
        Appearance {
            dark,
            accent: Rgb(1, 2, 3),
            high_contrast: None,
        }
    }

    fn color(choice: BorderColor, dark: bool) -> (u8, u8, u8) {
        let settings = AlwaysOnTop {
            border_color: choice,
            ..AlwaysOnTop::default()
        };
        border_style(&settings, &theme(dark)).color
    }

    #[test]
    fn colors_follow_the_choice() {
        assert_eq!(color(BorderColor::Accent, false), (1, 2, 3));
        let custom = BorderColor::Rgb {
            red: 4,
            green: 5,
            blue: 6,
        };
        assert_eq!(color(custom, true), (4, 5, 6));
        assert_eq!(color(BorderColor::Tool, true), (0xD8, 0x9D, 0x97));
    }

    #[test]
    fn the_tool_color_is_the_token() {
        let path = tt_ui::library_paths()["tt-ui"].join("tokens.slint");
        let tokens = std::fs::read_to_string(path).expect("tokens");
        let block = tokens
            .split_once("<ToolColors> pin:")
            .expect("pin tokens")
            .1;
        let hex = |c: Rgb| format!("#{:02X}{:02X}{:02X}", c.0, c.1, c.2);
        let wanted = format!("mid: root.pick({}, {})", hex(PIN_MID.0), hex(PIN_MID.1));
        let found = block.split_once("};").expect("end of block").0;
        assert!(found.contains(&wanted), "{wanted} not in {found}");
    }
}
