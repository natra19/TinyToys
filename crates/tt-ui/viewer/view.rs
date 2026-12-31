//! One visual row as `ui/viewer/row.slint` draws it.

use std::ops::Range;

use slint::{ModelRc, SharedString, VecModel};

use super::document::Side;
use super::label::{cut, label, thousands};
use super::runs::{Back, Paint, Run, runs};
use super::source::{Cell, Content, Layout, Mark, Node, Row};
use super::wrap::{MAX_COLUMNS, ROW_CAP, RowIndex, Segment, column_of};
use crate::ui::{ViewCell, ViewRow, ViewRun};

/// The space between the two sides, where the connecting shapes are.
pub(super) const GUTTER: f32 = 48.0;
/// Room after the text, and the scrollbar.
const RIGHT_PAD: f32 = 12.0;

/// Where things are in a row, in logical px.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Frame {
    pub(super) gutter: f32,
    pub(super) text_x: f32,
    pub(super) half: f32,
    pub(super) columns: usize,
}

impl Frame {
    pub(super) fn new(content: &Content, width: f32, cell: f32) -> Self {
        let layout = content.rows.layout();
        let lines = content.documents.iter().flatten().map(|d| d.line_count());
        let digits = lines.max().unwrap_or(1).to_string().len().max(3);
        let gutter = (digits as f32 * cell + 12.0).ceil();
        let numbers = if layout == Layout::Unified { 2.0 } else { 1.0 };
        let text_x = gutter * numbers + 2.0 * cell;
        let half = match layout {
            Layout::SideBySide => ((width - GUTTER) / 2.0).floor(),
            _ => width,
        };
        let columns = ((half - text_x - RIGHT_PAD) / cell).floor();
        Self {
            gutter,
            text_x,
            half,
            columns: (columns.max(1.0) as usize).min(MAX_COLUMNS),
        }
    }
}

/// Positions of the selection, in logical rows and line bytes; `start <= end`.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Span {
    pub(super) start: (usize, usize),
    pub(super) end: (usize, usize),
}

impl Span {
    pub(super) fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// The selected bytes of a line of `row`; past `len` when it runs on to the next line.
    fn of(&self, row: usize, len: usize) -> Option<Range<usize>> {
        if self.is_empty() || row < self.start.0 || row > self.end.0 {
            return None;
        }
        let from = if row == self.start.0 { self.start.1 } else { 0 };
        let to = if row == self.end.0 {
            self.end.1
        } else {
            len + 1
        };
        (from < to).then_some(from..to)
    }
}

/// The caret and the selection, for drawing.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Marks {
    pub(super) side: Side,
    pub(super) span: Span,
    /// Logical row, byte, at the end of the row above a wrap point.
    pub(super) caret: (usize, usize, bool),
}

fn sign(layout: Layout, mark: Mark, side: Side) -> &'static str {
    match (layout, mark) {
        (_, Mark::Context) => "",
        (Layout::SideBySide, Mark::Changed) => "~",
        (_, Mark::Added) => "+",
        (_, Mark::Removed) => "−",
        (_, Mark::Changed) if side == Side::Left => "−",
        (_, Mark::Changed) => "+",
    }
}

fn removed(mark: Mark, side: Side) -> bool {
    mark == Mark::Removed || (mark == Mark::Changed && side == Side::Left)
}

fn view_run(run: Run) -> ViewRun {
    ViewRun {
        text: run.text.into(),
        col: run.col as i32,
        cols: run.cols as i32,
        glyphs: run.glyphs as i32,
        ink: run.class as i32,
        back: run.back as i32,
    }
}

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

fn filler() -> ViewCell {
    ViewCell {
        back: 3,
        caret: -1,
        ..ViewCell::default()
    }
}

struct Builder<'a> {
    content: &'a Content,
    index: &'a RowIndex,
    marks: &'a Marks,
    row: usize,
    /// Visual row inside the logical row.
    k: usize,
}

impl Builder<'_> {
    fn cell(&self, cell: &Cell, column_side: Side) -> ViewCell {
        let layout = self.content.rows.layout();
        let line = self.content.line(cell);
        let Some(segment) = self.index.segment(self.row, column_side, line, self.k) else {
            return filler();
        };
        let selected_side = layout != Layout::SideBySide || self.marks.side == column_side;
        let selected = selected_side
            .then(|| self.marks.span.of(self.row, line.len()))
            .flatten();
        let spans = self.spans(cell, segment);
        let paint = Paint {
            spans: &spans,
            words: &cell.words,
            word_back: if removed(cell.mark, cell.side) {
                Back::RemovedWord
            } else {
                Back::AddedWord
            },
            selected,
            cr: cell.cr,
        };
        let back = match cell.mark {
            Mark::Context => 0,
            mark if removed(mark, cell.side) => 1,
            _ => 2,
        };
        let first = self.k == 0;
        ViewCell {
            back,
            sign: if first {
                sign(layout, cell.mark, cell.side).into()
            } else {
                SharedString::new()
            },
            number: number(first.then_some(cell.line)),
            number2: SharedString::new(),
            runs: model(
                runs(line, segment, self.index.columns, &paint)
                    .into_iter()
                    .map(view_run)
                    .collect(),
            ),
            caret: self.caret(line, segment, selected_side),
        }
    }

    fn spans(&self, cell: &Cell, segment: Segment) -> Vec<(Range<usize>, super::syntax::Class)> {
        let Some(document) = self.content.document(cell.side) else {
            return Vec::new();
        };
        let Some(syntax) = document.syntax() else {
            return Vec::new();
        };
        let line = cell.line as usize;
        let start = document.offset(line, 0);
        syntax
            .spans(document.text(), start + segment.start..start + segment.end)
            .into_iter()
            .map(|(r, class)| (r.start - start..r.end - start, class))
            .collect()
    }

    fn caret(&self, line: &str, segment: Segment, selected_side: bool) -> i32 {
        let (row, byte, upstream) = self.marks.caret;
        let here = byte >= segment.start
            && (byte < segment.end
                || (byte == segment.end && (upstream || segment.end == line.len())));
        let below = upstream && byte == segment.start && byte > 0;
        if row != self.row || !selected_side || !here || below {
            return -1;
        }
        column_of(line, segment, byte, self.index.columns) as i32
    }
}

fn number(line: Option<u32>) -> SharedString {
    line.map_or_else(SharedString::new, |l| (l + 1).to_string().into())
}

fn node_row(node: Node, selected: bool) -> ViewRow {
    let mut label = format!("{}: {}", cut(&node.name), cut(&node.value));
    if node.duplicate {
        label += ", duplicate";
    }
    match node.open {
        Some(true) => label += ", expanded",
        Some(false) => label += ", collapsed",
        None => {}
    }
    if selected {
        label += ". Selected";
    }
    ViewRow {
        kind: 2,
        label: label.into(),
        selected,
        depth: i32::from(node.depth),
        open: node.open.map_or(-1, i32::from),
        name: node.name.into(),
        value: node.value.into(),
        duplicate: node.duplicate,
        hit: node.hit,
        value_ink: i32::from(node.ink),
        ..ViewRow::default()
    }
}

/// Visual row `visual`; the one past the last says that the view stops there.
pub(super) fn view_row(
    content: &Content,
    index: &RowIndex,
    marks: &Marks,
    visual: usize,
) -> Option<ViewRow> {
    if visual >= index.len() {
        let text = format!(
            "Showing the first {} rows. Copy and Save still use everything.",
            thousands(ROW_CAP)
        );
        return (index.capped && visual == index.len()).then(|| ViewRow {
            kind: 3,
            label: text.as_str().into(),
            text: text.into(),
            ..ViewRow::default()
        });
    }
    let (row, k) = index.locate(visual);
    let layout = content.rows.layout();
    let builder = Builder {
        content,
        index,
        marks,
        row,
        k,
    };
    let on_caret = marks.caret.0 == row;
    Some(match content.rows.row(row) {
        Row::Gap { hidden } => {
            let text = format!("{} unchanged lines", thousands(hidden));
            ViewRow {
                kind: 1,
                label: text.as_str().into(),
                text: text.into(),
                selected: on_caret,
                ..ViewRow::default()
            }
        }
        Row::Node(node) => node_row(node, on_caret),
        Row::Text { left, right } => text_row(&builder, layout, left, right),
    })
}

/// The halves of the gutter beside a row: each where its side has text of a change, and on the
/// first row of a one-sided change a line across the empty side.
fn links(builder: &Builder<'_>, left: &ViewCell, right: &ViewCell) -> (i32, i32) {
    let stub = (builder.k == 0)
        .then(|| builder.content.rows.stub(builder.row))
        .flatten();
    let removed = i32::from(left.back == 1);
    let added = if right.back == 2 { 2 } else { 0 };
    match stub {
        Some(Side::Left) => (4, added),
        Some(Side::Right) => (removed, 3),
        None => (removed, added),
    }
}

fn text_row(
    builder: &Builder<'_>,
    layout: Layout,
    left: Option<Cell>,
    right: Option<Cell>,
) -> ViewRow {
    let shown =
        |cell: &Option<Cell>, side| cell.as_ref().map_or_else(filler, |c| builder.cell(c, side));
    let (mut first, second) = match layout {
        Layout::SideBySide => (shown(&left, Side::Left), shown(&right, Side::Right)),
        Layout::Unified => {
            let cell = left.as_ref().or(right.as_ref());
            let drawn = cell.map_or_else(filler, |c| builder.cell(c, Side::Left));
            (drawn, ViewCell::default())
        }
        _ => (shown(&left, Side::Left), ViewCell::default()),
    };
    if layout == Layout::Unified && builder.k == 0 {
        first.number = number(left.as_ref().map(|c| c.line));
        first.number2 = number(right.as_ref().map(|c| c.line));
    }
    let selected = !builder.marks.span.is_empty()
        && (builder.marks.span.start.0..=builder.marks.span.end.0).contains(&builder.row);
    let mut name = String::new();
    if builder.k == 0 {
        // a context line of a unified view is one line, shown once
        let context = left.as_ref().is_some_and(|c| c.mark == Mark::Context);
        let second = right
            .as_ref()
            .filter(|_| !(context && layout != Layout::Plain));
        name = label(builder.content, left.as_ref(), second);
        if selected {
            name += ". Selected";
        }
    }
    let (link_left, link_right) = match layout {
        Layout::SideBySide => links(builder, &first, &second),
        _ => (0, 0),
    };
    let diff = matches!(layout, Layout::SideBySide | Layout::Unified);
    ViewRow {
        kind: 0,
        left: first,
        right: second,
        label: name.into(),
        selected,
        link_left,
        link_right,
        current: diff && builder.k == 0 && builder.marks.caret.0 == builder.row,
        ..ViewRow::default()
    }
}
