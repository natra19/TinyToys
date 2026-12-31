//! The pictures of the tray menu entries: Fluent icons in the menu's text colour, drawn at
//! the size of the screen the menu opens on.

use super::model;

macro_rules! fluent {
    ($name:literal) => {
        include_str!(concat!(
            "../../../../../crates/tt-ui/ui/icons/",
            $name,
            ".svg"
        ))
    };
}

/// The logo keeps its own colours.
const LOGO: &str = include_str!("../../../../../crates/tt-ui/ui/logo/logo-light.svg");
const RECORD: &str = include_str!("../../../icons/record.svg");

pub(super) const OPEN_TINYTOYS: &str = "Open TinyToys";
pub(super) const QUIT: &str = "Quit";

/// The class of the window Slint owns the tray icon with (i-slint-core 1.19.1). With another
/// one the menu stays without pictures.
const TRAY_WINDOW: &str = "SlintSystemTrayWindow";

fn svg(name: &str) -> Option<(&'static str, bool)> {
    let tinted = match name {
        OPEN_TINYTOYS => return Some((LOGO, false)),
        model::QUICK_ACCESS => fluent!("apps-list"),
        model::CAPTURE => fluent!("screenshot"),
        model::CAPTURE_WINDOW => fluent!("window"),
        model::RECORD => RECORD,
        model::PICK_COLOR => fluent!("eyedropper"),
        model::NEW_NOTE => fluent!("note"),
        model::PERFORMANCE => fluent!("pulse"),
        model::KEEP_AWAKE => fluent!("drink-coffee"),
        "Stop recording" => fluent!("square"),
        "Pause recording" => fluent!("pause"),
        "Resume recording" => fluent!("play"),
        "Restore previous clipboard" => fluent!("arrow-counterclockwise"),
        QUIT => fluent!("power"),
        _ if name.starts_with("Clear collection") => fluent!("delete"),
        _ => return None,
    };
    Some((tinted, true))
}

/// The same picture with `size` pixels as its own size, so that it is drawn sharp.
fn sized(svg: &str, size: u32) -> String {
    let at = |side: &str| {
        let start = svg.find(side)? + side.len();
        Some((start, start + svg[start..].find('"')?))
    };
    match (at("width=\""), at("height=\"")) {
        (Some((width, after_width)), Some((height, after_height))) if after_width < height => {
            format!(
                "{}{size}{}{size}{}",
                &svg[..width],
                &svg[after_width..height],
                &svg[after_height..]
            )
        }
        _ => svg.to_owned(),
    }
}

/// `size`×`size` pixels, premultiplied BGRA from the top row down, as a menu takes them.
pub(super) fn paint(name: &str, size: u32, ink: [u8; 3]) -> Option<Vec<u8>> {
    let (svg, tinted) = svg(name)?;
    let image = slint::Image::load_from_svg_data(sized(svg, size).as_bytes()).ok()?;
    let buffer = image.to_rgba8_premultiplied()?;
    if (buffer.width(), buffer.height()) != (size, size) {
        return None;
    }
    let pixels = buffer.as_slice().iter().flat_map(|pixel| {
        if tinted {
            let part = |channel: u8| {
                u8::try_from(u16::from(channel) * u16::from(pixel.a) / 255).unwrap_or(u8::MAX)
            };
            [part(ink[2]), part(ink[1]), part(ink[0]), pixel.a]
        } else {
            [pixel.b, pixel.g, pixel.r, pixel.a]
        }
    });
    Some(pixels.collect())
}

/// Puts the pictures into the tray menu from now on. Harmless to call again; false while
/// there is no tray window yet.
pub(super) fn install() -> bool {
    tt_win::menu::decorate(TRAY_WINDOW, paint)
}

#[cfg(test)]
mod tests;
