use super::{format, parse_hex};
use crate::module::Rgb;
use crate::settings::ColorFormat;

/// Computed by a separate script with exact fractions for HSL and the CSS Color 4 sample code
/// for OKLCH (linear sRGB to XYZ D65 to OKLab, <https://www.w3.org/TR/css-color-4/>), which
/// uses other matrices than the implementation. Primaries also match the usual CSS samples.
const GOLDEN: &[(&str, &str, &str, &str)] = &[
    (
        "#2F6FEB",
        "47, 111, 235",
        "220, 82%, 55%",
        "57.3% 0.199 261.8",
    ),
    ("#000000", "0, 0, 0", "0, 0%, 0%", "0.0% 0 0"),
    ("#FFFFFF", "255, 255, 255", "0, 0%, 100%", "100.0% 0 0"),
    ("#010101", "1, 1, 1", "0, 0%, 0%", "6.7% 0 0"),
    ("#7F7F7F", "127, 127, 127", "0, 0%, 50%", "59.6% 0 0"),
    ("#808080", "128, 128, 128", "0, 0%, 50%", "60.0% 0 0"),
    ("#CCCCCC", "204, 204, 204", "0, 0%, 80%", "84.5% 0 0"),
    (
        "#808081",
        "128, 128, 129",
        "240, 0%, 50%",
        "60.0% 0.001 286.4",
    ),
    ("#FF0000", "255, 0, 0", "0, 100%, 50%", "62.8% 0.258 29.2"),
    (
        "#00FF00",
        "0, 255, 0",
        "120, 100%, 50%",
        "86.6% 0.295 142.5",
    ),
    (
        "#0000FF",
        "0, 0, 255",
        "240, 100%, 50%",
        "45.2% 0.313 264.1",
    ),
    (
        "#FFFF00",
        "255, 255, 0",
        "60, 100%, 50%",
        "96.8% 0.211 109.8",
    ),
    (
        "#00FFFF",
        "0, 255, 255",
        "180, 100%, 50%",
        "90.5% 0.155 194.8",
    ),
    (
        "#FF00FF",
        "255, 0, 255",
        "300, 100%, 50%",
        "70.2% 0.322 328.4",
    ),
    // HSL hue 359.76 and 359.53 round to 360, written 0; 359.06 stays 359
    ("#FF0001", "255, 0, 1", "0, 100%, 50%", "62.8% 0.258 29.2"),
    ("#FF0002", "255, 0, 2", "0, 100%, 50%", "62.8% 0.258 29.1"),
    ("#FF0004", "255, 0, 4", "359, 100%, 50%", "62.8% 0.258 29.0"),
    // OKLCH hue 359.98 rounds to 360, written 0.0
    (
        "#FF0088",
        "255, 0, 136",
        "328, 100%, 50%",
        "64.8% 0.263 0.0",
    ),
    ("#000001", "0, 0, 1", "240, 100%, 0%", "3.0% 0.021 264.1"),
    ("#010000", "1, 0, 0", "0, 100%, 0%", "4.2% 0.017 29.2"),
    ("#030201", "3, 2, 1", "30, 50%, 1%", "8.7% 0.008 74.9"),
    ("#0A0B0C", "10, 11, 12", "210, 9%, 4%", "14.9% 0.003 248.1"),
    (
        "#FEFFFF",
        "254, 255, 255",
        "180, 100%, 100%",
        "99.9% 0.001 197.1",
    ),
    (
        "#663399",
        "102, 51, 153",
        "270, 50%, 40%",
        "44.0% 0.160 303.4",
    ),
    (
        "#FFA500",
        "255, 165, 0",
        "39, 100%, 50%",
        "79.3% 0.171 70.7",
    ),
    (
        "#DA70D6",
        "218, 112, 214",
        "302, 59%, 65%",
        "70.2% 0.181 328.7",
    ),
];

#[test]
fn matches_the_golden_values_in_all_four_formats() {
    for &(hex, rgb, hsl, oklch) in GOLDEN {
        let color = parse_hex(hex).expect("invariant: golden codes are valid");
        assert_eq!(format(color, ColorFormat::Hex), hex);
        assert_eq!(format(color, ColorFormat::Rgb), format!("rgb({rgb})"));
        assert_eq!(
            format(color, ColorFormat::Hsl),
            format!("hsl({hsl})"),
            "{hex}"
        );
        assert_eq!(
            format(color, ColorFormat::Oklch),
            format!("oklch({oklch})"),
            "{hex}"
        );
    }
}

#[test]
fn every_colour_of_a_dense_grid_formats_and_round_trips() {
    // 0, 5, .. 255 per channel: both ends of each are included
    for red in (0..=255).step_by(5) {
        for green in (0..=255).step_by(5) {
            for blue in (0..=255).step_by(5) {
                let color = Rgb(red, green, blue);
                assert_eq!(parse_hex(&format(color, ColorFormat::Hex)), Some(color));
                for other in [ColorFormat::Rgb, ColorFormat::Hsl, ColorFormat::Oklch] {
                    let code = format(color, other);
                    assert!(!code.contains("-") && !code.contains("NaN"), "{code}");
                    assert!(
                        !code.contains("(360") && !code.ends_with(" 360.0)"),
                        "{code}"
                    );
                }
            }
        }
    }
}

#[test]
fn every_channel_value_round_trips_through_hex() {
    for value in 0..=255 {
        for color in [Rgb(value, 0, 0), Rgb(0, value, 0), Rgb(0, 0, value)] {
            assert_eq!(parse_hex(&format(color, ColorFormat::Hex)), Some(color));
        }
    }
}

#[test]
fn greys_have_no_chroma_or_saturation() {
    for value in 0..=255 {
        let grey = Rgb(value, value, value);
        assert!(format(grey, ColorFormat::Hsl).starts_with("hsl(0, 0%, "));
        assert!(format(grey, ColorFormat::Oklch).ends_with("% 0 0)"));
    }
}

#[test]
fn parses_only_six_digit_codes_with_a_hash() {
    assert_eq!(parse_hex("#2f6FeB"), Some(Rgb(47, 111, 235)));
    for text in [
        "", "#", "2F6FEB", "#FFF", "#2F6FEB0", "#+12345", "#GG0000", " #000000", "#éé0",
    ] {
        assert_eq!(parse_hex(text), None, "{text}");
    }
}
