//! Finds the one vertical offset between two frames, or says why there is none.

use std::ops::Range;

use super::super::picture::{BYTES_PER_PIXEL, Picture};
use super::Refusal;
use super::detect;
use super::signature::{GROUPS, Signature, row};

/// Changed blocks allowed inside the overlap, and their share of its rows in percent.
const MAX_BLOCKS: usize = 3;
const MAX_CHANGED: usize = 40;
/// The same share counting rows that replaced a flat area.
const MAX_CHANGED_WITH_LATE: usize = 80;
/// Informative matching rows needed to believe an offset.
pub(super) const MIN_EVIDENCE: usize = 12;
/// A run of this many equal rows is a flat area.
const FLAT_RUN: usize = 32;

/// How the new frame relates to the old one. New row `y` shows old row `y + dy`.
#[derive(Debug)]
pub(super) struct Found {
    pub(super) dy: isize,
    /// Fixed rows at the top and at the bottom.
    pub(super) header: usize,
    pub(super) footer: usize,
    /// Rows of the overlap without a moving header or footer, in the new frame.
    pub(super) clean: Range<usize>,
    /// Changed rows that replaced a flat area: content that loaded late.
    pub(super) late: Vec<Range<usize>>,
    /// Rows that hold something which did not scroll with the page.
    pub(super) floating: Vec<Range<usize>>,
    /// Columns identical in place over the scrolling rows.
    pub(super) still: Vec<bool>,
    pub(super) repeats: bool,
    pub(super) tolerant: bool,
}

#[derive(Debug)]
pub(super) enum Matched {
    /// Nothing changed.
    Same,
    Moved(Found),
    Refused(Refusal),
}

struct Candidate {
    dy: isize,
    score: usize,
    clean: Range<usize>,
}

/// Two signatures and the rows between the fixed bands.
struct Pair<'a> {
    old: &'a Signature,
    new: &'a Signature,
    old_flat: Vec<bool>,
    top: usize,
    bottom: usize,
}

impl<'a> Pair<'a> {
    fn new(old: &'a Signature, new: &'a Signature, rows: Range<usize>) -> Self {
        let mut old_flat = Vec::with_capacity(old.rows.len());
        for run in old.rows.chunk_by(|a, b| a == b) {
            old_flat.resize(old_flat.len() + run.len(), run.len() >= FLAT_RUN);
        }
        Self {
            old,
            new,
            old_flat,
            top: rows.start,
            bottom: rows.end,
        }
    }

    /// The new rows that overlap the old ones at `dy`.
    fn overlap(&self, dy: isize) -> Range<usize> {
        let from = self.top.saturating_add_signed((-dy).max(0));
        let to = self.bottom.saturating_add_signed((-dy).min(0));
        from..to.max(from)
    }
}

/// Runs of changed rows, joined over gaps of up to 4 rows.
fn blocks(bad: &[bool]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for (i, _) in bad.iter().enumerate().filter(|(_, b)| **b) {
        match out.last_mut() {
            Some(last) if i - last.end <= 4 => last.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out
}

/// Marks the changed rows of the overlap; `false` when there are too many to ever pass.
fn differences(pair: &Pair, dy: isize, overlap: &Range<usize>, bad: &mut Vec<bool>) -> bool {
    let limit = (pair.bottom - pair.top) / 2 + overlap.len() * MAX_CHANGED_WITH_LATE / 100;
    let mut count = 0;
    bad.clear();
    for y in overlap.clone() {
        let differs = pair.new.rows[y] != pair.old.rows[y.wrapping_add_signed(dy)];
        count += usize::from(differs);
        if count > limit {
            return false;
        }
        bad.push(differs);
    }
    true
}

/// Takes a changed band at either edge out of the overlap: a header or footer that moved.
fn trim(found: &mut Vec<Range<usize>>, length: usize, edge: usize) -> Range<usize> {
    let (mut low, mut high) = (0, length);
    if let Some(first) = found.first()
        && first.start <= 4
        && first.end <= edge
    {
        low = first.end;
        found.remove(0);
    }
    if let Some(last) = found.last()
        && last.end + 4 >= length
        && length - last.start <= edge
    {
        high = last.start;
        found.pop();
    }
    low..high
}

/// Changed column groups, changes in the middle weighing more than trimmed ones.
fn score(pair: &Pair, dy: isize, from: usize, bad: &[bool], clean: &Range<usize>) -> usize {
    bad.iter()
        .enumerate()
        .filter(|(_, b)| **b)
        .map(|(i, _)| {
            let y = from + i;
            let old = &pair.old.groups[y.wrapping_add_signed(dy)];
            let wrong = (0..GROUPS).filter(|&g| pair.new.groups[y][g] != old[g]);
            wrong.count() * if clean.contains(&i) { 4 } else { 1 }
        })
        .sum()
}

fn judge(pair: &Pair, dy: isize, bad: &mut Vec<bool>) -> Option<Candidate> {
    let overlap = pair.overlap(dy);
    let from = overlap.start;
    if overlap.len() < MIN_EVIDENCE || !differences(pair, dy, &overlap, bad) {
        return None;
    }
    let mut found = blocks(bad);
    let clean = trim(&mut found, overlap.len(), (pair.bottom - pair.top) / 4);
    let changed: usize = found.iter().map(ExactSizeIterator::len).sum();
    // Rows that replace a flat area are late loads and do not count against the share.
    let counted = found
        .iter()
        .flat_map(Clone::clone)
        .filter(|&i| !pair.old_flat[(from + i).wrapping_add_signed(dy)])
        .count();
    if found.len() > MAX_BLOCKS
        || counted * 100 > clean.len() * MAX_CHANGED
        || changed * 100 > clean.len() * MAX_CHANGED_WITH_LATE
    {
        return None;
    }
    let evidence = clean
        .clone()
        .filter(|&i| {
            let y = from + i;
            !bad[i] && y > 0 && pair.new.rows[y] != pair.new.rows[y - 1]
        })
        .count();
    if evidence < MIN_EVIDENCE || evidence < counted {
        return None;
    }
    Some(Candidate {
        dy,
        score: score(pair, dy, from, bad, &clean),
        clean: from + clean.start..from + clean.end,
    })
}

/// Rows identical in place at the top and at the bottom; `None` when all are.
pub(super) fn fixed_rows(height: usize, same: impl Fn(usize) -> bool) -> Option<(usize, usize)> {
    let top = (0..height).take_while(|&y| same(y)).count();
    if top == height {
        return None;
    }
    let bottom = (0..height).rev().take_while(|&y| same(y)).count();
    // Blank rows look fixed too: the bands must not swallow the view.
    Some((top.min(height / 3), bottom.min(height / 3)))
}

/// Columns left out at each edge of a frame `width` wide.
pub(super) fn side(margin: usize, width: usize) -> usize {
    margin.min(width / 8)
}

fn still_columns(old: &Picture, new: &Picture, rows: Range<usize>) -> Vec<bool> {
    let width = old.width() as usize;
    let mut still = vec![true; width];
    for y in rows {
        let (a, _) = row(old, y).as_chunks::<BYTES_PER_PIXEL>();
        let (b, _) = row(new, y).as_chunks::<BYTES_PER_PIXEL>();
        for (s, (p, q)) in still.iter_mut().zip(a.iter().zip(b)) {
            *s &= p == q;
        }
    }
    still
}

/// Compares frames against the anchor, keeping the anchor's signature once it is known.
#[derive(Debug)]
pub(super) struct Matcher {
    margin: usize,
    /// Columns and signature of the anchor.
    anchor: Option<(Vec<bool>, Signature)>,
    /// The same for the frame compared last.
    latest: Option<(Vec<bool>, Signature)>,
}

impl Matcher {
    pub(super) fn new(margin: usize) -> Self {
        Self {
            margin,
            anchor: None,
            latest: None,
        }
    }

    pub(super) fn margin(&self) -> usize {
        self.margin
    }

    /// The next frame compared is against another anchor, whose signature is unknown.
    pub(super) fn forget(&mut self) {
        (self.anchor, self.latest) = (None, None);
    }

    /// The frame compared last is the anchor now.
    pub(super) fn accepted(&mut self) {
        self.anchor = self.latest.take();
    }

    pub(super) fn compare(&mut self, old: &Picture, new: &Picture) -> Matched {
        let width = old.width() as usize;
        let height = old.height() as usize;
        let margin = side(self.margin, width);
        let inner = margin * BYTES_PER_PIXEL..(width - margin) * BYTES_PER_PIXEL;
        let same = |y| row(old, y)[inner.clone()] == row(new, y)[inner.clone()];
        let Some((header, footer)) = fixed_rows(height, same) else {
            return Matched::Same;
        };
        let rows = header..height - footer;
        let still = still_columns(old, new, rows.clone());
        let inside: Vec<bool> = (0..width)
            .map(|x| x >= margin && x + margin < width)
            .collect();
        let keep: Vec<bool> = inside.iter().zip(&still).map(|(&i, &s)| i && !s).collect();
        if self
            .anchor
            .as_ref()
            .is_none_or(|(columns, _)| *columns != keep)
        {
            self.anchor = Some((keep.clone(), Signature::new(old, &keep)));
        }
        let Some((_, before)) = &self.anchor else {
            return Matched::Refused(Refusal::NoMatch);
        };
        let after = Signature::new(new, &keep);
        let pair = Pair::new(before, &after, rows.clone());
        let chosen = match choose(&pair) {
            Ok(Some(best)) => Ok(best),
            Ok(None) => still_or_lost(old, new, &inside, rows),
            Err(reason) => Err(reason),
        };
        let matched = match chosen {
            Err(reason) => Matched::Refused(reason),
            Ok(best) => {
                let searched = best.clean.start..height - footer;
                let floating = detect::floating(old, new, margin, searched, best.dy);
                Matched::Moved(Found {
                    dy: best.dy,
                    header,
                    footer,
                    late: late(old, new, &keep, &pair, &best, &floating),
                    floating,
                    repeats: detect::repeats(&before.rows) || detect::repeats(&after.rows),
                    clean: best.clean,
                    still,
                    tolerant: false,
                })
            }
        };
        self.latest = Some((keep, after));
        matched
    }
}

/// Changed rows that were a flat area before. Where that area had the colour of the page, it
/// may as well be something that floats, or a header that appeared over it: those do not count.
fn late(
    old: &Picture,
    new: &Picture,
    columns: &[bool],
    pair: &Pair,
    best: &Candidate,
    floating: &[Range<usize>],
) -> Vec<Range<usize>> {
    let overlap = pair.overlap(best.dy);
    let page = std::cell::OnceCell::new();
    let changed = |rows: Range<usize>| {
        let bad: Vec<bool> = rows
            .clone()
            .map(|y| pair.new.rows[y] != pair.old.rows[y.wrapping_add_signed(best.dy)])
            .collect();
        blocks(&bad)
            .into_iter()
            .map(move |r| rows.start + r.start..rows.start + r.end)
    };
    let loaded = |r: &Range<usize>, header: bool| {
        detect::was_flat(old, new, r, best.dy, columns).is_some_and(|colour| {
            let floats = floating.iter().any(|f| f.start < r.end && r.start < f.end);
            Some(colour) != *page.get_or_init(|| detect::background(old)) || !(header || floats)
        })
    };
    let top = overlap.start..best.clean.start.max(overlap.start);
    changed(best.clean.start..overlap.end)
        .filter(|r| loaded(r, false))
        .chain(changed(top).filter(|r| loaded(r, true)))
        .collect()
}

/// The offset that explains the pair, if exactly one does and it is within the step cap.
fn choose(pair: &Pair) -> Result<Option<Candidate>, Refusal> {
    let span = (pair.bottom - pair.top) as isize;
    let mut bad = Vec::new();
    let mut all: Vec<Candidate> = (1 - span..span)
        .filter_map(|dy| judge(pair, dy, &mut bad))
        .collect();
    all.sort_by_key(|c| (c.score, c.dy.unsigned_abs()));
    let mut all = all.into_iter();
    let Some(best) = all.next() else {
        return Ok(None);
    };
    if all
        .next()
        .is_some_and(|next| next.score <= 2 * best.score + 8)
    {
        return Err(Refusal::Ambiguous);
    }
    // Changed rows on repeating content cannot be told from a wrong offset.
    if best.score > 0 && detect::repeats(&pair.old.rows) {
        return Err(Refusal::Repeating);
    }
    if best.dy.unsigned_abs() > (pair.bottom - pair.top) / 4 {
        return Err(Refusal::TooFar);
    }
    Ok(Some(best))
}

/// No offset passed: a view that did not move but changed in places (animation, late image),
/// judged with every column.
fn still_or_lost(
    old: &Picture,
    new: &Picture,
    inside: &[bool],
    rows: Range<usize>,
) -> Result<Candidate, Refusal> {
    let before = Signature::new(old, inside);
    let after = Signature::new(new, inside);
    let pair = Pair::new(&before, &after, rows.clone());
    // A side bar alone must not prove that a view stood still while text left a blank page.
    let changed: Vec<bool> = rows
        .clone()
        .map(|y| before.rows[y] != after.rows[y])
        .collect();
    let vanished = blocks(&changed).into_iter().any(|r| {
        let rows = rows.start + r.start..rows.start + r.end;
        detect::vanished(old, new, &rows, inside)
    });
    if vanished {
        return Err(Refusal::NoMatch);
    }
    match judge(&pair, 0, &mut Vec::new()) {
        Some(c) if c.score == 0 || !detect::repeats(&before.rows) => Ok(c),
        Some(_) => Err(Refusal::Repeating),
        None => Err(Refusal::NoMatch),
    }
}
