//! Where the headings and tiles of the grid are. Pure; all in logical pixels.

/// Between tiles, and between rows.
pub(crate) const GAP: f32 = 16.0;
pub(crate) const HEADING: f32 = 36.0;
/// A tile is at least this wide and stretches to fill its row.
const MIN_TILE: f32 = 200.0;
/// The two lines under the picture and the space above them.
const LINES: f32 = 44.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RowKind {
    Heading(usize),
    /// `len` tiles from the shown item `start` on.
    Tiles {
        start: usize,
        len: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Row {
    pub top: f32,
    pub height: f32,
    pub kind: RowKind,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Layout {
    pub tile_width: f32,
    pub plate_height: f32,
    pub tile_height: f32,
    pub rows: Vec<Row>,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Move {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
}

impl Layout {
    /// The grid of `groups` (how many items each heading has) in `width`.
    pub(crate) fn new(width: f32, groups: &[usize]) -> Self {
        let columns = (((width + GAP) / (MIN_TILE + GAP)).floor() as usize).max(1);
        let tile_width = ((width - GAP * (columns - 1) as f32) / columns as f32)
            .floor()
            .max(1.0);
        let plate_height = (tile_width * 10.0 / 16.0).round();
        let tile_height = plate_height + LINES;
        let mut rows = Vec::new();
        let (mut top, mut start) = (0.0, 0);
        for (group, &count) in groups.iter().enumerate() {
            rows.push(Row {
                top,
                height: HEADING,
                kind: RowKind::Heading(group),
            });
            top += HEADING;
            let end = start + count;
            while start < end {
                let len = columns.min(end - start);
                rows.push(Row {
                    top,
                    height: tile_height,
                    kind: RowKind::Tiles { start, len },
                });
                top += tile_height + GAP;
                start += len;
            }
        }
        Self {
            tile_width,
            plate_height,
            tile_height,
            rows,
            height: top,
        }
    }

    pub(crate) fn x(&self, column: usize) -> f32 {
        column as f32 * (self.tile_width + GAP)
    }

    /// The rows in view and one more on each side.
    pub(crate) fn visible(&self, scroll: f32, view: f32) -> std::ops::Range<usize> {
        let first = self
            .rows
            .partition_point(|row| row.top + row.height <= scroll);
        let last = self.rows.partition_point(|row| row.top < scroll + view);
        first.saturating_sub(1)..(last + 1).min(self.rows.len())
    }

    /// The rows of tiles, each as `(start, len, row)`.
    fn tile_rows(&self) -> impl Iterator<Item = (usize, usize, &Row)> {
        self.rows.iter().filter_map(|row| match row.kind {
            RowKind::Tiles { start, len } => Some((start, len, row)),
            RowKind::Heading(_) => None,
        })
    }

    /// The row that holds a shown item.
    pub(crate) fn row_of(&self, index: usize) -> Option<&Row> {
        self.tile_rows()
            .find(|&(start, len, _)| (start..start + len).contains(&index))
            .map(|(_, _, row)| row)
    }

    /// Where the cursor goes from the shown item `from`.
    pub(crate) fn step(&self, from: usize, to: Move, view: f32) -> usize {
        let rows: Vec<(usize, usize)> = self.tile_rows().map(|(s, l, _)| (s, l)).collect();
        let Some(&(last_start, last_len)) = rows.last() else {
            return 0;
        };
        let end = last_start + last_len - 1;
        let row = rows
            .iter()
            .position(|&(start, len)| (start..start + len).contains(&from))
            .unwrap_or(0);
        let column = from.saturating_sub(rows[row].0);
        let in_row = |row: usize| {
            let (start, len) = rows[row];
            start + column.min(len - 1)
        };
        let page = ((view / (self.tile_height + GAP)).floor() as usize).max(1);
        match to {
            Move::Left => from.saturating_sub(1),
            Move::Right => (from + 1).min(end),
            Move::Up if row == 0 => from,
            Move::Up => in_row(row - 1),
            Move::Down if row + 1 == rows.len() => from,
            Move::Down => in_row(row + 1),
            Move::Home => 0,
            Move::End => end,
            Move::PageUp => in_row(row.saturating_sub(page)),
            Move::PageDown => in_row((row + page).min(rows.len() - 1)),
        }
    }

    /// The scroll position that shows the whole row of `index`.
    pub(crate) fn reveal(&self, index: usize, scroll: f32, view: f32) -> f32 {
        let Some(row) = self.row_of(index) else {
            return scroll;
        };
        // the first row of a group comes with its heading
        let above = self
            .rows
            .iter()
            .take_while(|r| r.top < row.top)
            .last()
            .filter(|r| matches!(r.kind, RowKind::Heading(_)))
            .map_or(row.top, |r| r.top);
        if above < scroll {
            above
        } else if row.top + row.height > scroll + view {
            (row.top + row.height - view).max(0.0)
        } else {
            scroll
        }
    }
}
