//! Where the marks of high CPU and memory go, and their pictures.

use slint::{Image, Rgb8Pixel};

use crate::graph::timeline::{self, Shape};
use crate::record::view_model::{Column, Series};

/// Marks of one kind closer than this, in logical pixels, are one.
const MARK_APART: f32 = 14.0;
const MARK: f32 = 10.0;

/// The columns where a mark goes: the highest of each run of marked columns.
fn marked(columns: &[Column], high: fn(&Column) -> bool, series: Series, apart: f32) -> Vec<f32> {
    let weight = |at: usize| columns[at].level(series).map_or(0.0, |l| l.highest);
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (at, _) in columns.iter().enumerate().filter(|(_, c)| high(c)) {
        match runs.last_mut() {
            Some((last, best)) if at - *last <= 1 => {
                *last = at;
                if weight(at) > weight(*best) {
                    *best = at;
                }
            }
            _ => runs.push((at, at)),
        }
    }
    let mut places: Vec<f32> = Vec::new();
    for (_, best) in runs {
        let x = best as f32 + 0.5;
        if places.last().is_none_or(|before| x - before >= apart) {
            places.push(x);
        }
    }
    places
}

pub(super) fn lane(columns: &[Column], scale: f32, ink: Rgb8Pixel) -> Image {
    let apart = MARK_APART * scale;
    let cpu = marked(columns, |c| c.marks.high_cpu, Series::Cpu, apart);
    let memory = marked(columns, |c| c.marks.high_memory, Series::Memory, apart);
    let mut places: Vec<(f32, Shape)> = cpu.iter().map(|&x| (x, Shape::Triangle)).collect();
    for x in memory {
        // beside a triangle at the same place
        let near = cpu.iter().any(|&other| (other - x).abs() < MARK * scale);
        let x = if near { x + MARK * scale } else { x };
        places.push((x, Shape::Diamond));
    }
    let height = (MARK * scale).round() as u32;
    timeline::marks(&places, columns.len() as u32, height, ink)
        .map(Image::from_rgba8)
        .unwrap_or_default()
}

/// One mark on its own, for the legend and the moment panel.
pub(super) fn glyph(shape: Shape, scale: f32, ink: Rgb8Pixel) -> Image {
    let side = (MARK * scale).round() as u32;
    timeline::marks(&[(side as f32 / 2.0, shape)], side, side, ink)
        .map(Image::from_rgba8)
        .unwrap_or_default()
}
