//! Scaling the flattened picture for an output, row by row, so that a long picture is never held
//! twice. Smaller: each pixel is the average of the area it stands for. Larger: a Catmull-Rom
//! cubic. Both work on premultiplied colour, so transparent pixels lend none.
//!
//! It only ever sees flattened pixels: what was hidden is gone before the first row arrives.

use std::collections::VecDeque;

use tt_core::capture::picture::BYTES_PER_PIXEL;

use super::RenderError;

/// The source pixels one output pixel is made of, along one side.
struct Taps {
    first: usize,
    weights: Vec<f32>,
}

impl Taps {
    fn last(&self) -> usize {
        self.first + self.weights.len() - 1
    }
}

fn taps(from: u32, to: u32) -> Vec<Taps> {
    let ratio = f64::from(from) / f64::from(to.max(1));
    let most = from as usize - 1;
    (0..to)
        .map(|i| {
            if from == to {
                return Taps {
                    first: i as usize,
                    weights: vec![1.0],
                };
            }
            if to < from {
                area(f64::from(i) * ratio, f64::from(i + 1) * ratio, most)
            } else {
                cubic((f64::from(i) + 0.5) * ratio - 0.5, most)
            }
        })
        .collect()
}

/// The source pixels in `from..to`, each by the share of it that lies inside.
fn area(from: f64, to: f64, most: usize) -> Taps {
    let first = (from.floor() as usize).min(most);
    let end = (to.ceil() as usize).clamp(first + 1, most + 1);
    let mut weights: Vec<f32> = (first..end)
        .map(|at| (to.min(at as f64 + 1.0) - from.max(at as f64)).max(0.0) as f32)
        .collect();
    let sum: f32 = weights.iter().sum();
    for weight in &mut weights {
        *weight /= sum;
    }
    Taps { first, weights }
}

/// The four pixels around `centre`; those past an edge count as the edge.
fn cubic(centre: f64, most: usize) -> Taps {
    let base = centre.floor();
    let t = (centre - base) as f32;
    let (t2, t3) = (t * t, t * t * t);
    let of_four = [
        (-t3 + 2.0 * t2 - t) / 2.0,
        (3.0 * t3 - 5.0 * t2 + 2.0) / 2.0,
        (-3.0 * t3 + 4.0 * t2 + t) / 2.0,
        (t3 - t2) / 2.0,
    ];
    let place = |i: usize| (base as i64 + i as i64 - 1).clamp(0, most as i64) as usize;
    let first = place(0);
    let mut weights = vec![0.0; place(3) - first + 1];
    for (i, weight) in of_four.into_iter().enumerate() {
        weights[place(i) - first] += weight;
    }
    Taps { first, weights }
}

fn add(total: &mut [f32], row: &[f32], weight: f32) {
    for (total, value) in total.iter_mut().zip(row) {
        *total += value * weight;
    }
}

/// Takes the rows of the source, top first, and hands out those of the output.
pub(super) struct Resizer {
    across: Vec<Taps>,
    down: Vec<Taps>,
    /// Source rows taken so far.
    taken: usize,
    /// The next output row to start (smaller) or to hand out (larger).
    next: usize,
    /// Larger: the source rows still needed, scaled across. Smaller: the totals of the output
    /// rows under way. `first` is the row of the front one.
    rows: VecDeque<Vec<f32>>,
    first: usize,
    /// Fewer rows out than in: each source row is added where it belongs at once.
    smaller: bool,
}

impl Resizer {
    pub(super) fn new(from: (u32, u32), to: (u32, u32)) -> Result<Self, RenderError> {
        if from.0 == 0 || from.1 == 0 || to.0 == 0 || to.1 == 0 {
            return Err(RenderError::Empty);
        }
        Ok(Self {
            across: taps(from.0, to.0),
            down: taps(from.1, to.1),
            taken: 0,
            next: 0,
            rows: VecDeque::new(),
            first: 0,
            smaller: to.1 < from.1,
        })
    }

    /// One source row scaled across, premultiplied.
    fn narrowed(&self, row: &[u8]) -> Vec<f32> {
        let (pixels, _) = row.as_chunks::<BYTES_PER_PIXEL>();
        let mut out = vec![0.0; self.across.len() * BYTES_PER_PIXEL];
        let (to, _) = out.as_chunks_mut::<BYTES_PER_PIXEL>();
        for (to, taps) in to.iter_mut().zip(&self.across) {
            for (pixel, &weight) in pixels[taps.first..].iter().zip(&taps.weights) {
                let alpha = f32::from(pixel[3]);
                for (total, &channel) in to.iter_mut().zip(&pixel[..3]) {
                    *total += f32::from(channel) * alpha / 255.0 * weight;
                }
                to[3] += alpha * weight;
            }
        }
        out
    }

    /// Takes one source row of straight BGRA; `out` gets every output row it completes.
    pub(super) fn push(&mut self, row: &[u8], out: &mut impl FnMut(&[u8])) {
        let narrowed = self.narrowed(row);
        let at = self.taken;
        self.taken += 1;
        let width = narrowed.len();
        if self.smaller {
            while self.down.get(self.next).is_some_and(|t| t.first <= at) {
                self.rows.push_back(vec![0.0; width]);
                self.next += 1;
            }
            for (i, total) in self.rows.iter_mut().enumerate() {
                let taps = &self.down[self.first + i];
                if let Some(&weight) = at.checked_sub(taps.first).and_then(|k| taps.weights.get(k))
                {
                    add(total, &narrowed, weight);
                }
            }
            while self.first < self.next && self.down[self.first].last() <= at {
                if let Some(total) = self.rows.pop_front() {
                    out(&straight(&total));
                }
                self.first += 1;
            }
        } else {
            self.rows.push_back(narrowed);
            while self.down.get(self.next).is_some_and(|t| t.last() <= at) {
                let taps = &self.down[self.next];
                let mut total = vec![0.0; width];
                for (k, &weight) in taps.weights.iter().enumerate() {
                    add(&mut total, &self.rows[taps.first + k - self.first], weight);
                }
                out(&straight(&total));
                self.next += 1;
            }
            let keep = self.down.get(self.next).map_or(at + 1, |t| t.first);
            while self.first < keep && self.rows.pop_front().is_some() {
                self.first += 1;
            }
        }
    }
}

/// Premultiplied totals as straight BGRA.
fn straight(total: &[f32]) -> Vec<u8> {
    let byte = |value: f32| (value + 0.5).clamp(0.0, 255.0) as u8;
    let mut out = Vec::with_capacity(total.len());
    for &[b, g, r, a] in total.as_chunks::<BYTES_PER_PIXEL>().0 {
        let alpha = byte(a);
        if alpha == 0 {
            out.extend_from_slice(&[0; 4]);
        } else {
            let colour = |c: f32| byte(c * 255.0 / a);
            out.extend_from_slice(&[colour(b), colour(g), colour(r), alpha]);
        }
    }
    out
}

#[cfg(test)]
mod tests;
