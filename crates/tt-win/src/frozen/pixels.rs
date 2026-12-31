//! Geometry and row copies on captured pixels. No Win32 calls.

use tt_core::capture::{Picture, Point, Rect};

use crate::grab::GrabError;
use crate::window_style;

const BPP: usize = 4;

pub(crate) fn to_core(r: window_style::Rect) -> Rect {
    Rect {
        origin: Point { x: r.x, y: r.y },
        width: r.width.max(0) as u32,
        height: r.height.max(0) as u32,
    }
}

/// `None` when GDI's signed sizes cannot hold it.
pub(crate) fn to_window(r: Rect) -> Option<window_style::Rect> {
    Some(window_style::Rect {
        x: r.origin.x,
        y: r.origin.y,
        width: i32::try_from(r.width).ok()?,
        height: i32::try_from(r.height).ok()?,
    })
}

/// The common part; `None` when there is none.
pub(crate) fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let span = |a: i32, a_size: u32, b: i32, b_size: u32| {
        let start = i64::from(a.max(b));
        let end = (i64::from(a) + i64::from(a_size)).min(i64::from(b) + i64::from(b_size));
        (end > start).then(|| (a.max(b), (end - start) as u32))
    };
    let (x, width) = span(a.origin.x, a.width, b.origin.x, b.width)?;
    let (y, height) = span(a.origin.y, a.height, b.origin.y, b.height)?;
    Some(Rect {
        origin: Point { x, y },
        width,
        height,
    })
}

/// The picture of `area` from monitor bitmaps given as (bounds, rows). Copied pixels are
/// opaque (GDI leaves their fourth byte undefined), the rest is transparent.
pub(crate) fn compose(area: Rect, sources: &[(Rect, &[u8])]) -> Result<Picture, GrabError> {
    if !sources
        .iter()
        .any(|&(bounds, _)| intersect(area, bounds).is_some())
    {
        return Err(GrabError::Empty);
    }
    let size = (area.width as usize)
        .checked_mul(area.height as usize)
        .and_then(|pixels| pixels.checked_mul(BPP))
        .ok_or(GrabError::Memory)?;
    let mut out = Vec::new();
    out.try_reserve_exact(size).map_err(|_| GrabError::Memory)?;
    out.resize(size, 0);
    for &(bounds, bgra) in sources {
        let Some(part) = intersect(area, bounds) else {
            continue;
        };
        let length = part.width as usize * BPP;
        // Both differences are inside their rectangle, so they are not negative.
        let offset = |of: Rect, row: usize| {
            let x = (i64::from(part.origin.x) - i64::from(of.origin.x)) as usize;
            let y = (i64::from(part.origin.y) - i64::from(of.origin.y)) as usize + row;
            (y * of.width as usize + x) * BPP
        };
        for row in 0..part.height as usize {
            let (from, to) = (offset(bounds, row), offset(area, row));
            let Some(source) = bgra.get(from..from + length) else {
                return Err(GrabError::Empty);
            };
            let target = &mut out[to..to + length];
            target.copy_from_slice(source);
            target
                .iter_mut()
                .skip(3)
                .step_by(BPP)
                .for_each(|a| *a = 255);
        }
    }
    Picture::new(area.width, area.height, out).ok_or(GrabError::Memory)
}

/// Rows of `row` bytes out of a buffer whose rows start every `pitch` bytes; `None` when
/// `padded` is too short.
pub(crate) fn unpad(padded: &[u8], pitch: usize, row: usize, rows: usize) -> Option<Vec<u8>> {
    if row > pitch {
        return None;
    }
    let mut out = Vec::new();
    out.try_reserve_exact(row.checked_mul(rows)?).ok()?;
    for index in 0..rows {
        let start = index.checked_mul(pitch)?;
        out.extend_from_slice(padded.get(start..start.checked_add(row)?)?);
    }
    Some(out)
}

/// Premultiplied alpha, as Windows.Graphics.Capture gives it, to straight alpha.
pub(crate) fn unpremultiply(bgra: &mut [u8]) {
    for pixel in bgra.as_chunks_mut::<BPP>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha == 0 {
            pixel[..3].fill(0);
        } else if alpha < 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
}
