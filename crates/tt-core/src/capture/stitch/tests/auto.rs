//! Random captures as automatic mode makes them: the wheel only goes down, its steps grow up
//! to the cap, some frames are caught in the middle of a smooth scroll, images load late, and
//! the last step is short.

use std::time::Duration;

use super::super::{Extent, Reading, Step, Stitcher, Wheel};
use super::page::*;
use super::tally::{DEVELOPMENT, REPORT, Tally, Walked};
use super::walks::dress;

const LENGTH: usize = 2400;
/// Sends before a walk is given up.
const SENDS: usize = 300;
/// Settled frames tried after a refusal before TinyToys stops.
const PATIENCE: usize = 3;
const BOX_HEIGHT: usize = 120;
const BOX_X: std::ops::Range<usize> = 60..260;

#[derive(Clone, Copy, Debug)]
pub(super) enum Source {
    ScrollBar,
    WheelOnly,
    None,
}

/// A placeholder on the page that turns into a picture after it was on screen.
struct Lazy {
    top: usize,
    /// Frames that showed it.
    seen: usize,
    wait: usize,
}

struct Screen {
    /// The page as it is now.
    now: Sheet,
    /// The page as a correct picture shows it: loaded where an accepted frame showed it so.
    shown: Sheet,
    lazy: Vec<Lazy>,
    dress: Dress,
    frames: usize,
}

fn art(sheet: &mut Sheet, top: usize, rows: std::ops::Range<usize>) {
    let mut picture = Sheet::white(WIDTH, BOX_HEIGHT);
    for line in 0..BOX_HEIGHT / 20 {
        picture.words(BOX_X, line * 20, (top + line) as u64 + 900);
    }
    sheet.fill(BOX_X, rows, |x, y| picture.pixels[(y - top) * WIDTH + x]);
}

impl Screen {
    fn new(seed: u64, button: bool, rng: &mut Rng) -> Self {
        let mut now = page(KINDS[seed as usize % KINDS.len()], LENGTH, seed % 11);
        let mut dress = dress(rng);
        dress.button = button.then(|| [VIEW - 130, VIEW / 2 - 20][rng.below(2)]);
        let mut lazy = Vec::new();
        if rng.below(4) == 0 {
            for top in [600, 1300, 1900] {
                now.fill(BOX_X, top..top + BOX_HEIGHT, |_, _| 200);
                let wait = 1 + rng.below(3);
                lazy.push(Lazy { top, seen: 0, wait });
            }
        }
        Self {
            shown: now.clone(),
            now,
            lazy,
            dress,
            frames: 0,
        }
    }

    /// Takes a frame at `offset`, after the images that were long enough on screen loaded.
    fn grab(&mut self, offset: usize) -> Sheet {
        self.frames += 1;
        for lazy in &mut self.lazy {
            if lazy.top < offset + VIEW && lazy.top + BOX_HEIGHT > offset {
                if lazy.seen == lazy.wait {
                    art(&mut self.now, lazy.top, lazy.top..lazy.top + BOX_HEIGHT);
                }
                lazy.seen += 1;
            }
        }
        self.dress.view(&self.now, offset, self.frames as u64)
    }

    fn accepted(&mut self, offset: usize) {
        let from = offset + self.dress.header;
        let to = offset + VIEW - self.dress.footer;
        for lazy in self.lazy.iter().filter(|l| l.seen > l.wait) {
            let rows = lazy.top.max(from)..(lazy.top + BOX_HEIGHT).min(to);
            art(&mut self.shown, lazy.top, rows);
        }
    }
}

struct Capture {
    screen: Screen,
    stitcher: Stitcher,
    source: Source,
    notches: f64,
    time: Duration,
    reached: usize,
    refused: bool,
}

impl Capture {
    fn reading(&self, at: usize) -> Reading {
        let extent = matches!(self.source, Source::ScrollBar).then(|| Extent {
            position: at as f64,
            view: VIEW as f64,
            total: LENGTH as f64,
            viewport_px: VIEW as u32,
        });
        let wheel = (!matches!(self.source, Source::None)).then_some(Wheel {
            notches: self.notches,
        });
        Reading {
            at: self.time,
            extent,
            wheel,
        }
    }

    /// Pushes the view at `offset`; the scroll bar may already be at `read`.
    fn push(&mut self, offset: usize, read: usize) -> Step {
        self.time += Duration::from_millis(400);
        let view = picture(&self.screen.grab(offset));
        let step = self.stitcher.push(view, self.reading(read));
        match step {
            Step::Refused(_) => self.refused = true,
            _ => self.screen.accepted(offset),
        }
        if matches!(step, Step::Appended { .. }) {
            self.reached = self.reached.max(offset);
        }
        step
    }

    /// The frame once the scroll has settled; `None` when TinyToys gives up.
    fn settled(&mut self, offset: usize) -> Option<Step> {
        for _ in 0..PATIENCE {
            let step = self.push(offset, offset);
            if !matches!(step, Step::Refused(_)) {
                return Some(step);
            }
        }
        None
    }

    fn scroll(&mut self, rng: &mut Rng) {
        let dress = &self.screen.dress;
        let cap = (VIEW - dress.header - dress.footer) / 4;
        let half_notch = 16 + rng.below(20);
        let max = LENGTH - VIEW;
        let (mut offset, mut halves) = (0, 1);
        for _ in 0..SENDS {
            self.notches += halves as f64 / 2.0;
            let target = (offset + halves * half_notch).min(max);
            if rng.below(4) == 0 && target > offset {
                let caught = offset + (target - offset) * (20 + rng.below(70)) / 100;
                // The scroll bar is read a moment later than the pixels.
                self.push(caught, caught + rng.below((target - caught) / 2));
            }
            let Some(step) = self.settled(target) else {
                return;
            };
            match step {
                Step::Finished | Step::Full => return,
                Step::Appended { .. } if (halves + 1) * half_notch <= cap * 85 / 100 => halves += 1,
                _ => {}
            }
            offset = target;
        }
    }
}

fn walk(seed: u64, source: Source, button: bool, tally: &mut Tally) {
    let mut rng = Rng(seed);
    let mut screen = Screen::new(seed, button, &mut rng);
    let first = picture(&screen.grab(0));
    let reading = Reading {
        wheel: (!matches!(source, Source::None)).then_some(Wheel { notches: 0.0 }),
        extent: matches!(source, Source::ScrollBar).then_some(Extent {
            position: 0.0,
            view: VIEW as f64,
            total: LENGTH as f64,
            viewport_px: VIEW as u32,
        }),
        ..Reading::default()
    };
    let stitcher = Stitcher::new(first, reading, automatic()).expect("tall enough");
    let mut capture = Capture {
        screen,
        stitcher,
        source,
        notches: 0.0,
        time: Duration::ZERO,
        reached: 0,
        refused: false,
    };
    capture.scroll(&mut rng);
    let stitched = capture.stitcher.finish().expect("enough memory");
    tally.add(&Walked {
        seed,
        dress: &capture.screen.dress,
        doc: &capture.screen.shown,
        stitched: &stitched,
        reached: capture.reached,
        refused: capture.refused,
    });
}

fn walks(from: u64, count: u64, source: Source, button: bool) -> Tally {
    Tally::of(from, count, |seed, tally| walk(seed, source, button, tally))
}

#[test]
fn short_automatic_captures_are_never_wrong_in_silence() {
    for source in [Source::ScrollBar, Source::WheelOnly, Source::None] {
        for button in [false, true] {
            let tally = walks(DEVELOPMENT, 42, source, button);
            tally.report(&format!("auto {source:?} button={button}"));
            tally.assert_no_unexplained(matches!(source, Source::ScrollBar));
        }
    }
}

#[test]
#[ignore = "1,200 runs of each kind; run once in release"]
fn all_automatic_captures() {
    for source in [Source::ScrollBar, Source::WheelOnly, Source::None] {
        for button in [false, true] {
            walks(REPORT, 1200, source, button).report(&format!("auto {source:?} button={button}"));
        }
    }
}

/// Walks that once joined wrongly: a side bar proving that a moved view stood still, page
/// columns taken for part of it, images loading beside it, something floating over a blank end.
#[test]
fn captures_that_were_once_wrong_stay_right_or_marked() {
    let right = Tally::of(0, 1, |_, tally| {
        for seed in [1, 55, 113, 191, 319, 392, 405, 835, 1042] {
            walk(seed, Source::None, false, tally);
        }
    });
    assert_eq!(right.right, right.runs, "{right:?}");
    let marked = Tally::of(0, 1, |_, tally| {
        for seed in [2, 23] {
            walk(seed, Source::ScrollBar, true, tally);
        }
    });
    assert_eq!(marked.wrong_marked, marked.runs, "{marked:?}");
}
