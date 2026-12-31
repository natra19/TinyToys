//! Rendering of the editor document to pixels: the view, the export and its bands.
//!
//! A region is always drawn from the base picture upwards, and every pixel comes out the same
//! whichever region asked for it. A hidden area is painted over: a solid colour, or a mosaic that
//! takes nothing from the base picture but one mean colour of the whole area.

mod draw;
mod filters;
use std::sync::Arc;
mod hide;
mod pixels;
mod scale;
mod text;
mod view;

use tt_core::capture::document::{Annotation, Document, HideStyle, Shape};
use tt_core::capture::picture::BYTES_PER_PIXEL;
use tt_core::capture::{Picture, Point, Rect};

pub(crate) use text::TextCache;
pub(crate) use view::{Tracker, View};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum RenderError {
    #[error("not enough memory for this picture")]
    Memory,
    #[error("the text could not be drawn")]
    Text,
    #[error("the area is not on the picture")]
    Empty,
    #[error("the picture is not the one the document was made for")]
    Base,
}

/// What to draw.
#[derive(Clone, Copy)]
pub(crate) struct Scene<'a> {
    pub base: &'a Picture,
    pub document: &'a Document,
    /// A shape being drawn or dragged, from [`Document::draft`]: it takes the place of the
    /// annotation with its id, or lies on top.
    pub draft: Option<&'a Annotation>,
}

/// One annotation of a scene, ready to draw.
#[derive(Clone, PartialEq)]
struct Item {
    annotation: Annotation,
    /// The figure of a number shape, else 0.
    number: u32,
    /// The pixels of the picture it can change.
    bounds: Rect,
    /// The mean colour of a pixelated area; `None` for one that is all transparent.
    mean: Option<[u8; 3]>,
    median: u8,
    excluded: Vec<Rect>,
    blur: Option<Arc<Vec<u8>>>,
}

impl Scene<'_> {
    fn items(&self, text: &mut TextCache, drawn: &[Item]) -> Result<Vec<Item>, RenderError> {
        let whole = self.document.picture();
        if (whole.width, whole.height) != (self.base.width(), self.base.height()) {
            return Err(RenderError::Base);
        }
        let stored = self.document.annotations();
        let replaces = |a: &Annotation| self.draft.filter(|d| d.id == a.id);
        let added = self.draft.filter(|d| stored.iter().all(|a| a.id != d.id));
        let active: Vec<_> = stored
            .iter()
            .map(|a| replaces(a).unwrap_or(a))
            .chain(added)
            .collect();
        let hidden: Vec<_> = active
            .iter()
            .filter_map(|a| match a.shape {
                Shape::Hide { area, .. } => Some((a.id, area)),
                _ => None,
            })
            .collect();
        active
            .into_iter()
            .map(|a| self.item(a, text, drawn, &hidden))
            .collect()
    }

    /// `drawn` are items of the same base picture, whose mean colours can be taken over.
    fn item(
        &self,
        annotation: &Annotation,
        text: &mut TextCache,
        drawn: &[Item],
        hidden: &[(tt_core::capture::document::ShapeId, Rect)],
    ) -> Result<Item, RenderError> {
        let mut failed = false;
        let bounds = annotation.bounds(self.document.scale(), &mut |content, px| {
            text.extent(content, px).unwrap_or_else(|| {
                failed = true;
                (0, 0)
            })
        });
        if failed {
            return Err(RenderError::Text);
        }
        let number = match annotation.shape {
            Shape::Number { .. } => self.document.number_of(annotation.id),
            _ => 0,
        };
        let bounds = bounds
            .intersect(self.document.picture())
            .unwrap_or_default();
        let excluded: Vec<_> = hidden
            .iter()
            .filter(|(id, _)| *id != annotation.id)
            .filter_map(|(_, r)| r.intersect(bounds))
            .collect();
        let cached = drawn.iter().find(|d| {
            d.annotation.shape == annotation.shape && d.bounds == bounds && d.excluded == excluded
        });
        let median = if matches!(annotation.shape, Shape::Hide { .. } | Shape::Number { .. }) {
            0
        } else {
            cached.map_or_else(
                || filters::median(self.base, bounds, &excluded),
                |d| d.median,
            )
        };
        let blur = if let Shape::Hide {
            style: HideStyle::Blur { sigma },
            ..
        } = annotation.shape
        {
            if self.draft.is_some_and(|a| a.id == annotation.id) {
                None
            } else {
                let sigma =
                    tt_core::capture::geometry::scale_px(sigma.clamp(8, 28), self.document.scale());
                Some(text.blur(self.base, bounds, &excluded, sigma)?)
            }
        } else {
            None
        };
        let mean = match annotation.shape {
            Shape::Hide {
                style: HideStyle::Pixelate { .. },
                ..
            } => cached.map_or_else(
                // With every pixel under another hide there is nothing to take a mean of:
                // the cells stay opaque.
                || {
                    hide::mean(self.base, bounds, &excluded)
                        .or_else(|| (!excluded.is_empty()).then_some([24, 20, 17]))
                },
                |d| d.mean,
            ),
            _ => None,
        };
        Ok(Item {
            annotation: annotation.clone(),
            number,
            bounds,
            mean,
            median,
            excluded,
            blur,
        })
    }
}

/// The pixels of `area` (picture coordinates, cut to the picture) with everything drawn.
pub(crate) fn render(
    scene: Scene<'_>,
    area: Rect,
    text: &mut TextCache,
) -> Result<Picture, RenderError> {
    let items = scene.items(text, &[])?;
    region(scene, &items, area, text)
}

/// What Copy, Save, drag, pin, OCR and QR get: the cropped picture, flattened, then resized.
pub(crate) fn export(
    base: &Picture,
    document: &Document,
    text: &mut TextCache,
) -> Result<Picture, RenderError> {
    let scene = Scene {
        base,
        document,
        draft: None,
    };
    if !document.is_resized() {
        return render(scene, document.crop(), text);
    }
    let (width, height) = document.output_size();
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(width as usize * height as usize * BYTES_PER_PIXEL)
        .map_err(|_| RenderError::Memory)?;
    export_bands(base, document, text, RESIZE_ROWS, |band| {
        bytes.extend_from_slice(band.bgra());
    })?;
    Picture::new(width, height, bytes).ok_or(RenderError::Memory)
}

/// Rows flattened at a time on the way to a resized picture.
const RESIZE_ROWS: u32 = 256;

/// The export in bands of at most `rows` rows, top first, so that a long picture is never
/// flattened in one piece.
pub(crate) fn export_bands(
    base: &Picture,
    document: &Document,
    text: &mut TextCache,
    rows: u32,
    mut each: impl FnMut(Picture),
) -> Result<(), RenderError> {
    let scene = Scene {
        base,
        document,
        draft: None,
    };
    let items = scene.items(text, &[])?;
    let area = document.crop();
    let rows = rows.max(1);
    let (width, height) = document.output_size();
    let mut resized = match document.is_resized() {
        true => Some(Bands::new(
            (area.width, area.height),
            (width, height),
            rows,
        )?),
        false => None,
    };
    for i in 0..area.height.div_ceil(rows) {
        let top = area.top() + i64::from(i) * i64::from(rows);
        let bottom = area.bottom().min(top + i64::from(rows));
        let band = Rect::from_edges(area.left(), top, area.right(), bottom);
        let flat = region(scene, &items, band, text)?;
        match &mut resized {
            Some(bands) => bands.take(&flat, &mut each)?,
            None => each(flat),
        }
    }
    Ok(())
}

/// The resized rows gathered into bands of the same height again.
struct Bands {
    resizer: scale::Resizer,
    width: u32,
    rows: u32,
    /// Rows of the output still to come.
    left: u32,
    held: Vec<u8>,
}

impl Bands {
    fn new(from: (u32, u32), to: (u32, u32), rows: u32) -> Result<Self, RenderError> {
        Ok(Self {
            resizer: scale::Resizer::new(from, to)?,
            width: to.0,
            rows,
            left: to.1,
            held: Vec::new(),
        })
    }

    fn take(&mut self, flat: &Picture, each: &mut impl FnMut(Picture)) -> Result<(), RenderError> {
        let Self {
            resizer,
            width,
            rows,
            left,
            held,
        } = self;
        let mut lost = false;
        for row in flat
            .bgra()
            .chunks_exact(flat.width() as usize * BYTES_PER_PIXEL)
        {
            resizer.push(row, &mut |out| {
                held.extend_from_slice(out);
                let lines = (*rows).min(*left);
                if held.len() == *width as usize * lines as usize * BYTES_PER_PIXEL {
                    *left -= lines;
                    match Picture::new(*width, lines, std::mem::take(held)) {
                        Some(band) => each(band),
                        None => lost = true,
                    }
                }
            });
        }
        if lost {
            Err(RenderError::Memory)
        } else {
            Ok(())
        }
    }
}

fn region(
    scene: Scene<'_>,
    items: &[Item],
    area: Rect,
    text: &mut TextCache,
) -> Result<Picture, RenderError> {
    let area = area
        .intersect(scene.document.picture())
        .ok_or(RenderError::Empty)?;
    let mut bytes = copy_of(scene.base, area)?;
    let mut original = pixels::premultiply(&mut bytes)?;
    if let Some(original) = &mut original {
        forget_hidden(original, items, area);
    }
    let mut canvas = draw::Canvas::new(&mut bytes, area, scene.document.scale());
    // Solid is always the last paint, independent of object order.
    let solid = |i: &&Item| {
        matches!(
            i.annotation.shape,
            Shape::Hide {
                style: HideStyle::Solid,
                ..
            }
        )
    };
    for item in items
        .iter()
        .filter(|i| !solid(i))
        .chain(items.iter().filter(solid))
    {
        if item.bounds.intersect(area).is_some() {
            canvas.draw(item, text)?;
        }
    }
    if let Some(original) = original {
        pixels::unpremultiply(&mut bytes, &original);
    }
    Picture::new(area.width, area.height, bytes).ok_or(RenderError::Memory)
}

/// Clears the kept copy under every hidden area: a pixel there must never come back as it was,
/// not even the colour bytes of a transparent one.
fn forget_hidden(original: &mut [u8], items: &[Item], area: Rect) {
    let stride = area.width as usize * BYTES_PER_PIXEL;
    for item in items {
        if !matches!(item.annotation.shape, Shape::Hide { .. }) {
            continue;
        }
        if let Some(span) = pixels::Span::of(item.bounds, area) {
            pixels::for_each(original, stride, span, |pixel| pixel.fill(0));
        }
    }
}

/// The rows of `rect`, which lies on `picture`.
fn copy_of(picture: &Picture, rect: Rect) -> Result<Vec<u8>, RenderError> {
    let stride = picture.width() as usize * BYTES_PER_PIXEL;
    let row = rect.width as usize * BYTES_PER_PIXEL;
    let Point { x, y } = rect.origin;
    let mut out = Vec::new();
    out.try_reserve_exact(row * rect.height as usize)
        .map_err(|_| RenderError::Memory)?;
    for line in y as usize..y as usize + rect.height as usize {
        let start = line * stride + x as usize * BYTES_PER_PIXEL;
        out.extend_from_slice(&picture.bgra()[start..start + row]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
