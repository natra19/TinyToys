//! An arrangement with its colours and graph pictures: what the surface draws.

use std::cell::OnceCell;

use slint::Image;
use tt_core::settings::OverlayBackground;

use super::arrange::{Cell, Measure, RADIUS, arrange};
use super::content::{Content, Field};
use super::plot::{PlotSpec, render_image};
use crate::ui::TextProbe;

const PANEL: [u8; 3] = [0x14, 0x16, 0x1A];
const FAINT_ALPHA: u8 = 87; // 34 %

/// What Windows asks of the drawing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Surroundings {
    /// High contrast: the system's window and text colours.
    pub contrast: Option<([u8; 3], [u8; 3])>,
    /// A clear window cannot be had: transparency effects are off, or Windows refused.
    pub solid: bool,
}

impl Surroundings {
    /// The background really drawn; the stored choice stays.
    pub fn background(self, chosen: OverlayBackground) -> OverlayBackground {
        if self.solid || self.contrast.is_some() {
            OverlayBackground::Panel
        } else {
            chosen
        }
    }
}

/// Red, green, blue, alpha.
pub type Color = [u8; 4];

#[derive(Clone, Debug)]
pub struct SceneItem {
    pub id: &'static str,
    pub spoken: String,
    pub value: String,
    pub color: Color,
    pub cell: Cell,
    pub plot: Option<Image>,
    pub plot_spoken: String,
}

#[derive(Clone, Debug)]
pub struct Scene {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub radius: f32,
    pub panel: Color,
    pub text: Color,
    pub outlined: bool,
    pub spoken: String,
    pub items: Vec<SceneItem>,
}

thread_local! {
    // leaked: a component must not be dropped while its thread goes away
    static PROBE: OnceCell<Option<&'static TextProbe>> = const { OnceCell::new() };
}

/// The width of `text` in the overlay's font, by a component that is never shown.
pub fn measure_text(text: &str, size: f32) -> f32 {
    PROBE.with(|probe| {
        let probe = probe.get_or_init(|| {
            TextProbe::new()
                .inspect_err(|error| tracing::warn!(%error, "overlay text not measured"))
                .ok()
                .map(|probe| &*Box::leak(Box::new(probe)))
        });
        match probe {
            Some(probe) => {
                probe.set_text(text.into());
                probe.set_size(size);
                probe.get_text_width()
            }
            // about what Segoe UI takes
            None => text.chars().count() as f32 * size * 0.58,
        }
    })
}

fn opaque([r, g, b]: [u8; 3]) -> Color {
    [r, g, b, 255]
}

fn item(content: &Content, field: &Field, cell: Cell, looks: Looks) -> SceneItem {
    let color = looks
        .surroundings
        .contrast
        .map_or(field.accent_rgb, |(_, text)| text);
    let plot = cell.plot.map(|(_, _, width, height)| {
        let text = looks.surroundings.contrast.map(|(_, text)| text);
        render_image(PlotSpec {
            points: &field.history,
            ceiling: field.ceiling,
            style: content.graph_style,
            color,
            outlined: looks.outlined,
            baseline: !looks.outlined,
            high_contrast: text.is_some(),
            hc_text: text.unwrap_or([255; 3]),
            logical_width: width as u32,
            logical_height: height as u32,
            scale: looks.pixels,
        })
    });
    SceneItem {
        id: field.id,
        spoken: field.spoken.clone(),
        value: field.value.clone(),
        color: opaque(color),
        cell,
        plot,
        plot_spoken: field.graph_spoken.clone(),
    }
}

#[derive(Clone, Copy)]
struct Looks {
    surroundings: Surroundings,
    outlined: bool,
    pixels: f32,
}

/// What to draw for `content`; graphs are rendered at `pixels` physical pixels per logical one.
pub fn compose_scene(
    content: &Content,
    surroundings: Surroundings,
    pixels: f32,
    measure: Measure,
) -> Scene {
    let arrangement = arrange(content, measure);
    let background = surroundings.background(content.background);
    let outlined = background != OverlayBackground::Panel;
    let looks = Looks {
        surroundings,
        outlined,
        pixels,
    };
    let items = arrangement
        .cells
        .into_iter()
        .filter_map(|cell| {
            let field = content.fields.get(cell.field)?;
            Some(item(content, field, cell, looks))
        })
        .collect();
    let [r, g, b] = PANEL;
    let (panel, text) = match surroundings.contrast {
        Some((window, text)) => (opaque(window), opaque(text)),
        None => {
            let alpha = match background {
                OverlayBackground::Panel => 255,
                OverlayBackground::Faint => FAINT_ALPHA,
                OverlayBackground::None => 0,
            };
            ([r, g, b, alpha], [255; 4])
        }
    };
    Scene {
        width: arrangement.width,
        height: arrangement.height,
        scale: arrangement.scale,
        radius: RADIUS,
        panel,
        text,
        outlined,
        spoken: content.accessible.clone(),
        items,
    }
}

/// Turns a [`Scene`] into the `OverlaySurfaceData` and `OverlayItem`s of the crate that
/// calls it, each of which compiles `overlay/surface.slint` for itself. Both types must be
/// in scope.
#[macro_export]
macro_rules! overlay_surface {
    ($scene:expr) => {{
        let scene: &$crate::overlay::Scene = $scene;
        let color = |[r, g, b, a]: $crate::overlay::Color| ::slint::Color::from_argb_u8(a, r, g, b);
        let data = OverlaySurfaceData {
            width: scene.width,
            height: scene.height,
            panel: color(scene.panel),
            radius: scene.radius,
            text: color(scene.text),
            outlined: scene.outlined,
            spoken: scene.spoken.as_str().into(),
        };
        let items: Vec<OverlayItem> = scene
            .items
            .iter()
            .map(|item| {
                let cell = &item.cell;
                let (plot_x, plot_y, plot_width, plot_height) = cell.plot.unwrap_or_default();
                OverlayItem {
                    id: item.id.into(),
                    spoken: item.spoken.as_str().into(),
                    x: cell.x,
                    y: cell.y,
                    width: cell.width,
                    height: cell.height,
                    label: cell.label.as_str().into(),
                    label_x: cell.label_x,
                    label_width: cell.label_width,
                    label_size: cell.label_size,
                    icon: cell.icon,
                    value: item.value.as_str().into(),
                    value_x: cell.value_x,
                    value_width: cell.value_width,
                    value_size: cell.value_size,
                    value_right: cell.value_right,
                    color: color(item.color),
                    graph: item.plot.is_some(),
                    plot: item.plot.clone().unwrap_or_default(),
                    plot_x,
                    plot_y,
                    plot_width,
                    plot_height,
                    plot_spoken: item.plot_spoken.as_str().into(),
                }
            })
            .collect();
        (data, items)
    }};
}
