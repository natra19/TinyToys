//! The visible part of the picture, made from tiles of the zoomed picture.
//!
//! Only tiles on screen are made and at most [`CACHE_BYTES`] are kept, so a long picture costs
//! its own pixels and a few screens more, whatever the zoom.

use std::collections::HashMap;

use tt_core::capture::picture::BYTES_PER_PIXEL;
use tt_core::capture::{Picture, Rect};

use super::view::View;
use crate::output::resample::{Window, resample};
use crate::render::{RenderError, Scene, TextCache, render};

/// Side of a tile in screen pixels.
const TILE: u32 = 256;
/// Kept tiles; those on screen are kept whatever it takes.
const CACHE_BYTES: usize = 48 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct Tiles {
    /// The zooms and scaled size the kept tiles were made for.
    made_for: ((u64, u64), (u32, u32)),
    tiles: HashMap<(u32, u32), Vec<u8>>,
    bytes: usize,
}

impl Tiles {
    /// Forgets every tile: the crop changed.
    pub(crate) fn clear(&mut self) {
        self.tiles.clear();
        self.bytes = 0;
    }

    /// Draws again what `dirty` (picture pixels) touches in the kept tiles, and nothing else.
    /// Returns the screen pixels drawn.
    pub(crate) fn update(
        &mut self,
        scene: Scene<'_>,
        dirty: &[Rect],
        text: &mut TextCache,
    ) -> Result<u64, RenderError> {
        let mut drawn = 0;
        let (x, y) = self.made_for.0;
        let zooms = (f64::from_bits(x), f64::from_bits(y));
        let scaled = self.made_for.1;
        for window in dirty
            .iter()
            .filter_map(|&r| zoomed(r, scene.document.crop(), zooms, scaled))
        {
            for (&(tx, ty), tile) in &mut self.tiles {
                let own = Window {
                    zoom: zooms.0,
                    zoom_y: zooms.1,
                    x: tx * TILE,
                    y: ty * TILE,
                    width: TILE.min(scaled.0 - tx * TILE),
                    height: TILE.min(scaled.1 - ty * TILE),
                };
                if let Some(piece) = overlap(own, window) {
                    let pixels = part(scene, piece, text)?;
                    paste(tile, own, &pixels, piece);
                    drawn += u64::from(piece.width) * u64::from(piece.height);
                }
            }
        }
        Ok(drawn)
    }

    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    /// The pixels `view` shows, [`View::seen`] in size, BGRA.
    pub(crate) fn paint(
        &mut self,
        scene: Scene<'_>,
        view: &View,
        text: &mut TextCache,
    ) -> Result<Vec<u8>, RenderError> {
        let scaled = view.scaled();
        let zooms = view.zooms();
        let key = ((zooms.0.to_bits(), zooms.1.to_bits()), scaled);
        if self.made_for != key {
            self.clear();
            self.made_for = key;
        }
        let seen = view.seen();
        let (left, top) = view.scroll;
        let stride = seen.0 as usize * BYTES_PER_PIXEL;
        let mut out = vec![0; stride * seen.1 as usize];
        let columns = left / TILE..=(left + seen.0 - 1) / TILE;
        let rows = top / TILE..=(top + seen.1 - 1) / TILE;
        if self.bytes > CACHE_BYTES {
            self.tiles
                .retain(|&(x, y), _| columns.contains(&x) && rows.contains(&y));
            self.bytes = self.tiles.values().map(Vec::len).sum();
        }
        for ty in rows {
            for tx in columns.clone() {
                let window = Window {
                    zoom: zooms.0,
                    zoom_y: zooms.1,
                    x: tx * TILE,
                    y: ty * TILE,
                    width: TILE.min(scaled.0 - tx * TILE),
                    height: TILE.min(scaled.1 - ty * TILE),
                };
                let tile = match self.tiles.entry((tx, ty)) {
                    std::collections::hash_map::Entry::Occupied(kept) => kept.into_mut(),
                    std::collections::hash_map::Entry::Vacant(free) => {
                        let pixels = part(scene, window, text)?;
                        self.bytes += pixels.len();
                        free.insert(pixels)
                    }
                };
                // the part of the tile that is on screen
                let from_x = left.max(window.x);
                let to_x = (left + seen.0).min(window.x + window.width);
                let from_y = top.max(window.y);
                let to_y = (top + seen.1).min(window.y + window.height);
                let length = (to_x.saturating_sub(from_x)) as usize * BYTES_PER_PIXEL;
                for y in from_y..to_y {
                    let from = ((y - window.y) * window.width + (from_x - window.x)) as usize
                        * BYTES_PER_PIXEL;
                    let to =
                        (y - top) as usize * stride + (from_x - left) as usize * BYTES_PER_PIXEL;
                    out[to..to + length].copy_from_slice(&tile[from..from + length]);
                }
            }
        }
        Ok(out)
    }
}

/// The area of the zoomed picture that shows `rect`, with a pixel to spare for the resampling.
pub(crate) fn zoomed(
    rect: Rect,
    crop: Rect,
    zooms: (f64, f64),
    scaled: (u32, u32),
) -> Option<Window> {
    let rect = rect.intersect(crop)?;
    let span = |from: i64, to: i64, zoom: f64, most: u32| {
        let low = ((from as f64 * zoom).floor() as i64 - 1).clamp(0, i64::from(most));
        let high = ((to as f64 * zoom).ceil() as i64 + 1).clamp(0, i64::from(most));
        (low as u32, (high - low) as u32)
    };
    let (x, width) = span(
        rect.left() - crop.left(),
        rect.right() - crop.left(),
        zooms.0,
        scaled.0,
    );
    let (y, height) = span(
        rect.top() - crop.top(),
        rect.bottom() - crop.top(),
        zooms.1,
        scaled.1,
    );
    (width > 0 && height > 0).then_some(Window {
        zoom: zooms.0,
        zoom_y: zooms.1,
        x,
        y,
        width,
        height,
    })
}

/// The common part of two areas at the same zoom.
fn overlap(a: Window, b: Window) -> Option<Window> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let right = (a.x + a.width).min(b.x + b.width);
    let bottom = (a.y + a.height).min(b.y + b.height);
    (right > x && bottom > y).then(|| Window {
        zoom: a.zoom,
        zoom_y: a.zoom_y,
        x,
        y,
        width: right - x,
        height: bottom - y,
    })
}

/// Copies the pixels of `piece` into the buffer that holds `whole`, which contains it.
pub(crate) fn paste(buffer: &mut [u8], whole: Window, pixels: &[u8], piece: Window) {
    let row = piece.width as usize * BYTES_PER_PIXEL;
    for line in 0..piece.height {
        let to = ((piece.y - whole.y + line) * whole.width + (piece.x - whole.x)) as usize
            * BYTES_PER_PIXEL;
        let from = line as usize * row;
        buffer[to..to + row].copy_from_slice(&pixels[from..from + row]);
    }
}

/// One area of the zoomed, cropped, flattened picture.
pub(crate) fn part(
    scene: Scene<'_>,
    window: Window,
    text: &mut TextCache,
) -> Result<Vec<u8>, RenderError> {
    let crop = scene.document.crop();
    let whole = scene.document.picture();
    if scene.document.annotations().is_empty() && scene.draft.is_none() && crop == whole {
        return Ok(resample(scene.base, (0, 0), window));
    }
    let (columns, rows) = (window.columns(), window.rows());
    let needed = Rect::from_edges(
        crop.left() + columns.0,
        crop.top() + rows.0,
        crop.left() + columns.1,
        crop.top() + rows.1,
    )
    .intersect(crop)
    .ok_or(RenderError::Empty)?;
    let flat: Picture = render(scene, needed, text)?;
    let origin = (needed.left() - crop.left(), needed.top() - crop.top());
    Ok(resample(&flat, origin, window))
}

#[cfg(test)]
mod tests;
