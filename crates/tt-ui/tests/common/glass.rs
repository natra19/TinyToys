//! Off-screen pictures of a popup with glass: its translucent frame composed over a mid grey
//! and over a busy pattern. A plain alpha calculation: DWM would also blur what is behind.
//! `TT_SHOTS=<folder>` writes them as PNG files.
//!
//! Included by the render tests of each popup.

use slint::platform::software_renderer::PremultipliedRgbaColor;

/// 60 % of 255: the veil of `Tokens.popup-surface`.
const VEIL: u8 = 153;

/// The colour behind a pixel of the window.
type Behind = fn(u32, u32) -> [u8; 3];

fn grey(_: u32, _: u32) -> [u8; 3] {
    [128; 3]
}

/// Diagonal bands, discs and black and white "text lines".
fn busy(x: u32, y: u32) -> [u8; 3] {
    const COLORS: [[u8; 3]; 8] = [
        [229, 48, 46],
        [245, 163, 0],
        [247, 230, 0],
        [32, 168, 74],
        [0, 148, 200],
        [43, 63, 191],
        [155, 48, 176],
        [255, 111, 168],
    ];
    let (x, y) = (x as usize, y as usize);
    if (y / 18).is_multiple_of(7) && !(x / 7).is_multiple_of(3) {
        return if (y / 126).is_multiple_of(2) {
            [0; 3]
        } else {
            [255; 3]
        };
    }
    let (from_x, from_y) = ((x % 230).abs_diff(115), (y % 190).abs_diff(95));
    if from_x * from_x + from_y * from_y < 55 * 55 {
        return COLORS[(x / 230 + 3 * (y / 190) + 4) % COLORS.len()];
    }
    COLORS[(x + y) / 90 % COLORS.len()]
}

/// Checks that the window's own background, sampled at `empty`, is the veil, and saves the
/// frame composed over both backdrops as `<name>-over-<backdrop>.png`.
pub fn check_and_save(
    name: &str,
    frame: &[PremultipliedRgbaColor],
    (width, height): (u32, u32),
    empty: (u32, u32),
) {
    let at = (empty.1 * width + empty.0) as usize;
    assert_eq!(frame[at].alpha, VEIL, "{name}: the window background");
    let Some(folder) = std::env::var_os("TT_SHOTS") else {
        return;
    };
    let folder = std::path::Path::new(&folder);
    std::fs::create_dir_all(folder).expect("the shots folder");
    let backdrops: [(&str, Behind); 2] = [("grey", grey), ("busy", busy)];
    for (backdrop, behind) in backdrops {
        let bytes: Vec<u8> = frame
            .iter()
            .zip((0..height).flat_map(|y| (0..width).map(move |x| (x, y))))
            .flat_map(|(pixel, (x, y))| {
                let rest = u16::from(255 - pixel.alpha);
                let under = behind(x, y).map(|c| ((u16::from(c) * rest + 127) / 255) as u8);
                [
                    pixel.red.saturating_add(under[0]),
                    pixel.green.saturating_add(under[1]),
                    pixel.blue.saturating_add(under[2]),
                ]
            })
            .collect();
        let path = folder.join(format!("{name}-over-{backdrop}.png"));
        let file = std::fs::File::create(path).expect("a shot file");
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("header");
        writer.write_image_data(&bytes).expect("pixels");
    }
}
