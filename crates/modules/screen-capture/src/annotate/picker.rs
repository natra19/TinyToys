//! The style and colour choosers of the drawing bar: what is open, and what a pick or a key
//! does. Shared by the overlay and the preview.

use tt_core::capture::document::{Colour, Edge, HideStyle, Shape, Style, Variant};
use tt_core::capture::{Point, Rect};

use super::{Editor, Prefs, Tool};
use crate::flow::{Action, Key};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pick {
    /// Opens or closes the styles of the tool.
    Styles,
    Choose(usize),
    /// Automatic, on, off.
    Edge,
    Custom,
    /// One of red, green and blue of the colour being mixed.
    Channel(usize, u8),
    Apply,
    /// The next click on the picture takes its colour.
    Sample,
    Recent(usize),
    Close,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Panel {
    #[default]
    Closed,
    /// The index the arrow keys are on.
    Styles(usize),
    /// `digits` of a HEX value typed so far; 0 when none was.
    Custom {
        rgb: [u8; 3],
        digits: u8,
    },
    Sample,
}

/// The styles a tool offers, the first being its start.
pub(crate) fn options(tool: Tool) -> &'static [(Variant, &'static str)] {
    use Variant::{Both, Curve, Dashed, Hand, Marker, Outline, Plain, Plate, Rounded, Sketch};
    use Variant::{Taper, Tint};
    match tool {
        Tool::Arrow => &[
            (Plain, "Plain"),
            (Taper, "Taper"),
            (Both, "Both ends"),
            (Curve, "Curve"),
            (Dashed, "Dashed"),
            (Sketch, "Sketch"),
        ],
        Tool::Box => &[
            (Plain, "Outline"),
            (Rounded, "Rounded"),
            (Tint, "Tint"),
            (Dashed, "Dashed"),
            (Sketch, "Sketch"),
        ],
        Tool::Ellipse => &[
            (Plain, "Outline"),
            (Tint, "Tint"),
            (Dashed, "Dashed"),
            (Sketch, "Sketch"),
        ],
        Tool::Line => &[
            (Plain, "Solid"),
            (Dashed, "Dashed"),
            (Marker, "Marker"),
            (Sketch, "Sketch"),
        ],
        Tool::Text => &[
            (Plain, "Plain"),
            (Plate, "Plate"),
            (Outline, "Outline"),
            (Hand, "Hand"),
        ],
        // the hide modes have their own buttons in the bar
        _ => &[],
    }
}

/// Whether a contrasting edge can be drawn around this style.
pub(crate) fn has_edge(tool: Tool, style: Style) -> bool {
    match tool {
        Tool::Arrow | Tool::Box | Tool::Ellipse | Tool::Pen => true,
        Tool::Line => style.variant != Variant::Marker,
        Tool::Text => matches!(style.variant, Variant::Plain | Variant::Hand),
        _ => false,
    }
}

impl Editor {
    /// The bar shows the selected shape's choices, else those of the next shape.
    pub(super) fn displayed(&self) -> Prefs {
        let mut prefs = self.prefs;
        let Some(annotation) = self.shown_shape() else {
            return prefs;
        };
        prefs.style = annotation.style;
        prefs.tool = match annotation.shape {
            Shape::Arrow { .. } => Tool::Arrow,
            Shape::Box(_) => Tool::Box,
            Shape::Ellipse(_) => Tool::Ellipse,
            Shape::Line { .. } => Tool::Line,
            Shape::Pen(_) => Tool::Pen,
            Shape::Number { .. } => Tool::Number,
            Shape::Highlight(_) => Tool::Highlight,
            Shape::Text { .. } => Tool::Text,
            Shape::Hide { style, .. } => {
                prefs.take_hide(style);
                Tool::Hide
            }
        };
        prefs
    }

    /// The selected hidden area changes, else the next one.
    pub(super) fn set_hide(&mut self, style: HideStyle) {
        if let Some(annotation) = self.selected.and_then(|id| self.document.get(id))
            && let Shape::Hide { area, .. } = annotation.shape
        {
            let id = annotation.id;
            self.document.set_shape(id, Shape::Hide { area, style });
            return;
        }
        self.prefs.take_hide(style);
    }

    fn custom(&mut self, rgb: [u8; 3]) {
        let list = &mut self.prefs.recent;
        let end = list
            .iter()
            .position(|v| *v == Some(rgb))
            .unwrap_or(list.len() - 1);
        list[..=end].rotate_right(1);
        list[0] = Some(rgb);
        self.restyle(|s| s.colour = Colour::Custom(rgb));
    }

    pub(super) fn pick(&mut self, pick: Pick) {
        let shown = self.displayed();
        let options = options(shown.tool);
        let previous = std::mem::take(&mut self.panel);
        match pick {
            Pick::Styles if !options.is_empty() && !matches!(previous, Panel::Styles(_)) => {
                let chosen = options.iter().position(|(v, _)| *v == shown.style.variant);
                self.panel = Panel::Styles(chosen.unwrap_or_default());
            }
            Pick::Choose(i) if shown.tool == Tool::Hide => self.set_hide(match i {
                1 => HideStyle::Pixelate { cell: shown.cell },
                2 => HideStyle::Blur { sigma: shown.sigma },
                _ => HideStyle::Solid,
            }),
            Pick::Choose(i) => {
                if let Some(&(variant, _)) = options.get(i) {
                    self.restyle(|s| s.variant = variant);
                }
            }
            Pick::Edge => {
                self.restyle(|s| {
                    s.edge = match s.edge {
                        Edge::Auto => Edge::On,
                        Edge::On => Edge::Off,
                        Edge::Off => Edge::Auto,
                    };
                });
                self.panel = previous;
            }
            Pick::Custom if !matches!(previous, Panel::Custom { .. }) => {
                self.panel = Panel::Custom {
                    rgb: shown.style.colour.rgb(),
                    digits: 0,
                };
            }
            Pick::Channel(i, value) => {
                if let Panel::Custom { mut rgb, .. } = previous {
                    if let Some(channel) = rgb.get_mut(i) {
                        *channel = value;
                    }
                    self.panel = Panel::Custom { rgb, digits: 0 };
                }
            }
            Pick::Apply => {
                if let Panel::Custom { rgb, digits } = previous {
                    if matches!(digits, 0 | 6) {
                        self.custom(rgb);
                    } else {
                        self.panel = previous;
                    }
                }
            }
            Pick::Sample => self.panel = Panel::Sample,
            Pick::Recent(i) => {
                if let Some(Some(rgb)) = shown.recent.get(i) {
                    self.custom(*rgb);
                }
            }
            Pick::Styles | Pick::Custom | Pick::Close => {}
        }
    }

    /// A press on the picture while a chooser is open only ends it, or takes the colour there
    /// as it is seen, hidden areas included. `false` when none was open.
    pub(super) fn panel_press(&mut self, p: Point) -> bool {
        match std::mem::take(&mut self.panel) {
            Panel::Closed => return false,
            Panel::Sample => {
                let (scene, text) = self.scene();
                if let Ok(pixel) = crate::render::render(scene, Rect::spanning(p, p), text)
                    && let &[b, g, r, 255] = pixel.bgra()
                {
                    self.custom([r, g, b]);
                }
            }
            Panel::Styles(_) | Panel::Custom { .. } => {}
        }
        true
    }

    /// A key while a chooser is open; it takes all of them. `false` when none is open.
    pub(crate) fn panel_key(&mut self, key: Key) -> bool {
        if self.panel == Panel::Closed {
            return false;
        }
        if key == Key::Escape {
            self.panel = Panel::Closed;
            return true;
        }
        match self.panel {
            Panel::Closed | Panel::Sample => {}
            Panel::Styles(i) => {
                let len = options(self.displayed().tool).len() as i32;
                let columns = if len == 4 { 2 } else { 3 };
                let by = match key {
                    Key::Enter => {
                        self.command(Action::Pick(Pick::Choose(i)));
                        return true;
                    }
                    Key::Char('F') => {
                        self.panel = Panel::Closed;
                        return true;
                    }
                    Key::Up => -columns,
                    Key::Down => columns,
                    Key::Left => -1,
                    Key::Right | Key::Tab => 1,
                    _ => return true,
                };
                if len > 0 {
                    self.panel = Panel::Styles((i as i32 + by).rem_euclid(len) as usize);
                }
            }
            Panel::Custom { rgb, digits } => {
                let value = u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]);
                match key {
                    Key::Enter => self.pick(Pick::Apply),
                    Key::Delete => {
                        let [_, r, g, b] = (value >> 4).to_be_bytes();
                        self.panel = Panel::Custom {
                            rgb: [r, g, b],
                            digits: digits.saturating_sub(1),
                        };
                    }
                    Key::Char(c) => {
                        if let Some(digit) = c.to_digit(16) {
                            let at = digits % 6;
                            let kept = if at == 0 { 0 } else { value };
                            let [_, r, g, b] = (kept * 16 + digit).to_be_bytes();
                            self.panel = Panel::Custom {
                                rgb: [r, g, b],
                                digits: at + 1,
                            };
                        }
                    }
                    _ => {}
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests;
