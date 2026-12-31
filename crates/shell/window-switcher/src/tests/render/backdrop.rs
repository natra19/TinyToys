//! Writes a rendered frame as PNG files: as it is (for measuring), and composed over each
//! backdrop with a made-up page where Windows would draw the preview.

use std::path::Path;

use slint::platform::software_renderer::PremultipliedRgbaColor;

/// A colour behind a pixel of the window.
type Behind = Box<dyn Fn(u32, u32) -> [u8; 3]>;

/// Soft blobs of colour on a dark ground, as a blurred wallpaper shows them, under the tint
/// Windows lays over it.
fn colourful((width, height): (u32, u32), light: bool) -> Behind {
    // the design's stand-in for that tint: colour and opacity
    let (tint, strength) = if light {
        ([246.0, 249.0, 255.0], 0.56)
    } else {
        ([11.0, 17.0, 34.0], 0.56)
    };
    const BLOBS: [(f32, f32, f32, [f32; 3]); 6] = [
        (0.15, 0.30, 0.22, [190.0, 60.0, 10.0]),
        (0.45, 0.75, 0.25, [170.0, 10.0, 30.0]),
        (0.85, 0.40, 0.30, [215.0, 70.0, 190.0]),
        (0.70, 0.05, 0.20, [240.0, 150.0, 60.0]),
        (0.05, 0.95, 0.25, [60.0, 40.0, 150.0]),
        (0.95, 0.90, 0.20, [240.0, 60.0, 40.0]),
    ];
    Box::new(move |x, y| {
        let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
        let mut color = [28.0, 28.0, 44.0];
        for (at_x, at_y, size, blob) in BLOBS {
            let away = (u - at_x).powi(2) + (v - at_y).powi(2);
            let weight = (-away / (size * size * 0.6)).exp();
            for (c, b) in color.iter_mut().zip(blob) {
                *c += (b - *c) * weight;
            }
        }
        for (c, t) in color.iter_mut().zip(tint) {
            *c += (t - *c) * strength;
        }
        color.map(|c| c.round() as u8)
    })
}

/// A capture of the real Acrylic, stretched over the window.
fn capture(path: &Path, (width, height): (u32, u32)) -> Option<Behind> {
    let mut decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).ok()?));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    let (w, h) = (info.width, info.height);
    let channels = info.color_type.samples();
    Some(Box::new(move |x, y| {
        // the edges of a capture hold the window's frame, its top the spike's own controls
        let inner = |at: u32, of: u32, from: u32, size: u32| from + at * (size - from - 8) / of;
        let at = (inner(y, height, 56, h) * w + inner(x, width, 8, w)) as usize * channels;
        [pixels[at], pixels[at + 1], pixels[at + 2]]
    }))
}

/// A web page's blocks, so that the slot reads as a window.
fn page(x: u32, y: u32, [left, top, width, height]: [u32; 4]) -> Option<[u8; 3]> {
    let (x, y) = (x.checked_sub(left)?, y.checked_sub(top)?);
    if x >= width || y >= height {
        return None;
    }
    let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
    Some(if v < 0.06 {
        [220, 226, 237]
    } else if v < 0.2 || v > 0.88 {
        [249, 246, 239]
    } else if (0.62..0.7).contains(&v) && (0.06..0.5).contains(&u) {
        [240, 240, 240]
    } else {
        let shade = |from: f32, to: f32| (from + (to - from) * (v - 0.2) / 0.68).round() as u8;
        [shade(160.0, 40.0), shade(170.0, 80.0), shade(185.0, 90.0)]
    })
}

fn write(path: &Path, (width, height): (u32, u32), color: png::ColorType, bytes: &[u8]) {
    let file = std::fs::File::create(path).expect("a shot file");
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("header");
    writer.write_image_data(bytes).expect("pixels");
}

/// Does nothing without `TT_SHOTS`.
pub(super) fn save(
    name: &str,
    frame: &[PremultipliedRgbaColor],
    size: (u32, u32),
    preview: Option<[u32; 4]>,
    rows: &[[u32; 4]],
) {
    let Some(folder) = std::env::var_os("TT_SHOTS") else {
        return;
    };
    let folder = Path::new(&folder);
    std::fs::create_dir_all(folder.join("raw")).expect("the shots folder");
    let raw: Vec<u8> = frame
        .iter()
        .flat_map(|p| [p.red, p.green, p.blue, p.alpha])
        .collect();
    write(
        &folder.join("raw").join(format!("{name}.png")),
        size,
        png::ColorType::Rgba,
        &raw,
    );
    let boxes: String = rows
        .iter()
        .map(|[x, y, w, h]| format!("{x} {y} {w} {h}\n"))
        .collect();
    std::fs::write(folder.join("raw").join(format!("{name}.txt")), boxes).expect("the rows");

    let theme = if name.ends_with("light") {
        "light"
    } else {
        "dark"
    };
    let mut backdrops: Vec<(String, Behind)> =
        vec![("colour".into(), colourful(size, theme == "light"))];
    if let Some(captures) = std::env::var_os("TT_BACKDROPS") {
        for ground in ["white", "black", "busy"] {
            let file = format!("bg-acrylic-{theme}-{ground}.png");
            let behind = capture(&Path::new(&captures).join(file), size).expect("a capture");
            backdrops.push((ground.into(), behind));
        }
    }
    for (backdrop, behind) in backdrops {
        let bytes: Vec<u8> = frame
            .iter()
            .zip((0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))))
            .flat_map(|(pixel, (x, y))| {
                if let Some(page) = preview.and_then(|slot| page(x, y, slot)) {
                    return page;
                }
                let rest = u16::from(255 - pixel.alpha);
                let under = behind(x, y).map(|c| ((u16::from(c) * rest + 127) / 255) as u8);
                [
                    pixel.red.saturating_add(under[0]),
                    pixel.green.saturating_add(under[1]),
                    pixel.blue.saturating_add(under[2]),
                ]
            })
            .collect();
        write(
            &folder.join(format!("{name}-over-{backdrop}.png")),
            size,
            png::ColorType::Rgb,
            &bytes,
        );
    }
}
