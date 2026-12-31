//! The interface to whatever turns text into pixels (GDI, in `tt-win`).

/// One text as coverage: 0 leaves the picture, 255 paints the text colour. Rows from the top,
/// `width * height` bytes. `Debug` prints the size only.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct TextMask {
    width: u32,
    height: u32,
    coverage: Vec<u8>,
}

impl TextMask {
    /// `None` when the length of `coverage` is not `width * height`.
    pub fn new(width: u32, height: u32, coverage: Vec<u8>) -> Option<Self> {
        let length = u64::from(width) * u64::from(height);
        (usize::try_from(length) == Ok(coverage.len())).then_some(Self {
            width,
            height,
            coverage,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn coverage(&self) -> &[u8] {
        &self.coverage
    }
}

impl std::fmt::Debug for TextMask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TextMask({}x{})", self.width, self.height)
    }
}

/// Renders text in the editor's font (Segoe UI semibold, grayscale anti-alias). `px` is the em
/// height in pixels; `\n` starts a new line. The mask's top left is the top left of the first line
/// box, so its size is the size of the text. `None` when the system could not render it; an empty
/// mask is a valid answer for text without visible characters.
pub trait TextRaster {
    fn rasterise(&mut self, text: &str, px: u32) -> Option<TextMask>;
}
