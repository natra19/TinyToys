//! Made-up pages, the views a screen would show of them, and the picture that is expected.

use std::time::Duration;

use super::super::{Extent, Options, Reading, Scrolling, Step, Stitched, Stitcher};
use crate::capture::picture::Picture;

pub(super) const WIDTH: usize = 320;
/// The view: with no header or footer the step cap is 100 px.
pub(super) const VIEW: usize = 400;
const LINE: usize = 20;

pub(super) struct Rng(pub(super) u64);

impl Rng {
    pub(super) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub(super) fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// Grey pixels, row major.
#[derive(Clone)]
pub(super) struct Sheet {
    pub(super) width: usize,
    pub(super) pixels: Vec<u8>,
}

impl Sheet {
    pub(super) fn white(width: usize, height: usize) -> Self {
        Self {
            width,
            pixels: vec![255; width * height],
        }
    }

    pub(super) fn height(&self) -> usize {
        self.pixels.len() / self.width
    }

    pub(super) fn row(&self, y: usize) -> &[u8] {
        &self.pixels[y * self.width..(y + 1) * self.width]
    }

    pub(super) fn fill(
        &mut self,
        x: std::ops::Range<usize>,
        y: std::ops::Range<usize>,
        shade: impl Fn(usize, usize) -> u8,
    ) {
        for row in y.start..y.end.min(self.height()) {
            for column in x.clone() {
                self.pixels[row * self.width + column] = shade(column, row);
            }
        }
    }

    /// Random marks in a line of text starting at row `top`.
    pub(super) fn words(&mut self, x: std::ops::Range<usize>, top: usize, seed: u64) {
        let mut rng = Rng(seed);
        let mut at = x.start;
        while at + 6 <= x.end {
            if rng.below(5) > 0 {
                let bits = rng.next();
                self.fill(at..at + 6, top + 4..top + 16, |cx, cy| {
                    let bit = ((cx - at) / 2 + (cy - top - 4) * 3) % 61;
                    if bits >> bit & 1 == 1 { 20 } else { 255 }
                });
            }
            at += 8;
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Kind {
    Text,
    BlankGaps,
    BlankHuge,
    /// The same table row all the way down.
    Rows,
    /// Log lines that differ in a short number only.
    Log,
    /// Equal cards that differ in a few characters.
    Cards,
    /// The same 600 px section twice in a row, inside other text.
    Sections,
}

pub(super) const KINDS: [Kind; 7] = [
    Kind::Text,
    Kind::BlankGaps,
    Kind::BlankHuge,
    Kind::Rows,
    Kind::Log,
    Kind::Cards,
    Kind::Sections,
];

pub(super) fn page(kind: Kind, height: usize, seed: u64) -> Sheet {
    let mut sheet = Sheet::white(WIDTH, height);
    let inner = 40..WIDTH - 40;
    for line in 0..height / LINE {
        let top = line * LINE;
        let unique = seed * 100_000 + line as u64;
        match kind {
            Kind::Text | Kind::Sections => sheet.words(inner.clone(), top, unique),
            Kind::BlankGaps if line % 20 >= 13 => {}
            Kind::BlankHuge if (30..105).contains(&line) => {}
            Kind::BlankGaps | Kind::BlankHuge => sheet.words(inner.clone(), top, unique),
            Kind::Rows => {
                sheet.words(inner.clone(), top, seed);
                sheet.fill(inner.clone(), top..top + 1, |_, _| 180);
            }
            Kind::Log => {
                sheet.words(inner.clone(), top, seed);
                sheet.words(40..72, top, unique);
            }
            Kind::Cards => {
                sheet.words(inner.clone(), top, seed + (line % 6) as u64);
                if line % 6 == 0 {
                    sheet.words(120..144, top, unique);
                }
            }
        }
    }
    if matches!(kind, Kind::Sections) && height >= 1800 {
        let section = sheet.pixels[400 * WIDTH..1000 * WIDTH].to_vec();
        sheet.pixels[1000 * WIDTH..1600 * WIDTH].copy_from_slice(&section);
    }
    sheet
}

/// What is drawn over, or inside, every view.
#[derive(Clone, Default)]
pub(super) struct Dress {
    pub(super) header: usize,
    /// The header once the page has scrolled: shrinking (> 0) or hiding (0).
    pub(super) header_after: Option<usize>,
    pub(super) footer: usize,
    pub(super) scroll_bar: bool,
    pub(super) side_bar: bool,
    /// View row of a floating button near the right edge.
    pub(super) button: Option<usize>,
    /// Document row of an animated box.
    pub(super) video: Option<usize>,
}

const BUTTON: usize = 48;
const BUTTON_X: usize = WIDTH - 100;
const SIDE: std::ops::Range<usize> = 0..96;

fn chrome(sheet: &mut Sheet, rows: std::ops::Range<usize>, seed: u64) {
    let top = rows.start;
    let mut band = Sheet::white(sheet.width, rows.len());
    for line in 0..rows.len() / LINE {
        band.words(8..sheet.width - 8, line * LINE, seed + line as u64);
    }
    sheet.fill(0..sheet.width, rows, |x, y| {
        band.pixels[(y - top) * WIDTH + x] / 2 + 60
    });
}

impl Dress {
    fn header_at(&self, offset: usize) -> usize {
        match self.header_after {
            Some(after) if offset > 0 => after,
            _ => self.header,
        }
    }

    fn side_bar(&self, sheet: &mut Sheet, rows: usize) {
        let mut bar = Sheet::white(WIDTH, VIEW);
        for line in 0..VIEW / LINE {
            bar.words(8..88, line * LINE, 77 + line as u64);
        }
        // Below the first view the bar goes on with its background.
        let bottom = VIEW - self.footer;
        sheet.fill(SIDE, 0..rows, |x, y| {
            if y < bottom {
                bar.pixels[y * WIDTH + x]
            } else {
                255
            }
        });
    }

    /// The view at `offset`; `tick` moves the animation.
    pub(super) fn view(&self, doc: &Sheet, offset: usize, tick: u64) -> Sheet {
        let mut view = Sheet {
            width: WIDTH,
            pixels: doc.pixels[offset * WIDTH..(offset + VIEW) * WIDTH].to_vec(),
        };
        if let Some(top) = self.video {
            let (from, to) = (top.max(offset), (top + 100).min(offset + VIEW));
            if from < to {
                view.fill(80..240, from - offset..to - offset, |x, y| {
                    ((x / 8 * 31 + (y + offset) / 8 * 17 + tick as usize * 13) % 251) as u8
                });
            }
        }
        if self.side_bar {
            self.side_bar(&mut view, VIEW);
        }
        if let Some(top) = self.button {
            view.fill(BUTTON_X..BUTTON_X + BUTTON, top..top + BUTTON, |x, y| {
                if (x / 4 + (y - top) / 4) % 3 == 0 {
                    250
                } else {
                    40
                }
            });
        }
        if self.scroll_bar {
            let thumb = offset * (VIEW - 60) / (doc.height() - VIEW).max(1);
            view.fill(WIDTH - 14..WIDTH, 0..VIEW, |_, y| {
                if (thumb..thumb + 60).contains(&y) {
                    130
                } else {
                    235
                }
            });
        }
        chrome(&mut view, 0..self.header_at(offset), 5);
        chrome(&mut view, VIEW - self.footer..VIEW, 9);
        view
    }

    /// A correct picture of `height` rows.
    pub(super) fn expected(&self, doc: &Sheet, height: usize) -> Sheet {
        let height_in_doc = height.min(doc.height());
        let mut out = Sheet {
            width: WIDTH,
            pixels: doc.pixels[..height_in_doc * WIDTH].to_vec(),
        };
        out.pixels.resize(height * WIDTH, 0);
        if self.side_bar {
            self.side_bar(&mut out, height);
        }
        chrome(&mut out, 0..self.header, 5);
        chrome(&mut out, height - self.footer..height, 9);
        out
    }

    /// Rows of the picture that differ from a correct one, animation and scroll bar aside.
    pub(super) fn wrong_rows(&self, doc: &Sheet, picture: &Picture) -> Vec<usize> {
        let height = picture.height() as usize;
        let expected = self.expected(doc, height);
        let right = if self.scroll_bar { WIDTH - 14 } else { WIDTH };
        let masked = |x: usize, y: usize| {
            self.video
                .is_some_and(|top| (80..240).contains(&x) && (top..top + 100).contains(&y))
        };
        (0..height)
            .filter(|&y| {
                let got = &picture.bgra()[y * WIDTH * 4..(y + 1) * WIDTH * 4];
                (0..right).any(|x| !masked(x, y) && got[x * 4] != expected.row(y)[x])
            })
            .collect()
    }
}

pub(super) fn picture(sheet: &Sheet) -> Picture {
    let bgra = sheet.pixels.iter().flat_map(|&v| [v, v, v, 255]).collect();
    Picture::new(sheet.width as u32, sheet.height() as u32, bgra).expect("sized")
}

pub(super) fn at(step: usize) -> Reading {
    Reading {
        at: Duration::from_millis(step as u64 * 400),
        ..Reading::default()
    }
}

pub(super) fn manual() -> Options {
    Options::default()
}

pub(super) fn automatic() -> Options {
    Options {
        scrolling: Scrolling::Automatic,
        ..Options::default()
    }
}

/// A reading with a scroll bar that counts pixels.
pub(super) fn measured(step: usize, doc: &Sheet, offset: usize) -> Reading {
    Reading {
        extent: Some(Extent {
            position: offset as f64,
            view: VIEW as f64,
            total: doc.height() as f64,
            viewport_px: VIEW as u32,
        }),
        ..at(step)
    }
}

pub(super) struct Run {
    pub(super) steps: Vec<Step>,
    pub(super) stitched: Stitched,
}

impl Run {
    pub(super) fn refused(&self) -> bool {
        self.steps.iter().any(|s| matches!(s, Step::Refused(_)))
    }
}

/// Stitches the views at `offsets`, the first one included.
pub(super) fn run(doc: &Sheet, dress: &Dress, offsets: &[usize], source: bool) -> Run {
    let reading = |i: usize| {
        if source {
            measured(i, doc, offsets[i])
        } else {
            at(i)
        }
    };
    let first = picture(&dress.view(doc, offsets[0], 0));
    let mut stitcher = Stitcher::new(first, reading(0), manual()).expect("tall enough");
    let steps = (1..offsets.len())
        .map(|i| {
            let view = picture(&dress.view(doc, offsets[i], i as u64));
            stitcher.push(view, reading(i))
        })
        .collect();
    Run {
        steps,
        stitched: stitcher.finish().expect("enough memory"),
    }
}

/// Offsets from 0 to `to` in steps of `step`, the last one shorter.
pub(super) fn down(to: usize, step: usize) -> Vec<usize> {
    (0..to).step_by(step).chain([to]).collect()
}
