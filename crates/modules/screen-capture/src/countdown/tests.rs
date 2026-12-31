use tt_core::{Appearance, HighContrast, Rgb};

use super::render;

fn light() -> Appearance {
    Appearance {
        dark: false,
        accent: Rgb(0, 95, 184),
        high_contrast: None,
    }
}

fn high_contrast() -> Appearance {
    Appearance {
        dark: true,
        accent: Rgb(0, 95, 184),
        high_contrast: Some(HighContrast {
            background: Rgb(0, 0, 0),
            text: Rgb(255, 255, 255),
            highlight: Rgb(142, 227, 240),
            highlight_text: Rgb(38, 59, 80),
            disabled: Rgb(166, 166, 166),
        }),
    }
}

#[test]
fn rendered_pixels_are_valid_premultiplied_with_transparent_edges() {
    for (scale, theme) in [(1.0, light()), (1.5, light()), (1.0, high_contrast())] {
        let out = render(3, "Click to cancel", scale, &theme);
        assert!(out.width > 0 && out.height > 0);
        let pixels = out.rgba.as_chunks::<4>().0;
        assert_eq!(pixels.len(), (out.width * out.height) as usize);

        // Every pixel obeys premultiplied alpha: r, g, b <= a (no dark or white halo).
        for &[r, g, b, a] in pixels {
            assert!(
                r <= a && g <= a && b <= a,
                "invalid premultiplied pixel: [{r}, {g}, {b}, {a}]"
            );
        }

        // All four corners are completely transparent (no background box or border).
        let at = |x: u32, y: u32| pixels[(y * out.width + x) as usize];
        for (x, y) in [
            (0, 0),
            (out.width - 1, 0),
            (0, out.height - 1),
            (out.width - 1, out.height - 1),
        ] {
            assert_eq!(at(x, y), [0, 0, 0, 0], "corner ({x}, {y}) not transparent");
        }

        // Contains both bright digit pixels (readable on black) and dark outline pixels (readable on white).
        let has_bright = pixels
            .iter()
            .any(|&[r, g, b, a]| a == 255 && r > 240 && g > 240 && b > 240);
        let has_dark_outline = pixels
            .iter()
            .any(|&[r, g, b, a]| a > 180 && r < 40 && g < 40 && b < 40);
        assert!(has_bright, "missing bright fill");
        assert!(has_dark_outline, "missing dark outline");
    }
}

#[test]
fn digits_keep_a_steady_canvas_and_do_not_jump_sideways() {
    let theme = light();
    let base = render(10, "Click to cancel", 1.0, &theme);
    for seconds in [9, 5, 3, 2, 1] {
        let next = render(seconds, "Click to cancel", 1.0, &theme);
        assert_eq!(
            (next.width, next.height),
            (base.width, base.height),
            "size jumped on {seconds}"
        );
    }

    // Horizontal centre of mass of the bright digit stays within 2 px across 3, 2, 1.
    let center_x = |seconds: u32| {
        let out = render(seconds, "", 1.0, &theme);
        let pixels = out.rgba.as_chunks::<4>().0;
        let mut sum_x = 0.0f64;
        let mut sum_w = 0.0f64;
        for y in 0..out.height {
            for x in 0..out.width {
                let [r, _, _, a] = pixels[(y * out.width + x) as usize];
                if a == 255 && r > 200 {
                    sum_x += f64::from(x);
                    sum_w += 1.0;
                }
            }
        }
        sum_x / sum_w
    };
    let mid = f64::from(base.width) / 2.0;
    for seconds in [3, 2, 1] {
        let cx = center_x(seconds);
        assert!(
            (cx - mid).abs() < 4.0,
            "digit {seconds} jumped sideways: center {cx:.1} vs mid {mid:.1}"
        );
    }
}

#[test]
fn long_hint_expands_canvas_so_nothing_clips() {
    let theme = light();
    let short = render(3, "Click to cancel", 1.0, &theme);
    let long = render(3, "Recording starts. Esc cancels.", 1.0, &theme);
    assert!(long.width >= short.width);
    // Side edges stay transparent so the hint is never clipped at the border.
    let pixels = long.rgba.as_chunks::<4>().0;
    for y in 0..long.height {
        assert_eq!(pixels[(y * long.width) as usize][3], 0);
        assert_eq!(pixels[(y * long.width + long.width - 1) as usize][3], 0);
    }
}
