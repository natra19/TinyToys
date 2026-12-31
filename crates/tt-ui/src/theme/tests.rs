use super::{Rgb, Theme};

#[test]
fn text_on_the_accent_is_black_or_white_by_contrast() {
    let on = |accent| {
        Theme {
            dark: false,
            accent,
            high_contrast: None,
        }
        .on_accent()
    };
    assert_eq!(on(Rgb(0x00, 0x5F, 0xB8)), Rgb(255, 255, 255));
    assert_eq!(on(Rgb(0x60, 0xCD, 0xFF)), Rgb(0, 0, 0));
}
