//! How a walk ended: right, or wrong and said so, or silently wrong.

use super::super::Stitched;
use super::page::*;

/// Seeds the stitcher was worked on with.
pub(super) const DEVELOPMENT: u64 = 0;
/// Seeds the counts are reported from; nothing was changed after looking at them one by one.
pub(super) const REPORT: u64 = 50_000;

#[derive(Debug, Default)]
pub(super) struct Tally {
    pub(super) runs: usize,
    pub(super) right: usize,
    pub(super) wrong_marked: usize,
    pub(super) wrong_warned: usize,
    /// Of those, pictures that are the first frame alone: nothing was joined.
    pub(super) warned_unjoined: usize,
    pub(super) silent: Vec<u64>,
    /// Pictures that hold the page down to its last row.
    pub(super) reached_end: usize,
    /// The same by page kind, in the order of [`KINDS`].
    pub(super) end_by_kind: [usize; KINDS.len()],
    /// Rows of right pictures, and how many of them a mark points at.
    pub(super) right_rows: usize,
    pub(super) right_rows_marked: usize,
}

/// What a walk left behind.
pub(super) struct Walked<'a> {
    pub(super) seed: u64,
    pub(super) dress: &'a Dress,
    /// The page as a correct picture would show it.
    pub(super) doc: &'a Sheet,
    pub(super) stitched: &'a Stitched,
    /// Furthest view that added rows.
    pub(super) reached: usize,
    pub(super) refused: bool,
}

fn marked_rows(stitched: &Stitched) -> Vec<bool> {
    let mut marked = vec![false; stitched.picture.height() as usize];
    for mark in &stitched.marks {
        marked[mark.top as usize..mark.bottom as usize].fill(true);
    }
    marked
}

impl Tally {
    pub(super) fn add(&mut self, walk: &Walked) {
        let picture = &walk.stitched.picture;
        let height = picture.height() as usize;
        let wrong = walk.dress.wrong_rows(walk.doc, picture);
        // Shorter than what was accepted means rows were skipped.
        let short = !walk.refused && height < walk.reached + VIEW;
        self.runs += 1;
        let end = usize::from(height == walk.doc.height());
        self.reached_end += end;
        self.end_by_kind[walk.seed as usize % KINDS.len()] += end;
        let marked = marked_rows(walk.stitched);
        if wrong.is_empty() && !short {
            self.right += 1;
            self.right_rows += height;
            self.right_rows_marked += marked.iter().filter(|&&m| m).count();
            return;
        }
        let warnings = walk.stitched.warnings;
        if !short && wrong.iter().all(|&y| marked[y]) {
            self.wrong_marked += 1;
        } else if warnings.lost || warnings.repeats || warnings.images_missing {
            self.wrong_warned += 1;
            self.warned_unjoined += usize::from(height == VIEW);
        } else {
            self.silent.push(walk.seed);
        }
    }

    fn merge(&mut self, other: Self) {
        self.runs += other.runs;
        self.right += other.right;
        self.wrong_marked += other.wrong_marked;
        self.wrong_warned += other.wrong_warned;
        self.warned_unjoined += other.warned_unjoined;
        self.silent.extend(other.silent);
        self.reached_end += other.reached_end;
        for (all, part) in self.end_by_kind.iter_mut().zip(other.end_by_kind) {
            *all += part;
        }
        self.right_rows += other.right_rows;
        self.right_rows_marked += other.right_rows_marked;
    }

    /// Runs `walk` for `count` seeds from `from`, on a few threads.
    pub(super) fn of(from: u64, count: u64, walk: impl Fn(u64, &mut Self) + Sync) -> Self {
        const THREADS: u64 = 2;
        let mut all = Self::default();
        std::thread::scope(|scope| {
            let workers: Vec<_> = (0..THREADS)
                .map(|part| {
                    let walk = &walk;
                    scope.spawn(move || {
                        let mut tally = Self::default();
                        for seed in (from + part..from + count).step_by(THREADS as usize) {
                            walk(seed, &mut tally);
                        }
                        tally
                    })
                })
                .collect();
            for worker in workers {
                all.merge(worker.join().expect("walk"));
            }
        });
        all.silent.sort_unstable();
        all
    }

    pub(super) fn report(&self, name: &str) {
        let share = self.right_rows_marked as f64 * 100.0 / self.right_rows.max(1) as f64;
        let kinds: Vec<Kind> = self
            .silent
            .iter()
            .map(|&seed| KINDS[seed as usize % 7])
            .collect();
        println!(
            "{name}: runs={} right={} marked={} warned={} (unjoined={}) silent={} end={} {:?} right_rows_marked={share:.2}% {:?} {kinds:?}",
            self.runs,
            self.right,
            self.wrong_marked,
            self.wrong_warned,
            self.warned_unjoined,
            self.silent.len(),
            self.reached_end,
            self.end_by_kind,
            self.silent,
        );
    }

    /// The only silent wrong joins accepted: identical blocks taller than the view, with no
    /// distance source, where the pixels are those of a small step.
    pub(super) fn assert_no_unexplained(&self, source: bool) {
        let unexplained: Vec<_> = self
            .silent
            .iter()
            .filter(|&&seed| source || !matches!(KINDS[seed as usize % 7], Kind::Sections))
            .collect();
        assert!(unexplained.is_empty(), "source {source}: {unexplained:?}");
    }
}
