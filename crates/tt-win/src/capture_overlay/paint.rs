//! Composing one monitor in its back buffer: the picture, dimmed outside the clear parts,
//! and the items on top. Nothing here touches a window.

use tt_core::Rgb;
use tt_core::capture::geometry::scale_px;
use tt_core::capture::{Point, Rect};
use tt_core::color::loupe::{self, SIDE};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, CreatePen, CreateSolidBrush, DIB_RGB_COLORS, DT_END_ELLIPSIS,
    DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DrawTextW, FillRect, GdiFlush, HBRUSH, HDC,
    IntersectClipRect, PS_INSIDEFRAME, RoundRect, SelectClipRgn, SelectObject, SetBkMode,
    SetDIBitsToDevice, SetTextColor, TRANSPARENT,
};

use super::scene::{self, Item, LOUPE_CELL, LOUPE_CELLS, Monitor};
use super::theme::{Fonts, Object, Theme, colorref};
use crate::frozen::Shot;
use crate::screen_pick::sample::{self, Picture};

/// What is left of a colour under the dim of 47 % black, out of 256.
const KEPT: u32 = 136;

/// Darkens BGRA pixels; the fourth byte of the result does not matter to GDI.
pub(super) fn dim(source: &[u8], target: &mut [u8]) {
    let pixels = source.as_chunks::<4>().0.iter();
    for (from, to) in pixels.zip(target.as_chunks_mut::<4>().0) {
        let p = u32::from_le_bytes(*from);
        let red_blue = (((p & 0x00FF_00FF) * KEPT) >> 8) & 0x00FF_00FF;
        let green = (((p & 0x0000_FF00) * KEPT) >> 8) & 0x0000_FF00;
        *to = (red_blue | green).to_le_bytes();
    }
}

/// `rect` in the pixels of a monitor, clipped to it; `None` when outside.
fn local(rect: Rect, monitor: Rect) -> Option<Rect> {
    let part = rect.intersect(monitor)?;
    Some(part.translated(
        monitor.origin.x.wrapping_neg(),
        monitor.origin.y.wrapping_neg(),
    ))
}

fn win_rect(rect: Rect, monitor: Rect) -> RECT {
    // Not clipped: GDI clips, and a ring or a round box keeps its shape across monitors.
    let at = |v: i64, origin: i32| (v - i64::from(origin)).clamp(-100_000, 100_000) as i32;
    RECT {
        left: at(rect.left(), monitor.origin.x),
        top: at(rect.top(), monitor.origin.y),
        right: at(rect.right(), monitor.origin.x),
        bottom: at(rect.bottom(), monitor.origin.y),
    }
}

/// The rows of `area` (local) as byte ranges of a bitmap of `width` pixels.
fn rows(area: Rect, width: u32) -> impl Iterator<Item = std::ops::Range<usize>> {
    let (x, y) = (area.origin.x as usize, area.origin.y as usize);
    let length = area.width as usize * 4;
    let width = width as usize;
    (y..y + area.height as usize).map(move |row| {
        let start = (row * width + x) * 4;
        start..start + length
    })
}

/// Writes the picture into the back buffer: dimmed, except inside the clear items.
fn base(back: &mut Shot, bright: &Shot, monitor: Rect, area: Rect, items: &[Item]) {
    let Some(part) = local(area, monitor) else {
        return;
    };
    // SAFETY: no preconditions. GDI drawing must be done before the bits are touched.
    let _ = unsafe { GdiFlush() };
    let source = bright.bgra();
    let target = back.bgra_mut();
    for row in rows(part, monitor.width) {
        dim(&source[row.clone()], &mut target[row]);
    }
    for item in items {
        let Item::Clear(clear) = item else { continue };
        let Some(part) = clear.intersect(area).and_then(|r| local(r, monitor)) else {
            continue;
        };
        for row in rows(part, monitor.width) {
            target[row.clone()].copy_from_slice(&source[row]);
        }
    }
}

const _: () = assert!(LOUPE_CELLS <= SIDE);

struct Painter<'a> {
    dc: HDC,
    monitor: Rect,
    theme: &'a Theme,
    fonts: &'a mut Fonts,
    pictures: &'a [Picture<'a>],
}

impl Painter<'_> {
    fn fill(&self, rect: Rect, color: Rgb) {
        // SAFETY: the brush is deleted after use; `dc` belongs to the back buffer.
        unsafe {
            let brush = Object(CreateSolidBrush(colorref(color)).into());
            FillRect(self.dc, &win_rect(rect, self.monitor), HBRUSH(brush.0.0));
        }
    }

    fn rounded(&self, rect: Rect, percent: u32) {
        let area = win_rect(rect, self.monitor);
        let width = scale_px(self.theme.border_width, percent) as i32;
        let round = scale_px(12, percent) as i32;
        // SAFETY: the objects are selected out again before they are deleted.
        unsafe {
            let pen = Object(CreatePen(PS_INSIDEFRAME, width, colorref(self.theme.border)).into());
            let brush = Object(CreateSolidBrush(colorref(self.theme.surface)).into());
            let old_pen = SelectObject(self.dc, pen.0);
            let old_brush = SelectObject(self.dc, brush.0);
            let _ = RoundRect(
                self.dc,
                area.left,
                area.top,
                area.right,
                area.bottom,
                round,
                round,
            );
            SelectObject(self.dc, old_brush);
            SelectObject(self.dc, old_pen);
        }
    }

    fn text(&mut self, rect: Rect, text: &str, percent: u32, bold: bool) {
        let mut units: Vec<u16> = text.encode_utf16().collect();
        let mut area = win_rect(rect, self.monitor);
        let font = self.fonts.get(percent, bold);
        let format = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS;
        // SAFETY: the buffer is passed with its length; the font is selected out again.
        unsafe {
            let previous = SelectObject(self.dc, font.into());
            SetBkMode(self.dc, TRANSPARENT);
            SetTextColor(self.dc, colorref(self.theme.text));
            DrawTextW(self.dc, &mut units, &mut area, format);
            SelectObject(self.dc, previous);
        }
    }

    fn loupe(&mut self, rect: Rect, at: Point, size: Option<(u32, u32)>, percent: u32) {
        let s = |length| scale_px(length, percent);
        self.rounded(rect, percent);
        let side = (s(LOUPE_CELL) as usize * LOUPE_CELLS).min(rect.width as usize);
        let at_core = crate::window_style::Point { x: at.x, y: at.y };
        let look = loupe::Look {
            off_screen: self.theme.surface,
            ring: self.theme.light,
            ring_edge: self.theme.dark,
            ring_width: s(2) as usize,
        };
        let rgb = loupe::enlarge(
            &sample::around(self.pictures, at_core),
            LOUPE_CELLS,
            side,
            &look,
        );
        let left = rect.left() + (i64::from(rect.width) - side as i64) / 2;
        let top = rect.top() + i64::from(s(7));
        self.image(left, top, side, &rgb);
        let inside = |line: u32| {
            let y = top + side as i64 + i64::from(s(4)) + i64::from(line * s(16));
            Rect::from_edges(left, y, rect.right(), y + i64::from(s(16)))
        };
        self.text(
            inside(0),
            &format!("x {}, y {}", at.x, at.y),
            percent,
            false,
        );
        if let Some((width, height)) = size {
            self.text(
                inside(1),
                &format!("{width} \u{d7} {height}"),
                percent,
                true,
            );
        }
    }

    /// Draws a square RGB picture of `side` pixels.
    fn image(&self, x: i64, y: i64, side: usize, rgb: &[u8]) {
        let bgra: Vec<u8> = rgb
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| [b, g, r, 0])
            .collect();
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: side as i32,
                biHeight: -(side as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let left = (x - i64::from(self.monitor.origin.x)) as i32;
        let top = (y - i64::from(self.monitor.origin.y)) as i32;
        // SAFETY: `bgra` holds the `side` rows `info` describes.
        unsafe {
            SetDIBitsToDevice(
                self.dc,
                left,
                top,
                side as u32,
                side as u32,
                0,
                0,
                0,
                side as u32,
                bgra.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
            );
        }
    }

    fn item(&mut self, item: &Item) {
        match item {
            Item::Clear(_) => {}
            Item::Frame { outer, width, ink } => {
                for side in scene::sides(*outer, *width) {
                    if !side.is_empty() {
                        self.fill(side, self.theme.ink(*ink));
                    }
                }
            }
            Item::Handle { rect, percent } => {
                self.fill(*rect, self.theme.handle_edge);
                let edge = scale_px(self.theme.border_width, *percent);
                let inner = Rect::from_edges(
                    rect.left() + i64::from(edge),
                    rect.top() + i64::from(edge),
                    rect.right() - i64::from(edge),
                    rect.bottom() - i64::from(edge),
                );
                self.fill(inner, self.theme.handle);
            }
            Item::Chip {
                rect,
                text,
                percent,
            } => {
                self.rounded(*rect, *percent);
                let pad = i64::from(scale_px(8, *percent));
                let inside = Rect::from_edges(
                    rect.left() + pad,
                    rect.top(),
                    rect.right() - pad,
                    rect.bottom(),
                );
                self.text(inside, text, *percent, true);
            }
            Item::Loupe {
                rect,
                at,
                size,
                percent,
            } => self.loupe(*rect, *at, *size, *percent),
        }
    }
}

/// The monitors' pictures and the fonts and colours to draw with.
pub(super) struct Studio {
    pub(super) theme: Theme,
    pub(super) fonts: Fonts,
}

/// One monitor: its picture and the buffer its window shows.
pub(super) struct Canvas {
    pub(super) monitor: Monitor,
    pub(super) bright: Shot,
    pub(super) back: Shot,
}

fn touches(item: &Item, area: Rect) -> bool {
    let rect = match item {
        Item::Clear(rect)
        | Item::Handle { rect, .. }
        | Item::Chip { rect, .. }
        | Item::Loupe { rect, .. } => *rect,
        Item::Frame { outer, width, .. } => {
            return scene::sides(*outer, *width)
                .iter()
                .any(|s| s.intersect(area).is_some());
        }
    };
    rect.intersect(area).is_some()
}

/// Composes `area` of the canvas `index` again. Returns that area in the window's own
/// pixels, `None` when it is on another monitor.
pub(super) fn compose(
    canvases: &mut [Canvas],
    index: usize,
    area: Rect,
    items: &[Item],
    studio: &mut Studio,
) -> Option<Rect> {
    let monitor = canvases.get(index)?.monitor.bounds;
    let area = area.intersect(monitor)?;
    let part = local(area, monitor)?;
    // The magnifier reads every monitor while one back buffer is written, so that buffer is
    // borrowed apart from the pictures.
    let (before, rest) = canvases.split_at_mut(index);
    let (canvas, after) = rest.split_first_mut()?;
    let pictures: Vec<Picture<'_>> = before
        .iter()
        .chain(after.iter())
        .map(|c| picture(&c.bright))
        .chain([picture(&canvas.bright)])
        .collect();
    base(&mut canvas.back, &canvas.bright, monitor, area, items);
    let dc = canvas.back.dc();
    let clip = win_rect(area, monitor);
    let mut painter = Painter {
        dc,
        monitor,
        theme: &studio.theme,
        fonts: &mut studio.fonts,
        pictures: &pictures,
    };
    // SAFETY: the DC of the back buffer, restored below.
    unsafe { IntersectClipRect(dc, clip.left, clip.top, clip.right, clip.bottom) };
    for item in items.iter().filter(|i| touches(i, area)) {
        painter.item(item);
    }
    // SAFETY: as above; the flush makes the bits final.
    unsafe {
        SelectClipRgn(dc, None);
        let _ = GdiFlush();
    }
    Some(part)
}

fn picture(shot: &Shot) -> Picture<'_> {
    Picture {
        bounds: shot.bounds(),
        bgra: shot.bgra(),
    }
}
