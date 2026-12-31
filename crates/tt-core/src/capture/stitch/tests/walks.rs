//! Random walks over made-up pages with random fixed parts. A walk is right, or says so, or is
//! silently wrong; the last must not happen.

use super::super::{Step, Stitcher};
use super::page::*;
use super::tally::{DEVELOPMENT, REPORT, Tally, Walked};

const LENGTH: usize = 2400;
const STEPS: usize = 30;

#[derive(Clone, Copy)]
enum Habit {
    /// Small steps, now and then a jump, after which the user scrolls back as asked.
    Careful,
    /// Jumps stay where they are.
    Careless,
}

pub(super) fn dress(rng: &mut Rng) -> Dress {
    Dress {
        header: [0, 0, 60, 80][rng.below(4)],
        footer: [0, 0, 40, 60][rng.below(4)],
        scroll_bar: rng.below(4) == 0,
        side_bar: rng.below(5) == 0,
        button: (rng.below(5) == 0).then(|| [VIEW - 130, VIEW / 2 - 20][rng.below(2)]),
        video: (rng.below(5) == 0).then(|| rng.below(LENGTH - 100)),
        header_after: None,
    }
}

fn walk(seed: u64, habit: Habit, source: bool, tally: &mut Tally) {
    let mut rng = Rng(seed);
    let doc = page(KINDS[seed as usize % KINDS.len()], LENGTH, seed % 11);
    let dress = dress(&mut rng);
    let cap = (VIEW - dress.header - dress.footer) / 4;
    let max = LENGTH - VIEW;
    let reading = |i: usize, offset: usize| match source {
        true => measured(i, &doc, offset),
        false => at(i),
    };
    let first = picture(&dress.view(&doc, 0, 0));
    let mut stitcher = Stitcher::new(first, reading(0, 0), manual()).expect("tall enough");
    let (mut offset, mut held, mut reached, mut lost) = (0usize, 0usize, 0usize, false);
    let mut refused_last = false;
    for i in 1..=STEPS {
        let choice = rng.below(100);
        offset = match choice {
            _ if refused_last && matches!(habit, Habit::Careful) => held + rng.below(cap / 2),
            0..=7 => offset,
            8..=19 => offset.saturating_sub(rng.below(cap)),
            20..=27 => offset + cap + rng.below(900),
            _ => offset + 1 + rng.below(cap),
        }
        .min(max);
        let view = picture(&dress.view(&doc, offset, i as u64));
        let step = stitcher.push(view, reading(i, offset));
        refused_last = matches!(step, Step::Refused(_));
        lost |= refused_last;
        if !refused_last {
            held = offset;
        }
        if matches!(step, Step::Appended { .. }) {
            reached = reached.max(offset);
        }
    }
    let stitched = stitcher.finish().expect("enough memory");
    tally.add(&Walked {
        seed,
        dress: &dress,
        doc: &doc,
        stitched: &stitched,
        reached,
        refused: lost,
    });
}

fn walks(from: u64, count: u64, habit: Habit, source: bool) -> Tally {
    Tally::of(from, count, |seed, tally| walk(seed, habit, source, tally))
}

#[test]
fn short_random_walks_are_never_wrong_in_silence() {
    for source in [false, true] {
        for habit in [Habit::Careful, Habit::Careless] {
            let tally = walks(DEVELOPMENT, 42, habit, source);
            tally.report("short");
            tally.assert_no_unexplained(source);
        }
    }
}

#[test]
#[ignore = "1,200 runs of each kind; run once in release"]
fn all_random_walks() {
    for (name, habit) in [("careful", Habit::Careful), ("careless", Habit::Careless)] {
        for source in [false, true] {
            walks(REPORT, 1200, habit, source).report(&format!("{name} source={source}"));
        }
    }
}
