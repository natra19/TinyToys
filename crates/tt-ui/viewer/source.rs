//! What the viewer shows: a list of logical rows over one or two documents.

use std::ops::Range;
use std::sync::Arc;

use super::document::{Document, Side};

/// How the cells of a row are placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// One document with line numbers.
    Plain,
    /// Two cells per row.
    SideBySide,
    /// One column of text with two number columns.
    Unified,
    /// Tree nodes.
    Tree,
}

/// How a line differs. The sign and the background follow from it and the layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    Context,
    Added,
    Removed,
    /// One of a pair of lines that differ.
    Changed,
}

/// One document line in a row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub side: Side,
    /// 0-based line of that side's document.
    pub line: u32,
    pub mark: Mark,
    /// Byte ranges of changed words within the line, in order.
    pub words: Vec<Range<u32>>,
    /// Shows `␍` after the text: a CR that differs when line endings count.
    pub cr: bool,
}

/// One tree node.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Node {
    pub depth: u16,
    /// `None` for a leaf, else whether it is open.
    pub open: Option<bool>,
    pub name: String,
    pub value: String,
    pub duplicate: bool,
    pub hit: bool,
    /// The syntax class of the value, as `syntax::Class`; 0 for plain.
    pub ink: u8,
}

/// One logical row, before wrapping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// `Plain` uses `left` only. In `Unified` a context row carries both cells (for the two
    /// numbers, the left text is shown) and a changed row exactly one.
    Text {
        left: Option<Cell>,
        right: Option<Cell>,
    },
    /// Hidden unchanged lines.
    Gap {
        hidden: usize,
    },
    Node(Node),
}

impl Row {
    /// The cell whose text a selection on `side` runs through.
    pub(crate) fn cell(&self, layout: Layout, side: Side) -> Option<&Cell> {
        let Row::Text { left, right } = self else {
            return None;
        };
        match layout {
            Layout::Unified => left.as_ref().or(right.as_ref()),
            Layout::SideBySide if side == Side::Right => right.as_ref(),
            _ => left.as_ref(),
        }
    }
}

/// Where a document line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    Row(usize),
    /// Hidden in the gap at this row.
    Gap(usize),
}

/// The rows of a view. `row` must be cheap: it is called for every row that comes into sight.
pub trait RowSource: Send + Sync {
    fn layout(&self) -> Layout;
    fn len(&self) -> usize;
    fn row(&self, index: usize) -> Row;

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The source after opening the gap or folding the node at `index`; `None` when that row
    /// does neither. Rows before `index` must stay as they are.
    fn toggled(&self, _index: usize) -> Option<Arc<dyn RowSource>> {
        None
    }

    /// The changes of a comparison as ranges of rows, in order; none for other content.
    fn changes(&self) -> Vec<Range<usize>> {
        Vec::new()
    }

    /// The empty side of a change that only adds or only removes, on its first row.
    fn stub(&self, _index: usize) -> Option<Side> {
        None
    }

    /// The row of a document line, for go to line and go to error.
    fn find(&self, side: Side, line: u32) -> Option<Found> {
        (0..self.len())
            .find(|&i| {
                self.row(i)
                    .cell(self.layout(), side)
                    .is_some_and(|c| c.side == side && c.line >= line)
            })
            .map(Found::Row)
    }
}

/// Every line of one document.
pub struct PlainSource {
    lines: usize,
}

impl PlainSource {
    pub fn new(document: &Document) -> Self {
        Self {
            lines: document.line_count(),
        }
    }
}

impl RowSource for PlainSource {
    fn layout(&self) -> Layout {
        Layout::Plain
    }

    fn len(&self) -> usize {
        self.lines
    }

    fn row(&self, index: usize) -> Row {
        Row::Text {
            left: Some(Cell {
                line: index as u32,
                ..Cell::default()
            }),
            right: None,
        }
    }

    fn find(&self, _: Side, line: u32) -> Option<Found> {
        Some(Found::Row(
            (line as usize).min(self.lines.saturating_sub(1)),
        ))
    }
}

/// An entry of a [`ListSource`].
#[derive(Clone)]
pub enum Entry {
    Row(Row),
    /// Collapsed rows, shown as one gap row until opened.
    Gap(Arc<[Row]>),
}

/// Rows held in a vector: diffs with their gaps, prepared trees.
pub struct ListSource {
    layout: Layout,
    entries: Vec<Entry>,
}

impl ListSource {
    pub fn new(layout: Layout, entries: Vec<Entry>) -> Self {
        Self { layout, entries }
    }
}

impl RowSource for ListSource {
    fn layout(&self) -> Layout {
        self.layout
    }

    fn len(&self) -> usize {
        self.entries.len()
    }

    fn row(&self, index: usize) -> Row {
        match self.entries.get(index) {
            Some(Entry::Row(row)) => row.clone(),
            Some(Entry::Gap(rows)) => Row::Gap { hidden: rows.len() },
            None => Row::Gap { hidden: 0 },
        }
    }

    fn toggled(&self, index: usize) -> Option<Arc<dyn RowSource>> {
        let Some(Entry::Gap(hidden)) = self.entries.get(index) else {
            return None;
        };
        let mut entries = Vec::with_capacity(self.entries.len() + hidden.len());
        entries.extend_from_slice(&self.entries[..index]);
        entries.extend(hidden.iter().cloned().map(Entry::Row));
        entries.extend_from_slice(&self.entries[index + 1..]);
        Some(Arc::new(Self::new(self.layout, entries)))
    }

    fn find(&self, side: Side, line: u32) -> Option<Found> {
        let reaches = |row: &Row| {
            row.cell(self.layout, side)
                .is_some_and(|c| c.side == side && c.line >= line)
        };
        self.entries
            .iter()
            .enumerate()
            .find_map(|(i, entry)| match entry {
                Entry::Row(row) => reaches(row).then_some(Found::Row(i)),
                Entry::Gap(rows) => rows.iter().any(reaches).then_some(Found::Gap(i)),
            })
    }
}

/// The documents and rows of one view. Cheap to clone.
#[derive(Clone)]
pub struct Content {
    pub documents: [Option<Document>; 2],
    pub rows: Arc<dyn RowSource>,
}

impl Content {
    /// One document, every line.
    pub fn plain(document: Document) -> Self {
        let rows = Arc::new(PlainSource::new(&document));
        Self {
            documents: [Some(document), None],
            rows,
        }
    }

    pub(crate) fn document(&self, side: Side) -> Option<&Document> {
        self.documents[side.index()].as_ref()
    }

    /// The text of a cell.
    pub(crate) fn line(&self, cell: &Cell) -> &str {
        self.document(cell.side)
            .map_or("", |d| d.line(cell.line as usize))
    }

    pub(crate) fn bytes(&self) -> usize {
        self.documents
            .iter()
            .flatten()
            .map(|d| d.text().len())
            .sum()
    }
}
