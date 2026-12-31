//! A decoded NV12 picture into scaled, upright RGBA.

/// Where the picture is in the decoder's buffer and what its values mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Layout {
    /// Bytes in a row, and rows before the chroma plane.
    pub(super) stride: usize,
    pub(super) rows: usize,
    /// The part that is shown: left, top, width, height.
    pub(super) area: (usize, usize, usize, usize),
    /// BT.709, else BT.601.
    pub(super) bt709: bool,
    /// 0 to 255, else 16 to 235.
    pub(super) full_range: bool,
    /// Quarter turns clockwise to stand upright.
    pub(super) turns: u32,
}

impl Layout {
    /// Whether a buffer of `length` bytes holds all of the picture.
    fn fits(&self, length: usize) -> bool {
        let (left, top, width, height) = self.area;
        width > 0
            && height > 0
            && left + width <= self.stride
            && top + height <= self.rows
            // The chroma pair of the last column and row.
            && (left + width - 1) / 2 * 2 + 1 < self.stride
            && self
                .stride
                .checked_mul(self.rows + (top + height).div_ceil(2))
                .is_some_and(|needed| needed <= length)
    }

    /// Size of the picture as shown, before scaling.
    pub(super) fn upright(&self) -> (u32, u32) {
        let (_, _, width, height) = self.area;
        let (width, height) = (width as u32, height as u32);
        if self.turns % 2 == 1 {
            (height, width)
        } else {
            (width, height)
        }
    }
}

/// `size` shrunk into `most`, in proportion; never enlarged, never empty.
pub(super) fn fit(size: (u32, u32), most: (u32, u32)) -> (u32, u32) {
    let (width, height) = (u64::from(size.0), u64::from(size.1));
    let (max_w, max_h) = (u64::from(most.0.max(1)), u64::from(most.1.max(1)));
    if width <= max_w && height <= max_h {
        return size;
    }
    let (num, den) = if width * max_h >= height * max_w {
        (max_w, width)
    } else {
        (max_h, height)
    };
    let scaled = |side: u64| (((side * num + den / 2) / den) as u32).max(1);
    (scaled(width), scaled(height))
}

/// The source pixels that make pixel `i` of `to` along an axis of `from`.
fn span(i: usize, from: usize, to: usize) -> std::ops::Range<usize> {
    let start = i * from / to;
    start..((i + 1) * from / to).max(start + 1)
}

/// The factors from YUV to RGB, in 1/65536.
struct Matrix {
    y_offset: i32,
    y: i32,
    red_v: i32,
    green_u: i32,
    green_v: i32,
    blue_u: i32,
}

impl Matrix {
    fn of(layout: &Layout) -> Self {
        let (red, blue) = if layout.bt709 {
            (0.2126, 0.0722)
        } else {
            (0.299, 0.114)
        };
        let green = 1.0 - red - blue;
        let (y_offset, y, chroma) = if layout.full_range {
            (0, 1.0, 1.0)
        } else {
            (16, 255.0 / 219.0, 255.0 / 224.0)
        };
        let fixed = |factor: f64| (factor * 65536.0).round() as i32;
        let (red_v, blue_u) = (2.0 * (1.0 - red), 2.0 * (1.0 - blue));
        Self {
            y_offset,
            y: fixed(y),
            red_v: fixed(chroma * red_v),
            green_u: fixed(chroma * blue_u * blue / green),
            green_v: fixed(chroma * red_v * red / green),
            blue_u: fixed(chroma * blue_u),
        }
    }

    fn rgb(&self, y: u32, u: u32, v: u32) -> [u8; 3] {
        let luma = (y as i32 - self.y_offset) * self.y + (1 << 15);
        let (u, v) = (u as i32 - 128, v as i32 - 128);
        [
            luma + self.red_v * v,
            luma - self.green_u * u - self.green_v * v,
            luma + self.blue_u * u,
        ]
        .map(|c| (c >> 16).clamp(0, 255) as u8)
    }
}

/// RGBA of the size `to`, which is at most [`Layout::upright`]. `None` when the buffer is too
/// short for the layout.
pub(super) fn rgba(data: &[u8], layout: &Layout, to: (u32, u32)) -> Option<Vec<u8>> {
    if !layout.fits(data.len()) {
        return None;
    }
    let (left, top, width, height) = layout.area;
    let (out_w, out_h) = (to.0 as usize, to.1 as usize);
    // The size before turning.
    let (flat_w, flat_h) = if layout.turns % 2 == 1 {
        (out_h, out_w)
    } else {
        (out_w, out_h)
    };
    if flat_w == 0 || flat_h == 0 || flat_w > width || flat_h > height {
        return None;
    }
    let matrix = Matrix::of(layout);
    let columns: Vec<_> = (0..flat_w).map(|x| span(x, width, flat_w)).collect();
    let mut out = vec![255; out_w * out_h * 4];
    for fy in 0..flat_h {
        let rows = span(fy, height, flat_h);
        for (fx, columns) in columns.iter().enumerate() {
            let (mut y_sum, mut u_sum, mut v_sum) = (0u32, 0u32, 0u32);
            for row in rows.clone() {
                let luma = (top + row) * layout.stride + left;
                let chroma = (layout.rows + (top + row) / 2) * layout.stride;
                for column in columns.clone() {
                    y_sum += u32::from(data[luma + column]);
                    let pair = chroma + (left + column) / 2 * 2;
                    u_sum += u32::from(data[pair]);
                    v_sum += u32::from(data[pair + 1]);
                }
            }
            let count = (rows.len() * columns.len()) as u32;
            // Divisions are the slow part, and most spans are one pixel.
            let mean = |sum: u32| match count {
                1 => sum,
                _ => (sum + count / 2) / count,
            };
            let colour = matrix.rgb(mean(y_sum), mean(u_sum), mean(v_sum));
            let (x, y) = match layout.turns % 4 {
                1 => (flat_h - 1 - fy, fx),
                2 => (flat_w - 1 - fx, flat_h - 1 - fy),
                3 => (fy, flat_w - 1 - fx),
                _ => (fx, fy),
            };
            let at = (y * out_w + x) * 4;
            out[at..at + 3].copy_from_slice(&colour);
        }
    }
    Some(out)
}
