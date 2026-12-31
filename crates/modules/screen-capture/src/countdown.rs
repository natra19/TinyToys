//! Transparent, frameless countdown display shared by capture delay and screen recording.
//!
//! Renders only the large digit (and optional small cancel hint beneath it) directly into a
//! premultiplied RGBA image with a crisp dark outline and soft shadow so it reads cleanly over
//! white, black, and busy backgrounds without any panel, box, border, or alpha halo.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use tt_core::Appearance;
use tt_core::capture::document::{TextMask, TextRaster};
use tt_win::hotkeys::{Hotkey, HotkeyError};
use tt_win::input::Modifiers;
use tt_win::system_window::{SystemEvent, SystemWindow};
use tt_win::text_raster::GdiText;

use crate::ui::CountdownWindow;

#[cfg(test)]
mod tests;

/// Logical font heights at 100 % scale (GDI renders both in Segoe UI Semibold).
const DIGIT_PX: f32 = 96.0;
const HINT_PX: f32 = 16.0;
/// Minimum logical width so digits `10`..`1` stay centred and never jump sideways.
const MIN_WIDTH: f32 = 264.0;
/// Logical padding around the glyphs (leaves room for outline and soft drop shadow).
const SIDE_PAD: f32 = 22.0;
const TOP_PAD: f32 = 12.0;
const GAP: f32 = 6.0;
const BOTTOM_PAD: f32 = 18.0;

const DIGIT_OUTLINE: f32 = 2.6;
const HINT_OUTLINE: f32 = 2.1;
const DIGIT_SHADOW_DROP: f32 = 3.0;
const DIGIT_SHADOW_SIGMA: f32 = 4.0;
const HINT_SHADOW_DROP: f32 = 1.5;
const HINT_SHADOW_SIGMA: f32 = 2.4;

const ESCAPE_ID: i32 = 1;
const VK_ESCAPE: u16 = 0x1B;
const ESCAPE_WINDOW: &str = "TinyToys_DelayEscape";

/// Rendered premultiplied RGBA bitmap of the countdown.
pub(crate) struct Rendered {
    pub width: u32,
    pub height: u32,
    /// Premultiplied RGBA bytes (`width * height * 4`), guaranteed `r, g, b <= a`.
    pub rgba: Vec<u8>,
}

impl Rendered {
    pub(crate) fn image(&self) -> Image {
        let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(self.width, self.height);
        buffer.make_mut_bytes().copy_from_slice(&self.rgba);
        Image::from_rgba8_premultiplied(buffer)
    }
}

/// Paints `seconds` and `hint` into `window` and updates its logical size to match 1:1 at `dpi`.
pub(crate) fn paint(
    window: &CountdownWindow,
    seconds: u32,
    hint: &str,
    dpi: u32,
    theme: &Appearance,
) {
    let scale = (dpi as f32 / 96.0).max(0.5);
    let rendered = render(seconds, hint, scale, theme);
    window.set_seconds(seconds as i32);
    window.set_hint(hint.into());
    window.set_wanted_width(rendered.width as f32 / scale);
    window.set_wanted_height(rendered.height as f32 / scale);
    window.set_picture(rendered.image());
}

/// Renders the countdown into a premultiplied RGBA bitmap at `scale` (1.0 = 96 DPI).
pub(crate) fn render(seconds: u32, hint: &str, scale: f32, theme: &Appearance) -> Rendered {
    let mut raster = GdiText;
    let digit_px = (DIGIT_PX * scale).round().max(1.0) as u32;
    let hint_px = (HINT_PX * scale).round().max(1.0) as u32;
    let digit = raster
        .rasterise(&seconds.to_string(), digit_px)
        .unwrap_or_default();
    let hint_mask = (!hint.is_empty())
        .then(|| raster.rasterise(hint, hint_px))
        .flatten();

    let side = (SIDE_PAD * scale).round() as u32;
    let top = (TOP_PAD * scale).round() as u32;
    let gap = (GAP * scale).round() as u32;
    let bottom = (BOTTOM_PAD * scale).round() as u32;

    let min_w = (MIN_WIDTH * scale).round() as u32;
    let content_w = digit
        .width()
        .max(hint_mask.as_ref().map_or(0, TextMask::width))
        .saturating_add(2 * side);
    let width = min_w.max(content_w).max(1);

    let hint_h = hint_mask
        .as_ref()
        .map_or(0, |m| if m.height() > 0 { gap + m.height() } else { 0 });
    let height = top
        .saturating_add(digit.height())
        .saturating_add(hint_h)
        .saturating_add(bottom)
        .max(1);

    let mut canvas = vec![[0.0f32; 4]; (width as usize) * (height as usize)];

    let digit_x = (width.saturating_sub(digit.width())) / 2;
    stamp_text(
        &mut canvas,
        (width as usize, height as usize),
        &digit,
        (digit_x as usize, top as usize),
        StampStyle {
            outline_radius: DIGIT_OUTLINE * scale,
            outline_alpha: 0.96,
            shadow_drop: DIGIT_SHADOW_DROP * scale,
            shadow_sigma: DIGIT_SHADOW_SIGMA * scale,
            shadow_strength: 0.58,
        },
        theme,
    );

    if let Some(hint_mask) = hint_mask
        && hint_mask.height() > 0
    {
        let hint_x = (width.saturating_sub(hint_mask.width())) / 2;
        let hint_y = top.saturating_add(digit.height()).saturating_add(gap);
        stamp_text(
            &mut canvas,
            (width as usize, height as usize),
            &hint_mask,
            (hint_x as usize, hint_y as usize),
            StampStyle {
                outline_radius: HINT_OUTLINE * scale,
                outline_alpha: 0.98,
                shadow_drop: HINT_SHADOW_DROP * scale,
                shadow_sigma: HINT_SHADOW_SIGMA * scale,
                shadow_strength: 0.78,
            },
            theme,
        );
    }

    let mut rgba = Vec::with_capacity(canvas.len() * 4);
    for px in canvas {
        let a = (px[3] * 255.0).round().clamp(0.0, 255.0) as u8;
        let ch = |v: f32| (v * 255.0).round().clamp(0.0, f32::from(a)) as u8;
        rgba.extend([ch(px[0]), ch(px[1]), ch(px[2]), a]);
    }
    Rendered {
        width,
        height,
        rgba,
    }
}

struct StampStyle {
    outline_radius: f32,
    outline_alpha: f32,
    shadow_drop: f32,
    shadow_sigma: f32,
    shadow_strength: f32,
}

fn stamp_text(
    canvas: &mut [[f32; 4]],
    (w, h): (usize, usize),
    mask: &TextMask,
    (ox, oy): (usize, usize),
    style: StampStyle,
    theme: &Appearance,
) {
    if mask.width() == 0 || mask.height() == 0 {
        return;
    }
    let mut fg = vec![0.0f32; w * h];
    let mw = mask.width() as usize;
    let mh = mask.height() as usize;
    let coverage = mask.coverage();
    for y in 0..mh {
        let dy = oy + y;
        if dy >= h {
            break;
        }
        for x in 0..mw {
            let dx = ox + x;
            if dx >= w {
                break;
            }
            fg[dy * w + dx] = f32::from(coverage[y * mw + x]) / 255.0;
        }
    }

    let outline = dilate(&fg, w, h, style.outline_radius);
    let (fill_rgb, outline_rgb, outline_alpha, draw_shadow) = match theme.high_contrast {
        Some(hc) => (
            [hc.text.0, hc.text.1, hc.text.2],
            [hc.background.0, hc.background.1, hc.background.2],
            1.0,
            false,
        ),
        None => ([255, 255, 255], [10, 12, 16], style.outline_alpha, true),
    };

    if draw_shadow {
        let drop_y = style.shadow_drop.round() as usize;
        let mut shifted = vec![0.0f32; w * h];
        for y in 0..h.saturating_sub(drop_y) {
            let src_row = y * w;
            let dst_row = (y + drop_y) * w;
            shifted[dst_row..dst_row + w].copy_from_slice(&outline[src_row..src_row + w]);
        }
        blur(&mut shifted, w, h, style.shadow_sigma);
        for (dst, &s) in canvas.iter_mut().zip(&shifted) {
            over(dst, [0, 0, 0], s * style.shadow_strength);
        }
    }

    for (dst, (&out, &fill)) in canvas.iter_mut().zip(outline.iter().zip(&fg)) {
        over(dst, outline_rgb, out * outline_alpha);
        over(dst, fill_rgb, fill);
    }
}

/// Circular anti-aliased dilation for a smooth outline around glyphs.
fn dilate(src: &[f32], w: usize, h: usize, radius: f32) -> Vec<f32> {
    let r_ceil = radius.ceil() as isize;
    let mut offsets = Vec::new();
    for dy in -r_ceil..=r_ceil {
        for dx in -r_ceil..=r_ceil {
            let dist = ((dx * dx + dy * dy) as f32).sqrt();
            if dist <= radius + 0.5 {
                let weight = (radius + 0.5 - dist).clamp(0.0, 1.0);
                offsets.push((dx, dy, weight));
            }
        }
    }
    let mut out = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let v = src[y * w + x];
            if v <= 0.0 {
                continue;
            }
            for &(dx, dy, weight) in &offsets {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx >= 0 && nx < w as isize && ny >= 0 && ny < h as isize {
                    let idx = ny as usize * w + nx as usize;
                    let candidate = v * weight;
                    if candidate > out[idx] {
                        out[idx] = candidate;
                    }
                }
            }
        }
    }
    out
}

/// Separable Gaussian blur over a single-channel mask.
fn blur(values: &mut Vec<f32>, width: usize, height: usize, sigma: f32) {
    if sigma <= 0.1 || width == 0 || height == 0 {
        return;
    }
    let radius = (sigma * 3.0).ceil() as usize;
    let weights: Vec<f32> = (0..=2 * radius)
        .map(|i| {
            let d = i as f32 - radius as f32;
            (-d * d / (2.0 * sigma * sigma)).exp()
        })
        .collect();
    let total: f32 = weights.iter().sum();
    for across in [true, false] {
        let from = std::mem::take(values);
        *values = (0..width * height)
            .map(|at| {
                let (x, y) = (at % width, at / width);
                let (here, end, step) = if across {
                    (x, width, 1)
                } else {
                    (y, height, width)
                };
                let sum: f32 = weights
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &weight)| {
                        let there = (here + i).checked_sub(radius).filter(|&n| n < end)?;
                        Some(weight * from[at - here * step + there * step])
                    })
                    .sum();
                sum / total
            })
            .collect();
    }
}

/// Porter-Duff `src OVER dst` in premultiplied float RGBA.
fn over(dst: &mut [f32; 4], rgb: [u8; 3], alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let inv = 1.0 - a;
    let sr = (f32::from(rgb[0]) / 255.0) * a;
    let sg = (f32::from(rgb[1]) / 255.0) * a;
    let sb = (f32::from(rgb[2]) / 255.0) * a;
    dst[0] = sr + dst[0] * inv;
    dst[1] = sg + dst[1] * inv;
    dst[2] = sb + dst[2] * inv;
    dst[3] = a + dst[3] * inv;
}

/// Holds a temporary `Esc` global hotkey while a delay countdown is up, releasing it on drop.
pub(crate) struct EscapeKey {
    _hotkey: Hotkey,
    _window: SystemWindow,
}

impl EscapeKey {
    pub(crate) fn hold(on_escape: impl Fn() + Send + 'static) -> Option<Self> {
        let window = match SystemWindow::new(ESCAPE_WINDOW, move |event| {
            if event == SystemEvent::Hotkey(ESCAPE_ID) {
                on_escape();
            }
        }) {
            Ok(window) => window,
            Err(error) => {
                tracing::warn!(%error, "no window for countdown Esc");
                return None;
            }
        };
        match window.register_hotkey(ESCAPE_ID, Modifiers::default(), VK_ESCAPE) {
            Ok(hotkey) => Some(Self {
                _hotkey: hotkey,
                _window: window,
            }),
            Err(HotkeyError::Taken) => None,
            Err(error) => {
                tracing::warn!(%error, "countdown Esc was not registered");
                None
            }
        }
    }
}
