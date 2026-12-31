//! Puts an accepted frame into the picture, notes the doubts and finishes the picture.

use std::collections::HashMap;
use std::ops::Range;

use super::super::picture::{BYTES_PER_PIXEL, Picture};
use super::matcher::{Found, side};
use super::signature::row;
use super::source::Verdict;
use super::{Doubt, Mark, OutOfMemory, Stitched, Stitcher, Warnings, detect};

/// Narrowest run of unmoved columns treated as a side bar.
const MIN_SIDE: usize = 48;
const LOSS_SPAN: usize = 16;

/// What has to be remembered until the end.
#[derive(Debug, Default)]
pub(super) struct Notes {
    warnings: Warnings,
    marks: Vec<Mark>,
    recovering: bool,
    joined: bool,
    late_loads: bool,
    /// Fixed rows under the picture, taken from the frame that reaches furthest.
    footer: Vec<u8>,
    /// The lowest footer any step saw. Rows of `footer` above it were page at some time.
    least_footer: Option<usize>,
    /// View rows that held something which does not scroll.
    floating: Vec<bool>,
    side: Option<Side>,
}

/// Columns proven not to scroll.
#[derive(Debug)]
struct Side {
    columns: Vec<bool>,
    /// The columns first proven fixed, and their pixels of every row of the frame.
    kept: Vec<usize>,
    pixels: Vec<[u8; BYTES_PER_PIXEL]>,
    /// Rows of the frame above the footer.
    bottom: usize,
    /// The row of the frame repeated below them: their most frequent one, the background.
    fill: usize,
}

impl Side {
    fn new(frame: &Picture, columns: Vec<bool>, bottom: usize) -> Self {
        let kept: Vec<usize> = (0..columns.len()).filter(|&x| columns[x]).collect();
        let pixels: Vec<_> = (0..frame.height() as usize)
            .flat_map(|y| {
                let (row, _) = row(frame, y).as_chunks::<BYTES_PER_PIXEL>();
                kept.iter().map(|&x| row[x])
            })
            .collect();
        // The background: the row that occurs most often.
        let mut seen: HashMap<&[[u8; BYTES_PER_PIXEL]], (usize, usize)> = HashMap::new();
        for (y, side) in pixels.chunks_exact(kept.len()).take(bottom).enumerate() {
            seen.entry(side).or_insert((0, y)).0 += 1;
        }
        let fill = seen
            .into_values()
            .max_by_key(|&(count, y)| (count, y))
            .map_or(0, |(_, y)| y);
        Self {
            columns,
            kept,
            pixels,
            bottom,
            fill,
        }
    }

    /// Puts what the side columns show in row `view` of the frame into a row of the picture.
    fn paint(&self, target: &mut [u8], view: usize) {
        let from = view * self.kept.len();
        let (target, _) = target.as_chunks_mut::<BYTES_PER_PIXEL>();
        for (&x, pixel) in self.kept.iter().zip(&self.pixels[from..]) {
            if self.columns[x] {
                target[x] = *pixel;
            }
        }
    }
}

impl Notes {
    pub(super) fn lost(&mut self) {
        self.warnings.lost = true;
        self.recovering = true;
    }

    pub(super) fn warnings(&self) -> Warnings {
        self.warnings
    }

    pub(super) fn marks(&self) -> &[Mark] {
        &self.marks
    }

    /// Rows that will be added under the joined ones.
    pub(super) fn footer_rows(&self, frame: &Picture) -> usize {
        self.footer.len() / (frame.width() as usize * BYTES_PER_PIXEL).max(1)
    }

    fn mark(&mut self, rows: Range<usize>, doubt: Doubt) {
        let (Ok(top), Ok(bottom)) = (u32::try_from(rows.start), u32::try_from(rows.end)) else {
            return;
        };
        let touching = self
            .marks
            .iter_mut()
            .find(|m| m.doubt == doubt && top <= m.bottom && m.top <= bottom);
        match touching {
            Some(m) => (m.top, m.bottom) = (m.top.min(top), m.bottom.max(bottom)),
            None => self.marks.push(Mark { top, bottom, doubt }),
        }
    }
}

/// For each column of `run`, whether it would have changed had it scrolled by `dy`, over more
/// than half of the scrolling rows. Something small that floats changes over less.
fn would_change(old: &Picture, run: Range<usize>, dy: isize, rows: Range<usize>) -> Vec<bool> {
    let bytes = run.start * BYTES_PER_PIXEL..run.end * BYTES_PER_PIXEL;
    let mut seen: Vec<Option<(usize, usize)>> = vec![None; run.len()];
    for y in rows.clone() {
        // Both rows inside the scrolling part: a footer differs from the page anyway.
        let Some(other) = y.checked_add_signed(dy).filter(|o| rows.contains(o)) else {
            continue;
        };
        let (a, b) = (&row(old, y)[bytes.clone()], &row(old, other)[bytes.clone()]);
        if a == b {
            continue;
        }
        let (a, _) = a.as_chunks::<BYTES_PER_PIXEL>();
        let (b, _) = b.as_chunks::<BYTES_PER_PIXEL>();
        for (span, _) in seen
            .iter_mut()
            .zip(a.iter().zip(b))
            .filter(|(_, (p, q))| p != q)
        {
            *span = Some((span.map_or(y, |(first, _)| first), y));
        }
    }
    seen.iter()
        .map(|span| span.is_some_and(|(first, last)| (last - first) * 2 > rows.len()))
        .collect()
}

/// The columns of a side bar: unmoved although their content would differ had they scrolled.
/// Columns in between, and up to the edge of the picture, belong to it; the rest of a run of
/// still columns is page that happens to be blank.
fn proven_fixed(old: &Picture, still: &[bool], dy: isize, rows: Range<usize>) -> Vec<bool> {
    let mut out = vec![false; still.len()];
    let mut start = 0;
    for run in still.chunk_by(|a, b| a == b) {
        let end = start + run.len();
        if run[0] && run.len() >= MIN_SIDE {
            let changes = would_change(old, start..end, dy, rows.clone());
            let columns: Vec<usize> = (start..end).filter(|&x| changes[x - start]).collect();
            for bar in columns.chunk_by(|a, b| b - a < MIN_SIDE) {
                let (mut from, mut to) = (bar[0], bar[bar.len() - 1] + 1);
                if from < MIN_SIDE {
                    from = start.min(from);
                }
                if to + MIN_SIDE > still.len() {
                    to = end.max(to);
                }
                if to - from >= MIN_SIDE {
                    out[from..to].fill(true);
                }
            }
        }
        start = end;
    }
    out
}

impl Stitcher {
    fn note_side(&mut self, found: &Found) {
        let bottom = self.anchor.height() as usize - found.footer;
        // Blank rows above a footer look fixed: the lowest bottom seen is the real one.
        if let Some(side) = &mut self.notes.side {
            side.bottom = side.bottom.max(bottom);
        }
        match &mut self.notes.side {
            // A frame that did not move says nothing about what scrolls.
            Some(side) if found.dy != 0 => {
                for (s, &still) in side.columns.iter_mut().zip(&found.still) {
                    *s &= still;
                }
            }
            Some(_) => {}
            None => {
                let rows = found.header..bottom;
                let columns = proven_fixed(&self.anchor, &found.still, found.dy, rows);
                if columns.contains(&true) {
                    self.notes.side = Some(Side::new(&self.anchor, columns, bottom));
                }
            }
        }
    }

    /// Cuts the rows the anchor added before its footer was known.
    fn cut_footer(&mut self, found: &Found) {
        let height = self.anchor.height() as usize;
        let known = self.pos + height - found.footer;
        if found.dy > 0 && self.canvas.rows() <= self.pos + height {
            self.canvas.truncate(known);
        }
    }

    /// Takes every row that this frame shows nearer to the middle of the view than the frame
    /// it came from, and the new ones. Returns the rows changed, and whether the limit is hit.
    fn compose(&mut self, frame: &Picture, pos: usize, found: &Found) -> (Range<usize>, bool) {
        let height = frame.height() as usize;
        let bottom = height - found.footer;
        let limit = self.max_height() as usize - found.footer;
        let distance = |y: usize| (2 * y + 1).abs_diff(height);
        let (mut first, mut last, mut full) = (usize::MAX, 0, false);
        for y in found.header..bottom {
            let at = pos + y;
            if at >= limit {
                full = true;
                break;
            }
            let better = match self.canvas.source(at) {
                None => true,
                // A header that moved or appeared is not part of the page.
                Some(_) if found.dy > 0 && y < found.clean.start => false,
                Some(from) => {
                    let loaded = found.late.iter().any(|r| r.contains(&y));
                    loaded || distance(y) < distance(from)
                }
            };
            if better {
                self.canvas.set(at, row(frame, y), y);
                (first, last) = (first.min(at), last.max(at + 1));
            }
        }
        (first.min(last)..last, full)
    }

    /// Returns whether the picture is full.
    pub(super) fn join(
        &mut self,
        frame: &Picture,
        pos: usize,
        found: &Found,
        verdict: Verdict,
    ) -> bool {
        self.note_side(found);
        if found.dy != 0 {
            let least = self
                .notes
                .least_footer
                .map_or(found.footer, |f| f.min(found.footer));
            self.notes.least_footer = Some(least);
        }
        let height = frame.height() as usize;
        self.notes.floating.resize(height, false);
        for range in &found.floating {
            self.notes.floating[range.clone()].fill(true);
        }
        self.notes.late_loads |= !found.late.is_empty();
        let before = self.canvas.rows();
        self.cut_footer(found);
        let furthest = pos + height - found.footer >= self.canvas.rows();
        let (changed, full) = self.compose(frame, pos, found);
        if furthest {
            let stride = frame.width() as usize * BYTES_PER_PIXEL;
            self.notes.footer = frame.bgra()[(height - found.footer) * stride..].to_vec();
        }
        self.notes.joined |= found.dy != 0;
        if found.dy != 0 || found.tolerant {
            self.doubts(changed, before, found, verdict);
        }
        full
    }

    fn doubts(&mut self, changed: Range<usize>, before: usize, found: &Found, verdict: Verdict) {
        if changed.is_empty() {
            return;
        }
        // The join is where the new rows begin; without new rows, where rows were replaced.
        let start = changed.start.min(before.saturating_sub(1));
        let rows = start..changed.end.max(start + 1);
        let confirmed = verdict == Verdict::Confirms;
        self.notes.warnings.unconfirmed |= !confirmed;
        if std::mem::take(&mut self.notes.recovering) && !confirmed {
            let seam = before.saturating_sub(1);
            self.notes.mark(
                seam.saturating_sub(LOSS_SPAN)..seam + LOSS_SPAN,
                Doubt::AfterLoss,
            );
        }
        if found.tolerant {
            self.notes.mark(rows.clone(), Doubt::Tolerant);
        }
        if found.repeats && !confirmed {
            self.notes.warnings.repeats = true;
            self.notes.mark(rows, Doubt::Repeating);
        }
    }

    fn mark_floating(&mut self) {
        let mut start = None;
        for at in 0..=self.canvas.rows() {
            let floats = self
                .canvas
                .source(at)
                .is_some_and(|y| self.notes.floating.get(y) == Some(&true));
            match (floats, start) {
                (true, None) => start = Some(at),
                (false, Some(from)) => {
                    self.notes.mark(from..at, Doubt::Floating);
                    start = None;
                }
                _ => {}
            }
        }
    }

    fn extend_side(&mut self) {
        let Some(side) = &self.notes.side else {
            return;
        };
        for at in 0..self.canvas.rows() {
            let view = if at < side.bottom { at } else { side.fill };
            side.paint(self.canvas.row_mut(at), view);
        }
        // A footer seen too high by a step holds page rows, the side bar at their view rows.
        let stride = self.anchor.width() as usize * BYTES_PER_PIXEL;
        let first = self.anchor.height() as usize - self.notes.footer_rows(&self.anchor);
        for (i, target) in self.notes.footer.chunks_exact_mut(stride).enumerate() {
            if first + i < side.bottom {
                side.paint(target, side.fill);
            }
        }
    }

    /// Rows of the footer that some step saw as page, and that are not blank: something that
    /// does not scroll sat over an empty part of the page and was taken for a footer.
    fn mark_footer(&mut self) {
        let footer = self.notes.footer_rows(&self.anchor);
        let extra = footer.saturating_sub(self.notes.least_footer.unwrap_or(footer));
        let stride = self.anchor.width() as usize * BYTES_PER_PIXEL;
        let inside = side(self.matcher.margin(), self.anchor.width() as usize) * BYTES_PER_PIXEL;
        let busy: Vec<usize> = self
            .notes
            .footer
            .chunks_exact(stride)
            .take(extra)
            .enumerate()
            .filter(|(_, pixels)| {
                let (pixels, _) = pixels[inside..stride - inside].as_chunks::<BYTES_PER_PIXEL>();
                let side = self.notes.side.as_ref();
                let first = inside / BYTES_PER_PIXEL;
                let mut page = pixels
                    .iter()
                    .enumerate()
                    .filter(|(x, _)| side.is_none_or(|s| !s.columns[first + x]))
                    .map(|(_, pixel)| pixel);
                let colour = page.next();
                page.any(|pixel| Some(pixel) != colour)
            })
            .map(|(i, _)| self.canvas.rows() + i)
            .collect();
        for row in busy {
            self.notes.mark(row..row + 1, Doubt::Floating);
        }
    }

    /// The joined picture, with its warnings and marks.
    pub fn finish(mut self) -> Result<Stitched, OutOfMemory> {
        let width = self.anchor.width();
        // With nothing joined the first frame is the picture.
        if self.notes.joined {
            self.mark_floating();
            self.mark_footer();
            self.extend_side();
        }
        if self.notes.late_loads {
            self.notes.warnings.images_missing =
                detect::has_placeholder(&self.canvas, width as usize);
        }
        let rows = self.canvas.rows() + self.notes.footer_rows(&self.anchor);
        let Self {
            anchor,
            matcher,
            canvas,
            notes,
            ..
        } = self;
        // Nothing else is needed while the picture is put together.
        drop((anchor, matcher));
        let bytes = canvas.into_bytes(&notes.footer)?;
        let height = u32::try_from(rows).unwrap_or(u32::MAX);
        let picture =
            Picture::new(width, height, bytes).expect("invariant: whole rows of this width");
        let mut marks = notes.marks;
        // Rows cut off again under a footer must not be pointed at.
        for mark in &mut marks {
            mark.bottom = mark.bottom.min(height);
        }
        marks.retain(|m| m.top < m.bottom);
        marks.sort_by_key(|m| (m.top, m.bottom));
        Ok(Stitched {
            picture,
            warnings: notes.warnings,
            marks,
        })
    }
}
