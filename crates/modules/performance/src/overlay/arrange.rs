//! Where everything of a [`Content`] goes, in logical pixels: rows of the Strip, columns of
//! Column and Traces, the single reading of Solo. Widths come from the widest value a field
//! can hold, so nothing moves when a value changes.

use tt_core::settings::{OverlayCorner, OverlayLabels, OverlayLayout, OverlaySize};

use super::content::{Content, Field};
use super::metrics::Metric;
use super::plot::{TRACE_HEIGHT, TRACE_WIDTH};

pub const INSET_X: f32 = 10.0;
pub const INSET_Y: f32 = 5.0;
pub const RADIUS: f32 = 8.0;
/// Between the readings of the Strip.
const STRIP_GAP: f32 = 14.0;
const STRIP_LABEL_GAP: f32 = 6.0;
const LABEL_GAP: f32 = 12.0;
const PLOT_GAP: f32 = 10.0;
const COLUMN_GAP: f32 = 12.0;
const SOLO_GAP: f32 = 8.0;
const ICON_SLOT: f32 = 18.0;

/// The width of a text at a font size.
pub type Measure<'a> = &'a dyn Fn(&str, f32) -> f32;

/// One reading's place. Everything but `x` and `y` is relative to them.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    /// Into [`Content::fields`].
    pub field: usize,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Empty where an icon stands for it.
    pub label: String,
    pub label_x: f32,
    pub label_width: f32,
    pub label_size: f32,
    pub icon: i32,
    pub value_x: f32,
    pub value_width: f32,
    pub value_size: f32,
    pub value_right: bool,
    /// `x`, `y`, width and height of the graph.
    pub plot: Option<(f32, f32, f32, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Arrangement {
    pub width: f32,
    pub height: f32,
    /// Below 1 when even the smallest size does not fit the monitor.
    pub scale: f32,
    pub cells: Vec<Cell>,
}

#[derive(Clone, Copy)]
struct Sizes {
    value: f32,
    label: f32,
}

fn sizes(layout: OverlayLayout, size: OverlaySize, field: &Field) -> Sizes {
    let at = match size {
        OverlaySize::Small => 0,
        OverlaySize::Medium => 1,
        OverlaySize::Large => 2,
    };
    let ordinary = Sizes {
        value: [12.0, 14.0, 18.0][at],
        label: [12.0, 12.0, 16.0][at],
    };
    match field.metric {
        Some(metric) if layout == OverlayLayout::Solo && metric != Metric::Net => Sizes {
            value: [18.0, 28.0, 40.0][at],
            label: 14.0,
        },
        _ => ordinary,
    }
}

/// The text of the label and the room it needs, `!` of a high load included.
fn label_of(content: &Content, field: &Field, size: f32, measure: Measure) -> (String, f32) {
    if field.metric.is_none() {
        return (String::new(), 0.0);
    }
    let alerts = content.accent == tt_core::settings::OverlayAccent::Load
        && matches!(field.metric, Some(Metric::Cpu | Metric::Gpu));
    let mark = if field.load_alert { " !" } else { "" };
    if content.labels == OverlayLabels::Icons {
        let room = if alerts {
            measure("!", size).ceil() + 2.0
        } else {
            0.0
        };
        return (mark.trim().to_owned(), ICON_SLOT + room);
    }
    let widest = if alerts {
        format!("{} !", field.label)
    } else {
        field.label.to_owned()
    };
    (
        format!("{}{mark}", field.label),
        measure(&widest, size).ceil() + 1.0,
    )
}

/// The room of the widest value the field can hold.
fn slot(field: &Field, size: f32, measure: Measure) -> f32 {
    measure(field.widest, size)
        .max(measure(&field.value, size))
        .ceil()
        + 2.0
}

struct Item {
    text: String,
    label: f32,
    slot: f32,
    sizes: Sizes,
}

fn items(content: &Content, size: OverlaySize, measure: Measure) -> Vec<Item> {
    content
        .fields
        .iter()
        .map(|field| {
            let sizes = sizes(content.layout, size, field);
            let (text, label) = label_of(content, field, sizes.label, measure);
            Item {
                text,
                label,
                slot: slot(field, sizes.value, measure),
                sizes,
            }
        })
        .collect()
}

fn cell(content: &Content, field: usize, item: &Item) -> Cell {
    let icons = content.labels == OverlayLabels::Icons;
    let source = &content.fields[field];
    let icon = if icons { source.icon_kind } else { -1 };
    Cell {
        field,
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
        label: item.text.clone(),
        label_x: 0.0,
        label_width: item.label,
        label_size: item.sizes.label,
        icon,
        value_x: 0.0,
        value_width: item.slot,
        value_size: item.sizes.value,
        value_right: false,
        plot: None,
    }
}

/// One line, broken before a whole reading that would cross the inset.
fn strip(content: &Content, size: OverlaySize, measure: Measure) -> (f32, f32, Vec<Cell>) {
    let limit = content.max_logical.map_or(f32::INFINITY, |max| max.0);
    let items = items(content, size, measure);
    let row = items.iter().map(|i| i.sizes.value).fold(0.0, f32::max) + 8.0;
    let (mut x, mut y, mut width) = (INSET_X, INSET_Y, 0.0_f32);
    let mut cells = Vec::new();
    for (at, item) in items.iter().enumerate() {
        let gap = if item.label > 0.0 {
            STRIP_LABEL_GAP
        } else {
            0.0
        };
        let wide = item.label + gap + item.slot;
        if x > INSET_X && x + wide + INSET_X > limit {
            x = INSET_X;
            y += row;
        }
        let mut cell = cell(content, at, item);
        (cell.x, cell.y, cell.width, cell.height) = (x, y, wide, row);
        cell.value_x = item.label + gap;
        width = width.max(x + wide + INSET_X);
        x += wide + STRIP_GAP;
        cells.push(cell);
    }
    (width, y + row + INSET_Y, cells)
}

/// Labels on the left, values right-aligned, the graphs in one column after them.
fn table(content: &Content, size: OverlaySize, measure: Measure) -> (f32, f32, Vec<Cell>) {
    let items = items(content, size, measure);
    let traces = content.layout == OverlayLayout::Traces && content.any_graph;
    let label = items.iter().map(|i| i.label).fold(0.0, f32::max);
    let value = items.iter().map(|i| i.slot).fold(0.0, f32::max);
    let gap = if label > 0.0 { LABEL_GAP } else { 0.0 };
    let (plot_w, plot_h) = (TRACE_WIDTH as f32, TRACE_HEIGHT as f32);
    let text = items.iter().map(|i| i.sizes.value).fold(0.0, f32::max) + 8.0;
    let row = if traces { text.max(plot_h + 6.0) } else { text };
    let plot_room = if traces { PLOT_GAP + plot_w } else { 0.0 };
    let column = label + gap + value + plot_room;
    let limit = content.max_logical.map_or(f32::INFINITY, |max| max.1);
    let rows = (((limit - 2.0 * INSET_Y) / row).floor() as usize).clamp(1, items.len().max(1));
    let cells = items
        .iter()
        .enumerate()
        .map(|(at, item)| {
            let mut cell = cell(content, at, item);
            cell.x = INSET_X + (at / rows) as f32 * (column + COLUMN_GAP);
            cell.y = INSET_Y + (at % rows) as f32 * row;
            (cell.width, cell.height) = (column, row);
            cell.label_width = label;
            cell.value_x = label + gap;
            cell.value_width = value;
            cell.value_right = !content.empty;
            if content.fields[at].graph_enabled {
                cell.plot = Some((
                    label + gap + value + PLOT_GAP,
                    (row - plot_h) / 2.0,
                    plot_w,
                    plot_h,
                ));
            }
            cell
        })
        .collect::<Vec<_>>();
    let columns = items.len().div_ceil(rows).max(1) as f32;
    let width = 2.0 * INSET_X + columns * column + (columns - 1.0) * COLUMN_GAP;
    let height = 2.0 * INSET_Y + items.len().min(rows) as f32 * row;
    (width, height, cells)
}

/// The number first and its label after it. Anchored left or centre the number starts at the
/// inset; anchored right it ends where its widest form would, so that the edge stays.
fn solo(content: &Content, size: OverlaySize, measure: Measure) -> (f32, f32, Vec<Cell>) {
    let items = items(content, size, measure);
    let Some(item) = items.first() else {
        return (2.0 * INSET_X, 2.0 * INSET_Y, Vec::new());
    };
    let right = matches!(
        content.corner,
        OverlayCorner::TopRight | OverlayCorner::MiddleRight | OverlayCorner::BottomRight
    );
    let row = item.sizes.value + 6.0;
    let gap = if item.label > 0.0 { SOLO_GAP } else { 0.0 };
    let mut cell = cell(content, 0, item);
    let value = if right {
        item.slot
    } else {
        measure(&content.fields[0].value, item.sizes.value).ceil() + 2.0
    };
    cell.value_width = value;
    cell.value_right = right;
    cell.label_x = value + gap;
    let wide = item.slot + gap + item.label;
    (cell.x, cell.y, cell.width, cell.height) = (INSET_X, INSET_Y, wide, row);
    (wide + 2.0 * INSET_X, row + 2.0 * INSET_Y, vec![cell])
}

fn smaller(size: OverlaySize) -> Option<OverlaySize> {
    match size {
        OverlaySize::Large => Some(OverlaySize::Medium),
        OverlaySize::Medium => Some(OverlaySize::Small),
        OverlaySize::Small => None,
    }
}

/// Places every field. What does not fit the monitor takes a smaller size and then shrinks;
/// no reading is left out.
pub fn arrange(content: &Content, measure: Measure) -> Arrangement {
    let mut size = content.size;
    loop {
        let (width, height, cells) = match content.layout {
            OverlayLayout::Compact => strip(content, size, measure),
            OverlayLayout::Expanded | OverlayLayout::Traces => table(content, size, measure),
            OverlayLayout::Solo => solo(content, size, measure),
        };
        let (width, height) = (width.ceil(), height.ceil());
        let scale = content
            .max_logical
            .map_or(1.0, |(w, h)| (w / width).min(h / height).min(1.0));
        match smaller(size) {
            Some(next) if scale < 1.0 => size = next,
            _ => {
                return Arrangement {
                    width,
                    height,
                    scale,
                    cells,
                };
            }
        }
    }
}

#[cfg(test)]
mod tests;
