//! Scaling a captured BGRA picture down to RGB by averaging the area each new pixel covers.

/// Weights of one row or column add up to this.
const ONE: u32 = 1 << 12;

/// Which pixels of one axis make a new one, and how much of each.
#[derive(Debug)]
struct Span {
    first: usize,
    weights: Vec<u32>,
}

/// `from` pixels onto `to`, `to <= from`.
fn spans(from: u32, to: u32) -> Vec<Span> {
    let (from, to) = (u64::from(from), u64::from(to));
    (0..to)
        .map(|i| {
            // In units of 1/to of a source pixel.
            let (start, end) = (i * from, (i + 1) * from);
            let (first, last) = (start / to, (end - 1) / to);
            // Rounded running sums, so that the weights add up to exactly `ONE`.
            let upto = |edge: u64| ((edge - start) * u64::from(ONE) + from / 2) / from;
            let weights = (first..=last)
                .map(|p| (upto(((p + 1) * to).min(end)) - upto((p * to).max(start))) as u32)
                .collect();
            Span {
                first: first as usize,
                weights,
            }
        })
        .collect()
}

/// Scales pictures of one size to another, smaller or equal.
#[derive(Debug)]
pub struct Scaler {
    from: (u32, u32),
    to: (u32, u32),
    columns: Vec<Span>,
    rows: Vec<Span>,
}

impl Scaler {
    /// Sides of `to` are limited to those of `from`.
    pub fn new(from: (u32, u32), to: (u32, u32)) -> Self {
        let to = (to.0.clamp(1, from.0.max(1)), to.1.clamp(1, from.1.max(1)));
        Self {
            from,
            to,
            columns: spans(from.0, to.0),
            rows: spans(from.1, to.1),
        }
    }

    pub fn size(&self) -> (u32, u32) {
        self.to
    }

    /// Bytes of one scaled picture.
    pub fn length(&self) -> usize {
        self.to.0 as usize * self.to.1 as usize * 3
    }

    /// `bgra` has rows without padding. `None` when it has not the size this was made for.
    pub fn scale(&self, bgra: &[u8]) -> Option<Vec<u8>> {
        let row = self.from.0 as usize * 4;
        if row == 0 || bgra.len() != row * self.from.1 as usize {
            return None;
        }
        let mut out = Vec::with_capacity(self.length());
        if self.from == self.to {
            for pixel in bgra.as_chunks::<4>().0 {
                out.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
            }
            return Some(out);
        }
        let width = self.to.0 as usize;
        // Sums of the current new row, and one source row already narrowed.
        let mut sums = vec![0u32; width * 3];
        let mut narrow = vec![0u32; width * 3];
        for span in &self.rows {
            sums.fill(0);
            for (offset, &weight) in span.weights.iter().enumerate() {
                let from = (span.first + offset) * row;
                self.narrow(&bgra[from..from + row], &mut narrow);
                for (sum, value) in sums.iter_mut().zip(&narrow) {
                    *sum += value * weight;
                }
            }
            out.extend(
                sums.iter()
                    .map(|&sum| ((sum + ONE * ONE / 2) / (ONE * ONE)) as u8),
            );
        }
        Some(out)
    }

    /// One source row to the new width, RGB times `ONE`.
    fn narrow(&self, row: &[u8], into: &mut [u32]) {
        let pixels = row.as_chunks::<4>().0;
        for (span, out) in self.columns.iter().zip(into.as_chunks_mut::<3>().0) {
            let mut sum = [0u32; 3];
            for (pixel, &weight) in pixels[span.first..].iter().zip(&span.weights) {
                sum[0] += u32::from(pixel[2]) * weight;
                sum[1] += u32::from(pixel[1]) * weight;
                sum[2] += u32::from(pixel[0]) * weight;
            }
            *out = sum;
        }
    }
}
