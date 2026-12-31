//! The text forms of a colour, from its 8-bit sRGB values, rounded once at output.

use crate::module::Rgb;
use crate::settings::ColorFormat;

/// The code of `color`, as copied to the clipboard.
pub fn format(color: Rgb, format: ColorFormat) -> String {
    match format {
        ColorFormat::Hex => hex(color),
        ColorFormat::Rgb => {
            let Rgb(red, green, blue) = color;
            format!("rgb({red}, {green}, {blue})")
        }
        ColorFormat::Hsl => hsl(color),
        ColorFormat::Oklch => oklch(color),
    }
}

/// Reads `#RRGGBB`, in either case. Anything else is `None`.
pub fn parse_hex(text: &str) -> Option<Rgb> {
    let digits = text
        .strip_prefix('#')
        .filter(|hex| hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))?;
    let value = u32::from_str_radix(digits, 16).ok()?;
    let [_, red, green, blue] = value.to_be_bytes();
    Some(Rgb(red, green, blue))
}

pub(super) fn hex(Rgb(red, green, blue): Rgb) -> String {
    format!("#{red:02X}{green:02X}{blue:02X}")
}

/// Integer arithmetic throughout, so that an exact half really rounds up.
fn hsl(Rgb(red, green, blue): Rgb) -> String {
    let (r, g, b) = (i32::from(red), i32::from(green), i32::from(blue));
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let (sum, delta) = (max + min, max - min);
    // sum / 2 / 255 * 100
    let lightness = rounded(sum * 100, 510);
    if delta == 0 {
        return format!("hsl(0, 0%, {lightness}%)");
    }
    let saturation = rounded(delta * 100, 255 - (sum - 255).abs());
    // the hue in degrees, times `delta`
    let turned = if max == r {
        60 * (g - b)
    } else if max == g {
        60 * (b - r) + 120 * delta
    } else {
        60 * (r - g) + 240 * delta
    };
    let hue = rounded(turned.rem_euclid(360 * delta), delta) % 360;
    format!("hsl({hue}, {saturation}%, {lightness}%)")
}

/// `numerator / denominator` for non-negative values, halves away from zero.
fn rounded(numerator: i32, denominator: i32) -> i32 {
    (2 * numerator + denominator) / (2 * denominator)
}

fn oklch(color: Rgb) -> String {
    let [lightness, a, b] = oklab(color);
    // whole units of the last printed digit: no "-0" can appear
    let lightness = (lightness * 1000.0).round() as u32;
    let lightness = format!("{}.{}", lightness / 10, lightness % 10);
    let chroma = (a.hypot(b) * 1000.0).round() as u32;
    if chroma == 0 {
        return format!("oklch({lightness}% 0 0)");
    }
    let degrees = b.atan2(a).to_degrees().rem_euclid(360.0);
    let hue = (degrees * 10.0).round() as u32 % 3600;
    format!(
        "oklch({lightness}% {}.{:03} {}.{})",
        chroma / 1000,
        chroma % 1000,
        hue / 10,
        hue % 10
    )
}

/// Björn Ottosson's conversion, <https://bottosson.github.io/posts/oklab/>.
fn oklab(Rgb(red, green, blue): Rgb) -> [f64; 3] {
    let linear = |channel: u8| {
        let value = f64::from(channel) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (linear(red), linear(green), linear(blue));
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s,
    ]
}

#[cfg(test)]
mod tests;
