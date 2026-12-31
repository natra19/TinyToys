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
    let previews: Vec<[u32; 4]> = preview.into_iter().collect();
    save_into(Path::new(&folder), name, frame, size, &previews, rows);
}

pub(super) fn save_into(
    folder: &Path,
    name: &str,
    frame: &[PremultipliedRgbaColor],
    size: (u32, u32),
    previews: &[[u32; 4]],
    rows: &[[u32; 4]],
) {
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
                if let Some(p) = previews.iter().find_map(|&slot| page(x, y, slot)) {
                    return p;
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

/// 5x7 uppercase bitmap font for compact millisecond strip labels.
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1F, 0x02, 0x04, 0x06, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        _ => [0; 7],
    }
}

/// A synthetic miniature window picture drawn over a render tile to stand in for DWM.
#[derive(Clone, Copy)]
pub(super) struct FakePreview {
    pub(super) rect: [u32; 4],
    pub(super) opacity: u8,
    pub(super) hue: usize,
}

/// Distinct miniature page look per window hue so zooming/cross-fading previews read clearly.
fn tinted_page(x: u32, y: u32, preview: FakePreview) -> Option<([u8; 3], u8)> {
    if preview.opacity == 0 {
        return None;
    }
    let [left, top, width, height] = preview.rect;
    let (lx, ly) = (x.checked_sub(left)?, y.checked_sub(top)?);
    if lx >= width || ly >= height || width == 0 || height == 0 {
        return None;
    }
    const PALETTES: [([u8; 3], [u8; 3], [u8; 3]); 6] = [
        ([34, 98, 178], [244, 247, 252], [92, 152, 224]),
        ([42, 128, 86], [244, 250, 246], [96, 178, 134]),
        ([166, 72, 48], [252, 246, 242], [214, 122, 88]),
        ([112, 68, 168], [248, 245, 253], [164, 120, 218]),
        ([32, 124, 146], [242, 249, 251], [86, 176, 196]),
        ([168, 114, 34], [252, 248, 240], [218, 164, 80]),
    ];
    let (bar, paper, accent) = PALETTES[preview.hue % PALETTES.len()];
    let u = lx as f32 / width as f32;
    let v = ly as f32 / height as f32;
    let rgb = if lx == 0 || ly == 0 || lx + 1 == width || ly + 1 == height {
        bar.map(|c| c.saturating_sub(24))
    } else if v < 0.14 {
        bar
    } else if (0.22..0.42).contains(&v) && (0.08..0.58).contains(&u) {
        accent
    } else if (0.50..0.58).contains(&v) && (0.08..0.82).contains(&u)
        || (0.64..0.72).contains(&v) && (0.08..0.68).contains(&u)
        || (0.78..0.86).contains(&v) && (0.08..0.52).contains(&u)
    {
        [208, 214, 224]
    } else {
        paper
    };
    Some((rgb, preview.opacity))
}

fn blend_rgb(under: [u8; 3], over: [u8; 3], alpha: u8) -> [u8; 3] {
    if alpha == 255 {
        return over;
    }
    let a = u16::from(alpha);
    let inv = 255 - a;
    [
        ((u16::from(over[0]) * a + u16::from(under[0]) * inv + 127) / 255) as u8,
        ((u16::from(over[1]) * a + u16::from(under[1]) * inv + 127) / 255) as u8,
        ((u16::from(over[2]) * a + u16::from(under[2]) * inv + 127) / 255) as u8,
    ]
}

/// Saves a static frame with tinted fake DWM pictures blended at their exact live rects.
pub(super) fn save_into_with_previews(
    folder: &Path,
    name: &str,
    frame: &[PremultipliedRgbaColor],
    size: (u32, u32),
    previews: &[FakePreview],
) {
    std::fs::create_dir_all(folder).expect("the shots folder");
    let light = name.ends_with("light");
    let behind = colourful(size, light);
    let bytes: Vec<u8> = frame
        .iter()
        .zip((0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))))
        .flat_map(|(pixel, (x, y))| {
            let rest = u16::from(255 - pixel.alpha);
            let under = behind(x, y).map(|c| ((u16::from(c) * rest + 127) / 255) as u8);
            let mut rgb = [
                pixel.red.saturating_add(under[0]),
                pixel.green.saturating_add(under[1]),
                pixel.blue.saturating_add(under[2]),
            ];
            for &pv in previews {
                if let Some((over, alpha)) = tinted_page(x, y, pv) {
                    rgb = blend_rgb(rgb, over, alpha);
                }
            }
            rgb
        })
        .collect();
    write(
        &folder.join(format!("{name}-over-colour.png")),
        size,
        png::ColorType::Rgb,
        &bytes,
    );
}

/// Composites a sequence of `(label, premultiplied_frame, fake_previews)` tiles into one
/// labeled strip PNG with the fake DWM pictures drawn at their live rects and opacities.
pub(super) fn save_strip_with_previews(
    path: &Path,
    tiles: &[(String, Vec<PremultipliedRgbaColor>, Vec<FakePreview>)],
    (tw, th): (u32, u32),
    cols: u32,
    light: bool,
) {
    if tiles.is_empty() {
        return;
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("strip dir");
    }
    let cols = cols.max(1);
    let rows = (tiles.len() as u32).div_ceil(cols);
    let header_h = 22u32;
    let gap = 6u32;
    let cell_w = tw;
    let cell_h = header_h + th;
    let out_w = cols * cell_w + (cols + 1) * gap;
    let out_h = rows * cell_h + (rows + 1) * gap;
    let mut rgb = vec![14u8; (out_w * out_h * 3) as usize];
    let behind = colourful((tw, th), light);

    let put = |buf: &mut [u8], x: u32, y: u32, c: [u8; 3]| {
        if x < out_w && y < out_h {
            let at = ((y * out_w + x) * 3) as usize;
            buf[at..at + 3].copy_from_slice(&c);
        }
    };

    for (idx, (label, frame, previews)) in tiles.iter().enumerate() {
        let col = (idx as u32) % cols;
        let row = (idx as u32) / cols;
        let ox = gap + col * (cell_w + gap);
        let oy = gap + row * (cell_h + gap);

        for y in 0..header_h {
            for x in 0..tw {
                put(&mut rgb, ox + x, oy + y, [24, 28, 42]);
            }
        }
        let mut cursor_x = ox + 8;
        let base_y = oy + 4;
        for ch in label.to_ascii_uppercase().chars() {
            let bits = glyph_5x7(ch);
            for (gy, &row_bits) in bits.iter().enumerate() {
                for gx in 0..5u32 {
                    if (row_bits >> (4 - gx)) & 1 != 0 {
                        for dy in 0..2 {
                            for dx in 0..2 {
                                put(
                                    &mut rgb,
                                    cursor_x + gx * 2 + dx,
                                    base_y + gy as u32 * 2 + dy,
                                    [228, 236, 252],
                                );
                            }
                        }
                    }
                }
            }
            cursor_x += 12;
        }

        for y in 0..th {
            for x in 0..tw {
                let pixel = frame[(y * tw + x) as usize];
                let rest = u16::from(255 - pixel.alpha);
                let under = behind(x, y).map(|c| ((u16::from(c) * rest + 127) / 255) as u8);
                let mut c = [
                    pixel.red.saturating_add(under[0]),
                    pixel.green.saturating_add(under[1]),
                    pixel.blue.saturating_add(under[2]),
                ];
                for &pv in previews {
                    if let Some((over, alpha)) = tinted_page(x, y, pv) {
                        c = blend_rgb(c, over, alpha);
                    }
                }
                put(&mut rgb, ox + x, oy + header_h + y, c);
            }
        }
    }

    write(path, (out_w, out_h), png::ColorType::Rgb, &rgb);
}

/// Composites a sequence of `(label, premultiplied_frame)` tiles into one labeled strip PNG
/// over the dark colourful backdrop.
pub(super) fn save_strip(
    path: &Path,
    tiles: &[(String, Vec<PremultipliedRgbaColor>)],
    (tw, th): (u32, u32),
    cols: u32,
) {
    if tiles.is_empty() {
        return;
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("strip dir");
    }
    let cols = cols.max(1);
    let rows = (tiles.len() as u32).div_ceil(cols);
    let header_h = 22u32;
    let gap = 6u32;
    let cell_w = tw;
    let cell_h = header_h + th;
    let out_w = cols * cell_w + (cols + 1) * gap;
    let out_h = rows * cell_h + (rows + 1) * gap;
    let mut rgb = vec![14u8; (out_w * out_h * 3) as usize];
    let behind = colourful((tw, th), false);

    let put = |buf: &mut [u8], x: u32, y: u32, c: [u8; 3]| {
        if x < out_w && y < out_h {
            let at = ((y * out_w + x) * 3) as usize;
            buf[at..at + 3].copy_from_slice(&c);
        }
    };

    for (idx, (label, frame)) in tiles.iter().enumerate() {
        let col = (idx as u32) % cols;
        let row = (idx as u32) / cols;
        let ox = gap + col * (cell_w + gap);
        let oy = gap + row * (cell_h + gap);

        // Header bar background
        for y in 0..header_h {
            for x in 0..tw {
                put(&mut rgb, ox + x, oy + y, [24, 28, 42]);
            }
        }
        // Label text at 2x scale
        let mut cursor_x = ox + 8;
        let base_y = oy + 4;
        for ch in label.to_ascii_uppercase().chars() {
            let bits = glyph_5x7(ch);
            for (gy, &row_bits) in bits.iter().enumerate() {
                for gx in 0..5u32 {
                    if (row_bits >> (4 - gx)) & 1 != 0 {
                        for dy in 0..2 {
                            for dx in 0..2 {
                                put(
                                    &mut rgb,
                                    cursor_x + gx * 2 + dx,
                                    base_y + gy as u32 * 2 + dy,
                                    [228, 236, 252],
                                );
                            }
                        }
                    }
                }
            }
            cursor_x += 12;
        }

        // Frame pixels composited over the dark colourful backdrop
        for y in 0..th {
            for x in 0..tw {
                let pixel = frame[(y * tw + x) as usize];
                let rest = u16::from(255 - pixel.alpha);
                let under = behind(x, y).map(|c| ((u16::from(c) * rest + 127) / 255) as u8);
                let c = [
                    pixel.red.saturating_add(under[0]),
                    pixel.green.saturating_add(under[1]),
                    pixel.blue.saturating_add(under[2]),
                ];
                put(&mut rgb, ox + x, oy + header_h + y, c);
            }
        }
    }

    write(path, (out_w, out_h), png::ColorType::Rgb, &rgb);
}
