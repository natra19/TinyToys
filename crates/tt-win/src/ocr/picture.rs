//! Preparing pixels for an engine: cut, flattened on white, doubled.

use tt_core::capture::Picture;

/// Opaque BGRA pixels, rows from the top.
pub(super) struct Pixels {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// The part of `picture` at `(left, top)`, over white; `scale` 2 doubles it (bilinear).
pub(super) fn cut(
    picture: &Picture,
    (left, top): (u32, u32),
    (width, height): (u32, u32),
    scale: u32,
) -> Pixels {
    let source = picture.bgra();
    let stride = picture.width() as usize * 4;
    let flat = |x: u32, y: u32| -> [u32; 3] {
        let at = y as usize * stride + x as usize * 4;
        let alpha = u32::from(source[at + 3]);
        [0, 1, 2].map(|c| (u32::from(source[at + c]) * alpha + 255 * (255 - alpha)) / 255)
    };
    let (out_width, out_height) = (width * scale, height * scale);
    let mut bgra = Vec::with_capacity(out_width as usize * out_height as usize * 4);
    // For a doubled picture: the nearer source pixel weighs 3, its neighbour 1.
    let pair = |at: u32, len: u32| -> (u32, u32) {
        let near = at / scale;
        let far = match (scale, at % scale) {
            (1, _) => near,
            (_, 0) => near.saturating_sub(1),
            _ => (near + 1).min(len - 1),
        };
        (near, far)
    };
    for y in 0..out_height {
        let (near_y, far_y) = pair(y, height);
        for x in 0..out_width {
            let (near_x, far_x) = pair(x, width);
            let pixel = if scale == 1 {
                flat(left + x, top + y)
            } else {
                let a = flat(left + near_x, top + near_y);
                let b = flat(left + far_x, top + near_y);
                let c = flat(left + near_x, top + far_y);
                let d = flat(left + far_x, top + far_y);
                [0, 1, 2].map(|i| (9 * a[i] + 3 * b[i] + 3 * c[i] + d[i] + 8) / 16)
            };
            bgra.extend_from_slice(&[pixel[0] as u8, pixel[1] as u8, pixel[2] as u8, 255]);
        }
    }
    Pixels {
        width: out_width,
        height: out_height,
        bgra,
    }
}

impl Pixels {
    /// White space added right and below until both sides are at least `side`.
    pub fn at_least(self, side: u32) -> Self {
        if self.width >= side && self.height >= side {
            return self;
        }
        let (width, height) = (self.width.max(side), self.height.max(side));
        let mut bgra = vec![255; width as usize * height as usize * 4];
        let rows = self.bgra.chunks_exact((self.width as usize * 4).max(4));
        for (into, row) in bgra.chunks_exact_mut(width as usize * 4).zip(rows) {
            into[..row.len()].copy_from_slice(row);
        }
        Self {
            width,
            height,
            bgra,
        }
    }

    /// Every channel replaced by the brightness. The coloured edges of ClearType text make
    /// Tesseract miss whole lines.
    pub fn grey(mut self) -> Self {
        for pixel in self.bgra.as_chunks_mut::<4>().0 {
            let [blue, green, red] = [pixel[0], pixel[1], pixel[2]].map(u32::from);
            pixel[..3].fill(((red * 77 + green * 150 + blue * 29) >> 8) as u8);
        }
        self
    }

    /// A 24-bit bottom-up BMP, which Leptonica reads.
    pub fn to_bmp(&self) -> Vec<u8> {
        const HEADERS: u32 = 54;
        let stride = (self.width * 3).next_multiple_of(4);
        let image = stride * self.height;
        let mut out = Vec::with_capacity((HEADERS + image) as usize);
        out.extend_from_slice(b"BM");
        for value in [HEADERS + image, 0, HEADERS, 40, self.width, self.height] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        // Uncompressed; 3780 pixels per metre is 96 per inch.
        for value in [0, image, 3780, 3780, 0, 0] {
            out.extend_from_slice(&u32::to_le_bytes(value));
        }
        for row in self
            .bgra
            .chunks_exact((self.width as usize * 4).max(4))
            .rev()
        {
            let end = out.len() + stride as usize;
            for pixel in row.as_chunks::<4>().0 {
                out.extend_from_slice(&pixel[..3]);
            }
            out.resize(end, 0);
        }
        out
    }
}
