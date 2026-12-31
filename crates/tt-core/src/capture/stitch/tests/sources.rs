//! The second position source: confirming, disagreeing, missing, and the wheel.

use super::super::{Doubt, Extent, Options, Reading, Refusal, Step, Stitched, Stitcher, Wheel};
use super::page::*;

fn doc() -> Sheet {
    page(Kind::Text, 2200, 1)
}

fn start(doc: &Sheet, reading: Reading, options: Options) -> Stitcher {
    let first = picture(&Dress::default().view(doc, 0, 0));
    Stitcher::new(first, reading, options).expect("tall enough")
}

fn view(doc: &Sheet, offset: usize) -> crate::capture::picture::Picture {
    picture(&Dress::default().view(doc, offset, 0))
}

fn assert_right(doc: &Sheet, stitched: &Stitched, reached: usize) {
    assert_eq!(stitched.picture.height() as usize, reached + VIEW);
    assert!(
        Dress::default()
            .wrong_rows(doc, &stitched.picture)
            .is_empty()
    );
}

#[test]
fn a_source_that_agrees_leaves_no_warning() {
    let doc = doc();
    let run = run(&doc, &Dress::default(), &down(1800, 67), true);
    assert_right(&doc, &run.stitched, 1800);
    assert_eq!(run.stitched.warnings, Default::default());
}

#[test]
fn a_source_that_disagrees_refuses_the_frame_and_the_warning_stays() {
    let doc = doc();
    let mut stitcher = start(&doc, measured(0, &doc, 0), manual());
    let wrong = measured(1, &doc, 140);
    let step = stitcher.push(view(&doc, 80), wrong);
    assert_eq!(step, Step::Refused(Refusal::Disagrees));
    let step = stitcher.push(view(&doc, 80), measured(2, &doc, 80));
    assert_eq!(step, Step::Appended { rows: 80 });
    let stitched = stitcher.finish().expect("enough memory");
    assert!(stitched.warnings.lost);
    assert_right(&doc, &stitched, 80);
}

#[test]
fn identical_sections_jumped_between_are_refused_with_a_source() {
    let doc = page(Kind::Sections, 2200, 1);
    // From inside the first section to 60 px above the same place in the second.
    let run = run(
        &doc,
        &Dress::default(),
        &[0, 90, 180, 270, 360, 420, 500, 1040],
        true,
    );
    assert_eq!(run.steps.last(), Some(&Step::Refused(Refusal::Disagrees)));
}

#[test]
fn identical_sections_without_a_source_are_only_known_as_unconfirmed() {
    let doc = page(Kind::Sections, 2200, 1);
    // The honest limit: these frames are exactly those of a 60 px step back.
    let run = run(
        &doc,
        &Dress::default(),
        &[0, 90, 180, 270, 360, 420, 500, 1040],
        false,
    );
    assert!(!run.refused());
    assert!(run.stitched.warnings.unconfirmed);
}

#[test]
fn a_wheel_turned_the_other_way_refuses_the_alias() {
    let doc = page(Kind::Sections, 2200, 1);
    let reading = |i: usize, notches: f64| Reading {
        wheel: Some(Wheel { notches }),
        ..at(i)
    };
    let mut stitcher = start(&doc, reading(0, 0.0), manual());
    for (i, offset) in [90, 180, 270, 360, 420, 500].into_iter().enumerate() {
        stitcher.push(view(&doc, offset), reading(i + 1, offset as f64 / 100.0));
    }
    let step = stitcher.push(view(&doc, 1040), reading(7, 10.4));
    assert_eq!(step, Step::Refused(Refusal::Disagrees));
}

#[test]
fn a_source_whose_content_length_jumps_is_dropped() {
    let doc = doc();
    let longer = page(Kind::Text, 4400, 1);
    let mut stitcher = start(&doc, measured(0, &doc, 0), manual());
    // The position is nonsense, but the length doubled, so the source is not asked again.
    let step = stitcher.push(view(&doc, 80), measured(1, &longer, 900));
    assert_eq!(step, Step::Appended { rows: 80 });
    let step = stitcher.push(view(&doc, 160), measured(2, &longer, 20));
    assert_eq!(step, Step::Appended { rows: 80 });
    assert!(
        stitcher
            .finish()
            .expect("enough memory")
            .warnings
            .unconfirmed
    );
}

#[test]
fn an_automation_percentage_measures_pixels_and_knows_the_end() {
    let extent = Extent::from_percent(50.0, 20.0, 400).expect("scrolls");
    assert!((extent.position - 40.0).abs() < 1e-9);
    assert!(Extent::from_percent(-1.0, 100.0, 400).is_none());
    let doc = page(Kind::Text, 500, 1);
    let mut stitcher = start(&doc, measured(0, &doc, 0), manual());
    stitcher.push(view(&doc, 90), measured(1, &doc, 90));
    stitcher.push(view(&doc, 100), measured(2, &doc, 100));
    let step = stitcher.push(view(&doc, 100), measured(3, &doc, 100));
    assert_eq!(step, Step::Finished);
}

#[test]
fn the_wheel_is_calibrated_by_two_equal_steps_and_then_bounds_them() {
    let doc = doc();
    let reading = |i: usize, notches: f64| Reading {
        wheel: Some(Wheel { notches }),
        ..at(i)
    };
    let mut stitcher = start(&doc, reading(0, 0.0), automatic());
    for (i, offset) in [50, 100, 150].into_iter().enumerate() {
        let step = stitcher.push(view(&doc, offset), reading(i + 1, offset as f64 / 100.0));
        assert_eq!(step, Step::Appended { rows: 50 });
    }
    // One notch sent, more than one notch moved.
    let step = stitcher.push(view(&doc, 240), reading(4, 2.0));
    assert_eq!(step, Step::Refused(Refusal::Disagrees));
    // Caught on its way, then at the end of the page where the wheel does nothing.
    let step = stitcher.push(view(&doc, 170), reading(5, 2.0));
    assert_eq!(step, Step::Appended { rows: 20 });
    let step = stitcher.push(view(&doc, 170), reading(6, 3.0));
    assert_eq!(step, Step::Unchanged);
    let step = stitcher.push(view(&doc, 110), reading(7, 2.0));
    assert_eq!(step, Step::Refused(Refusal::Backwards));
}

/// The view with a few pixels shaded differently, as after being rasterised again.
fn noisy(doc: &Sheet, offset: usize) -> crate::capture::picture::Picture {
    let mut sheet = Dress::default().view(doc, offset, 0);
    let mut rng = Rng(offset as u64);
    for _ in 0..sheet.pixels.len() / 200 {
        let at = rng.below(sheet.pixels.len());
        sheet.pixels[at] = sheet.pixels[at].saturating_sub(6);
    }
    picture(&sheet)
}

#[test]
fn nearly_equal_frames_join_only_at_the_distance_a_source_measured() {
    let doc = doc();
    let mut alone = start(&doc, at(0), manual());
    assert_eq!(
        alone.push(noisy(&doc, 70), at(1)),
        Step::Refused(Refusal::NoMatch)
    );

    let mut stitcher = start(&doc, measured(0, &doc, 0), manual());
    let step = stitcher.push(noisy(&doc, 70), measured(1, &doc, 70));
    assert_eq!(step, Step::Appended { rows: 70 });
    // A source that is off by more than the frames allow finds nothing.
    let step = stitcher.push(noisy(&doc, 150), measured(2, &doc, 100));
    assert_eq!(step, Step::Refused(Refusal::NoMatch));
    let stitched = stitcher.finish().expect("enough memory");
    assert_eq!(stitched.marks.len(), 1);
    assert_eq!(stitched.marks[0].doubt, Doubt::Tolerant);
    assert_eq!(stitched.picture.height() as usize, 70 + VIEW);
}
