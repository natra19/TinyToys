//! Colours, widths and the sizes that follow from them.

use crate::capture::geometry::scale_px;

/// Smallest pixelate cell at 100 %.
pub const MIN_CELL: u32 = 12;
/// Largest pixelate cell at 100 %.
pub const MAX_CELL: u32 = 96;

/// The ink colours of the editor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Colour {
    #[default]
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Black,
    Lime,
    Cyan,
    Violet,
    Pink,
    White,
    Custom([u8; 3]),
}

impl Colour {
    /// sRGB red, green, blue.
    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::Red => [255, 41, 75],
            Self::Orange => [255, 121, 0],
            Self::Yellow => [255, 218, 0],
            Self::Green => [0, 198, 106],
            Self::Blue => [23, 107, 255],
            Self::Black => [16, 18, 24],
            Self::Lime => [161, 237, 0],
            Self::Cyan => [0, 217, 236],
            Self::Violet => [137, 69, 255],
            Self::Pink => [255, 50, 178],
            Self::White => [255, 255, 255],
            Self::Custom(rgb) => rgb,
        }
    }

    pub fn luminance(self) -> f32 {
        let [r, g, b] = self.rgb().map(|v| {
            let n = f32::from(v) / 255.;
            if n <= 0.04045 {
                n / 12.92
            } else {
                ((n + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    pub fn on_rgb(self) -> [u8; 3] {
        if self.luminance() > 0.179 {
            [0; 3]
        } else {
            [255; 3]
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Variant {
    #[default]
    Plain,
    Taper,
    Both,
    Curve,
    Dashed,
    Sketch,
    Rounded,
    Tint,
    Marker,
    Plate,
    Outline,
    Hand,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Edge {
    #[default]
    Auto,
    On,
    Off,
}

/// The three width steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Width {
    Thin,
    #[default]
    Medium,
    Thick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub colour: Colour,
    pub width: Width,
    pub variant: Variant,
    pub edge: Edge,
    /// Signed percentage of chord length at the middle of a curved arrow.
    pub bend: i16,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            colour: Colour::Red,
            width: Width::Medium,
            variant: Variant::Plain,
            edge: Edge::Auto,
            bend: -20,
        }
    }
}

/// Only Solid is recommended for secrets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HideStyle {
    #[default]
    Solid,
    Blur {
        sigma: u32,
    },
    /// A mosaic of shades of the mean colour of the whole area; `cell` is the side at 100 %.
    Pixelate {
        cell: u32,
    },
}

impl HideStyle {
    /// The cell side in picture pixels; `None` for a solid fill.
    pub fn cell_px(self, scale: u32) -> Option<u32> {
        match self {
            Self::Solid | Self::Blur { .. } => None,
            Self::Pixelate { cell } => Some(scale_px(cell.clamp(MIN_CELL, MAX_CELL), scale)),
        }
    }
}

/// The sizes of the drawn shapes in picture pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Metrics {
    /// Stroke of a box, an ellipse, a line and an arrow's shaft.
    pub outline: u32,
    pub corner_radius: u32,
    /// Stroke of a pen path, and the measure that bounds are padded by.
    pub line: u32,
    pub head_length: u32,
    /// Half the width of an arrow head.
    pub head_half: u32,
    pub badge_radius: u32,
    /// White ring around a badge, centred on its radius.
    pub badge_ring: u32,
    /// Text height of the figure on a badge.
    pub digit_px: u32,
    /// Text height of a text shape.
    pub text_px: u32,
}

impl Metrics {
    pub fn new(width: Width, scale: u32) -> Self {
        let step = match width {
            Width::Thin => 0,
            Width::Medium => 1,
            Width::Thick => 2,
        };
        let px = |sizes: [u32; 3]| scale_px(sizes[step], scale);
        Self {
            outline: px([2, 4, 7]),
            corner_radius: scale_px(4, scale),
            line: px([3, 5, 8]),
            head_length: px([14, 20, 30]),
            head_half: px([7, 10, 15]),
            badge_radius: px([10, 13, 17]),
            badge_ring: scale_px(2, scale),
            digit_px: px([11, 14, 18]),
            text_px: px([18, 26, 38]),
        }
    }
}
