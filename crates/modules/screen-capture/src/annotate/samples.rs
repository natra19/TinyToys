//! What the drawing bar shows, with a sample of every style drawn by the renderer itself.

use std::cell::RefCell;
use std::rc::Rc;

use slint::{Color, ModelRc, VecModel};
use tt_core::capture::document::{Colour, Document, Edge, Metrics, Shape, Style, Variant, Width};
use tt_core::capture::{Picture, Point, Rect};
use tt_win::text_raster::GdiText;

use super::{BarValues, Controls, Panel, Tool, has_edge, options};
use crate::render::{TextCache, export};
use crate::ui::{BarState, StyleTile};

/// A sample is 72 by 29 logical pixels, drawn at twice that for sharp high-DPI screens.
const SIZE: (u32, u32) = (144, 58);

thread_local! {
    static TEXT: RefCell<TextCache> = RefCell::new(TextCache::new(Box::new(GdiText)));
}

fn sample(tool: Tool, style: Style) -> Option<Picture> {
    // a neutral ground the ink stands out from
    let ground = if style.colour.luminance() > 0.4 {
        [44, 40, 39, 255]
    } else {
        [242, 240, 239, 255]
    };
    let (width, height) = SIZE;
    let base = Picture::new(width, height, ground.repeat((width * height) as usize))?;
    // Text at a smaller scale: its line has to fit the sample.
    let scale = if tool == Tool::Text { 120 } else { 200 };
    let mut document = Document::new(width, height, scale)?;
    let p = |x, y| Point { x, y };
    let style = Style {
        edge: Edge::Off,
        width: if tool == Tool::Text {
            Width::Medium
        } else {
            style.width
        },
        ..style
    };
    let area = Rect::from_edges(18, 9, 126, 49);
    let shape = match tool {
        Tool::Arrow => Shape::Arrow {
            from: p(18, 40),
            to: p(124, 20),
        },
        Tool::Box => Shape::Box(area),
        Tool::Ellipse => Shape::Ellipse(area),
        Tool::Line => Shape::Line {
            from: p(18, 40),
            to: p(126, 18),
        },
        Tool::Text => {
            // centred by the size of its own face
            let text = "Aa".to_owned();
            let px = Metrics::new(Width::Medium, scale).text_px;
            let annotation = document.draft(
                None,
                Shape::Text {
                    at: p(0, 0),
                    text: text.clone(),
                },
                style,
            )?;
            let size = annotation.mask_size(px);
            let (w, h) = TEXT.with_borrow_mut(|cache| cache.extent(&text, size))?;
            Shape::Text {
                at: p(
                    (width.saturating_sub(w) / 2) as i32,
                    (height.saturating_sub(h) / 2) as i32,
                ),
                text,
            }
        }
        _ => return None,
    };
    document.add(shape, style)?;
    TEXT.with_borrow_mut(|text| export(&base, &document, text).ok())
}

fn tiles(tool: Tool, style: Style) -> Vec<StyleTile> {
    options(tool)
        .iter()
        .map(|&(variant, label): &(Variant, &str)| StyleTile {
            label: label.into(),
            sample: sample(tool, Style { variant, ..style })
                .map(|p| crate::output::resample::image(p.width(), p.height(), p.bgra()))
                .unwrap_or_default(),
        })
        .collect()
}

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(items)))
}

pub(crate) fn bar_state(controls: &Controls) -> BarState {
    let values = BarValues::of(controls);
    let prefs = controls.prefs;
    let style = prefs.style;
    let tool = prefs.tool;
    let chosen = options(tool)
        .iter()
        .position(|(v, _)| *v == style.variant)
        .unwrap_or_default();
    let (panel, focus) = match controls.panel {
        Panel::Closed => (0, 0),
        Panel::Styles(i) => (1, i as i32),
        Panel::Custom { .. } => (2, 0),
        Panel::Sample => (3, 0),
    };
    let (rgb, digits) = match controls.panel {
        Panel::Custom { rgb, digits } => (rgb, digits),
        _ => (style.colour.rgb(), 0),
    };
    let [r, g, b] = rgb;
    let hex = if matches!(digits, 0 | 6) {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        let value = u32::from_be_bytes([0, r, g, b]);
        format!("#{value:0width$X}", width = usize::from(digits))
    };
    let edge = match style.edge {
        _ if !has_edge(tool, style) => -1,
        Edge::Auto => 0,
        Edge::On => 1,
        Edge::Off => 2,
    };
    BarState {
        tool: values.tool.into(),
        colour: values.colour,
        custom: matches!(style.colour, Colour::Custom(_)),
        stroke: values.stroke,
        pixelate: values.pixelate,
        blur: values.blur,
        cell: values.cell,
        can_undo: values.can_undo,
        can_redo: values.can_redo,
        style: chosen as i32,
        styles: model(tiles(tool, style)),
        panel,
        focus,
        edge,
        red: r.into(),
        green: g.into(),
        blue: b.into(),
        mixed: Color::from_rgb_u8(r, g, b),
        hex: hex.into(),
        hex_whole: matches!(digits, 0 | 6),
        recent: model(
            prefs
                .recent
                .iter()
                .flatten()
                .map(|&[r, g, b]| Color::from_rgb_u8(r, g, b))
                .collect(),
        ),
    }
}
