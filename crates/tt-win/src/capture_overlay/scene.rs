//! What a view looks like, as a list of items in virtual desktop pixels, and which parts
//! change between two lists. No Win32 calls.

use tt_core::capture::geometry::{Handle, monitor_at, monitors_bounds, scale_px};
use tt_core::capture::{Point, Rect};
use tt_core::color::loupe;

use super::{Handles, View};

/// Cells per side of the magnifier, and the size of one at 100 %.
pub(super) const LOUPE_CELLS: usize = 7;
pub(super) const LOUPE_CELL: u32 = 16;
/// Padding, picture, gap and two lines of text.
const LOUPE_BOX: (u32, u32) = (128, 162);
const LOUPE_GAP: u32 = 16;
const CHIP_HEIGHT: u32 = 24;
const CHIP_PADDING: u32 = 8;
const CHIP_GAP: u32 = 4;
const OUTLINE_INSET: u32 = 8;
const HANDLE: u32 = 10;

#[derive(Debug, Clone, Copy)]
pub(super) struct Monitor {
    pub(super) bounds: Rect,
    /// 100 for 96 DPI.
    pub(super) percent: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ink {
    /// The tool colour of the outline.
    Mid,
    /// The second tone inside the outline.
    Inner,
    /// The two tones of the selection.
    Light,
    Dark,
}

/// Chips hold window titles: no `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Item {
    /// Not dimmed.
    Clear(Rect),
    /// A ring of `width` pixels inside `outer`.
    Frame {
        outer: Rect,
        width: u32,
        ink: Ink,
    },
    Handle {
        rect: Rect,
        percent: u32,
    },
    Chip {
        rect: Rect,
        text: String,
        percent: u32,
    },
    Loupe {
        rect: Rect,
        at: Point,
        size: Option<(u32, u32)>,
        percent: u32,
    },
}

fn inset(rect: Rect, by: u32) -> Rect {
    let by = i64::from(by);
    Rect::from_edges(
        rect.left() + by,
        rect.top() + by,
        rect.right() - by,
        rect.bottom() - by,
    )
}

/// The four sides of a ring, without overlap.
pub(super) fn sides(outer: Rect, width: u32) -> [Rect; 4] {
    let inner = inset(outer, width);
    if inner.is_empty() {
        let none = Rect::default();
        return [outer, none, none, none];
    }
    let (l, t, r, b) = (outer.left(), outer.top(), outer.right(), outer.bottom());
    [
        Rect::from_edges(l, t, r, inner.top()),
        Rect::from_edges(l, inner.bottom(), r, b),
        Rect::from_edges(l, inner.top(), inner.left(), inner.bottom()),
        Rect::from_edges(inner.right(), inner.top(), r, inner.bottom()),
    ]
}

/// `a` without `b`, as at most four rectangles.
pub(super) fn subtract(a: Rect, b: Rect) -> Vec<Rect> {
    let Some(b) = a.intersect(b) else {
        return vec![a];
    };
    [
        Rect::from_edges(a.left(), a.top(), a.right(), b.top()),
        Rect::from_edges(a.left(), b.bottom(), a.right(), a.bottom()),
        Rect::from_edges(a.left(), b.top(), b.left(), b.bottom()),
        Rect::from_edges(b.right(), b.top(), a.right(), b.bottom()),
    ]
    .into_iter()
    .filter(|r| !r.is_empty())
    .collect()
}

struct Desktop<'a> {
    monitors: &'a [Monitor],
    bounds: Vec<Rect>,
    all: Rect,
}

impl Desktop<'_> {
    /// The monitor holding `p`, else the nearest one.
    fn monitor(&self, p: Point) -> Option<Monitor> {
        monitor_at(p, &self.bounds).map(|i| self.monitors[i])
    }

    /// Kept on the desktop, so that a ring around a full monitor stays visible.
    fn ring(&self, rect: Rect, by: u32, ink: Ink, width: u32) -> Option<Item> {
        let outer = rect.inflate(by).intersect(self.all)?;
        Some(Item::Frame { outer, width, ink })
    }
}

/// `measure` gives the width of a label in pixels at a scale.
pub(super) fn build(
    view: &View,
    monitors: &[Monitor],
    measure: &dyn Fn(&str, u32) -> u32,
) -> Vec<Item> {
    let bounds: Vec<Rect> = monitors.iter().map(|m| m.bounds).collect();
    let all = monitors_bounds(&bounds).unwrap_or_default();
    let desktop = Desktop {
        monitors,
        bounds,
        all,
    };
    let mut items = Vec::new();
    let mut chips = Vec::new();
    let outline = view.outline.as_ref().filter(|o| !o.rect.is_empty());
    let selection = view.selection.filter(|s| !s.rect.is_empty());
    for extra in view.outlines.iter().filter(|o| !o.rect.is_empty()) {
        outline_items(&desktop, extra.rect, &mut items);
        chips.extend(outline_chip(&desktop, extra.rect, &extra.label, measure));
    }
    if let Some(outline) = outline {
        outline_items(&desktop, outline.rect, &mut items);
        chips.extend(outline_chip(
            &desktop,
            outline.rect,
            &outline.label,
            measure,
        ));
    }
    if let Some(selection) = selection {
        selection_items(
            &desktop,
            selection.rect,
            selection.handles,
            &view.masked,
            &mut items,
        );
        chips.extend(size_chip(&desktop, selection.rect, measure));
    }
    items.append(&mut chips);
    if let Some(at) = view.magnifier {
        let size = selection
            .map(|s| s.rect)
            .or(outline.map(|o| o.rect))
            .map(|r| (r.width, r.height));
        items.extend(loupe_item(&desktop, at, size));
    }
    items
}

fn outline_items(desktop: &Desktop<'_>, rect: Rect, items: &mut Vec<Item>) {
    let Some(monitor) = desktop.monitor(rect.origin) else {
        return;
    };
    let mid = scale_px(3, monitor.percent);
    let inner = scale_px(2, monitor.percent);
    items.push(Item::Clear(rect));
    items.push(Item::Frame {
        outer: rect,
        width: mid,
        ink: Ink::Mid,
    });
    items.push(Item::Frame {
        outer: inset(rect, mid),
        width: inner,
        ink: Ink::Inner,
    });
}

fn selection_items(
    desktop: &Desktop<'_>,
    rect: Rect,
    handles: Handles,
    masked: &[Rect],
    items: &mut Vec<Item>,
) {
    let Some(monitor) = desktop.monitor(rect.origin) else {
        return;
    };
    let line = scale_px(1, monitor.percent);
    let mut clears = vec![rect];
    for &mask in masked {
        clears = clears
            .into_iter()
            .flat_map(|piece| subtract(piece, mask))
            .collect();
    }
    for piece in clears {
        items.push(Item::Clear(piece));
    }
    // Outside the selection, so that its own pixels stay as they are.
    items.extend(desktop.ring(rect, 2 * line, Ink::Dark, line));
    items.extend(desktop.ring(rect, line, Ink::Light, line));
    for handle in Handle::ALL {
        let drawn = match handles {
            Handles::Hidden => false,
            Handles::Corners => handle.is_corner(),
            Handles::All => true,
        };
        let at = rect.handle_point(handle);
        let Some(monitor) = desktop.monitor(at).filter(|_| drawn) else {
            continue;
        };
        let side = scale_px(HANDLE, monitor.percent);
        let (x, y) = (
            i64::from(at.x) - i64::from(side / 2),
            i64::from(at.y) - i64::from(side / 2),
        );
        items.push(Item::Handle {
            rect: Rect::from_edges(x, y, x + i64::from(side), y + i64::from(side)),
            percent: monitor.percent,
        });
    }
}

fn chip(monitor: Monitor, (x, y): (i64, i64), text: String, width: u32) -> Item {
    let height = scale_px(CHIP_HEIGHT, monitor.percent);
    let rect = Rect::from_edges(x, y, x + i64::from(width), y + i64::from(height));
    Item::Chip {
        rect: rect.clamped_into(monitor.bounds),
        text,
        percent: monitor.percent,
    }
}

fn outline_chip(
    desktop: &Desktop<'_>,
    rect: Rect,
    label: &str,
    measure: &dyn Fn(&str, u32) -> u32,
) -> Option<Item> {
    let monitor = desktop.monitor(rect.origin).filter(|_| !label.is_empty())?;
    let s = |length| scale_px(length, monitor.percent);
    let width = measure(label, monitor.percent) + 2 * s(CHIP_PADDING);
    // Never wider than the window it names.
    let width = width.min(rect.width.saturating_sub(2 * s(OUTLINE_INSET)).max(1));
    let at = (
        rect.left() + i64::from(s(OUTLINE_INSET)),
        rect.top() + i64::from(s(OUTLINE_INSET)),
    );
    Some(chip(monitor, at, label.to_owned(), width))
}

/// Above the top left corner; inside when there is no room.
fn size_chip(
    desktop: &Desktop<'_>,
    rect: Rect,
    measure: &dyn Fn(&str, u32) -> u32,
) -> Option<Item> {
    let monitor = desktop.monitor(rect.origin)?;
    let s = |length| i64::from(scale_px(length, monitor.percent));
    let text = format!("{} \u{d7} {}", rect.width, rect.height);
    let width = measure(&text, monitor.percent) + 2 * scale_px(CHIP_PADDING, monitor.percent);
    let above = rect.top() - s(CHIP_HEIGHT) - s(CHIP_GAP);
    let at = if above >= monitor.bounds.top() {
        (rect.left(), above)
    } else {
        (rect.left() + s(CHIP_GAP), rect.top() + s(CHIP_GAP))
    };
    Some(chip(monitor, at, text, width))
}

fn loupe_item(desktop: &Desktop<'_>, at: Point, size: Option<(u32, u32)>) -> Option<Item> {
    let monitor = desktop.monitor(at)?;
    let s = |length| scale_px(length, monitor.percent) as i32;
    let (width, height) = (s(LOUPE_BOX.0), s(LOUPE_BOX.1));
    let b = monitor.bounds;
    let (x, y) = loupe::place(
        (at.x, at.y),
        (width, height),
        s(LOUPE_GAP),
        (b.origin.x, b.origin.y, b.width as i32, b.height as i32),
    );
    Some(Item::Loupe {
        rect: Rect {
            origin: Point { x, y },
            width: width as u32,
            height: height as u32,
        },
        at,
        size,
        percent: monitor.percent,
    })
}

/// The pixels an item paints.
fn areas(item: &Item) -> Vec<Rect> {
    match item {
        Item::Frame { outer, width, .. } => sides(*outer, *width).to_vec(),
        Item::Clear(rect)
        | Item::Handle { rect, .. }
        | Item::Chip { rect, .. }
        | Item::Loupe { rect, .. } => vec![*rect],
    }
}

fn clears(items: &[Item]) -> Vec<Rect> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Clear(rect) => Some(*rect),
            _ => None,
        })
        .collect()
}

/// What is clear in `from` but not in `to`.
fn uncovered(from: &[Rect], to: &[Rect]) -> Vec<Rect> {
    let mut left = from.to_vec();
    for &other in to {
        left = left.into_iter().flat_map(|r| subtract(r, other)).collect();
    }
    left
}

/// Everything that may differ between two pictures of the same screens.
pub(super) fn changed(old: &[Item], new: &[Item]) -> Vec<Rect> {
    let (before, after) = (clears(old), clears(new));
    let mut out = uncovered(&before, &after);
    out.extend(uncovered(&after, &before));
    let only = |a: &[Item], b: &[Item]| -> Vec<Rect> {
        a.iter()
            .filter(|i| !matches!(i, Item::Clear(_)) && !b.contains(i))
            .flat_map(areas)
            .collect()
    };
    out.extend(only(old, new));
    out.extend(only(new, old));
    out.retain(|r| !r.is_empty());
    out
}
