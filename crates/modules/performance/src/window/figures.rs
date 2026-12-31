//! Where each figure of a device goes: a grid filled left to right, in which a value that is
//! not available takes two columns for its reason, and so does a long text.

use super::content::THERMAL_NOTE;
use super::content::tiles::TileText;

/// Heights of a row, and of one with a note under a value.
const LINE: f32 = 36.0;
const NOTED: f32 = 68.0;
const GAP: f32 = 8.0;
/// The most letters of a value and of a label that one column holds.
const VALUE_FITS: usize = 12;
const NAME_FITS: usize = 18;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Place {
    pub(crate) column: i32,
    pub(crate) span: i32,
    pub(crate) top: f32,
}

/// The places of `tiles` in `columns` columns, and the height of the whole row of figures.
pub(crate) fn place(tiles: &[TileText], columns: u32) -> (Vec<Place>, f32) {
    let columns = i32::try_from(columns).unwrap_or(1).max(1);
    let mut places = Vec::with_capacity(tiles.len());
    let (mut column, mut top, mut height) = (0, 0.0, 0.0_f32);
    for tile in tiles {
        // the thermal note is drawn elsewhere
        let noted = !tile.note.is_empty() && tile.note != THERMAL_NOTE;
        let long = tile.value.chars().count() > VALUE_FITS || tile.name.chars().count() > NAME_FITS;
        let span = if (tile.missing && noted) || long {
            2
        } else {
            1
        }
        .min(columns);
        if column + span > columns {
            top += height + GAP;
            (column, height) = (0, 0.0);
        }
        places.push(Place { column, span, top });
        column += span;
        height = height.max(if noted { NOTED } else { LINE });
    }
    (places, top + height)
}

#[cfg(test)]
mod tests;
