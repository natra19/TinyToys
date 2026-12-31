//! The spike's scenarios: each joins exactly, refuses, or says where to look.

use super::super::{Doubt, Refusal, Step, Stitched, Stitcher};
use super::super::{MAX_BYTES, MAX_ROWS, Options, StitchError};
use super::page::*;
use crate::capture::picture::Picture;

const LENGTH: usize = 2200;
const BOTTOM: usize = LENGTH - VIEW;

fn assert_exact(doc: &Sheet, dress: &Dress, run: &Run, reached: usize) {
    let picture = &run.stitched.picture;
    assert_eq!(picture.height() as usize, reached + VIEW, "{:?}", run.steps);
    let wrong = dress.wrong_rows(doc, picture);
    assert!(wrong.is_empty(), "wrong rows {:?}..", wrong.first());
}

/// Joined rows are right, however far they got.
fn assert_prefix(doc: &Sheet, dress: &Dress, stitched: &Stitched) {
    let wrong = dress.wrong_rows(doc, &stitched.picture);
    assert!(wrong.is_empty(), "wrong rows {:?}..", wrong.first());
}

fn marked(stitched: &Stitched, doubt: Doubt) -> bool {
    stitched.marks.iter().any(|m| m.doubt == doubt)
}

fn exact_scenario(kind: Kind, dress: Dress) {
    let doc = page(kind, LENGTH, 1);
    let run = run(&doc, &dress, &down(BOTTOM, 67), false);
    assert_exact(&doc, &dress, &run, BOTTOM);
    assert!(run.stitched.marks.is_empty(), "{:?}", run.stitched.marks);
    assert!(run.stitched.warnings.unconfirmed);
    assert!(!run.stitched.warnings.lost);
}

#[test]
fn plain_and_blank_gapped_pages_join_exactly() {
    exact_scenario(Kind::Text, Dress::default());
    exact_scenario(Kind::BlankGaps, Dress::default());
}

#[test]
fn a_sticky_header_and_footer_appear_once() {
    let header = Dress {
        header: 60,
        ..Dress::default()
    };
    exact_scenario(Kind::Text, header.clone());
    let footer = Dress {
        footer: 40,
        ..Dress::default()
    };
    exact_scenario(Kind::Text, footer);
    exact_scenario(
        Kind::Text,
        Dress {
            footer: 60,
            ..header
        },
    );
}

#[test]
fn a_shrinking_or_hiding_header_does_not_survive_inside() {
    for after in [40, 0] {
        exact_scenario(
            Kind::Text,
            Dress {
                header: 80,
                header_after: Some(after),
                ..Dress::default()
            },
        );
    }
}

#[test]
fn a_side_bar_and_a_scroll_bar_are_left_out_of_matching() {
    exact_scenario(
        Kind::Text,
        Dress {
            side_bar: true,
            header: 40,
            ..Dress::default()
        },
    );
    exact_scenario(
        Kind::Text,
        Dress {
            scroll_bar: true,
            ..Dress::default()
        },
    );
}

#[test]
fn an_animated_box_only_changes_itself() {
    let doc = page(Kind::Text, LENGTH, 1);
    let dress = Dress {
        video: Some(500),
        ..Dress::default()
    };
    let run = run(&doc, &dress, &down(BOTTOM, 67), false);
    assert_exact(&doc, &dress, &run, BOTTOM);
}

#[test]
fn a_button_in_a_corner_stays_out_but_for_a_marked_copy_at_the_end() {
    let doc = page(Kind::Text, LENGTH, 1);
    let dress = Dress {
        button: Some(VIEW - 60),
        ..Dress::default()
    };
    for source in [false, true] {
        let run = run(&doc, &dress, &down(BOTTOM, 41), source);
        assert_eq!(run.stitched.picture.height() as usize, LENGTH);
        let wrong = dress.wrong_rows(&doc, &run.stitched.picture);
        assert!(wrong.iter().all(|&y| y >= LENGTH - 60), "{wrong:?}");
        let marks = &run.stitched.marks;
        assert!(marked(&run.stitched, Doubt::Floating), "{marks:?}");
        assert!(
            marks.iter().all(|m| m.top as usize >= LENGTH - 80),
            "{marks:?}"
        );
    }
}

#[test]
fn a_button_across_the_middle_is_marked_wherever_it_is_copied() {
    let doc = page(Kind::Text, LENGTH, 1);
    let dress = Dress {
        button: Some(VIEW / 2 - 24),
        ..Dress::default()
    };
    for source in [false, true] {
        let run = run(&doc, &dress, &down(BOTTOM, 41), source);
        let wrong = dress.wrong_rows(&doc, &run.stitched.picture);
        assert!(!wrong.is_empty());
        for row in wrong {
            let covered =
                run.stitched.marks.iter().any(|m| {
                    m.doubt == Doubt::Floating && (m.top..m.bottom).contains(&(row as u32))
                });
            assert!(covered, "row {row} is not marked");
        }
    }
}

#[test]
fn a_blank_stretch_taller_than_the_view_refuses() {
    let doc = page(Kind::BlankHuge, 2600, 1);
    let run = run(&doc, &Dress::default(), &down(2200, 67), false);
    assert!(run.refused());
    assert!(run.stitched.warnings.lost);
    assert_prefix(&doc, &Dress::default(), &run.stitched);
}

#[test]
fn identical_rows_and_near_identical_cards_refuse() {
    for kind in [Kind::Rows, Kind::Cards] {
        let doc = page(kind, LENGTH, 1);
        let run = run(&doc, &Dress::default(), &down(BOTTOM, 67), false);
        assert!(run.refused(), "{kind:?} {:?}", run.steps);
        assert_prefix(&doc, &Dress::default(), &run.stitched);
    }
}

#[test]
fn log_lines_that_differ_in_a_number_are_never_joined_wrongly() {
    let doc = page(Kind::Log, LENGTH, 1);
    let run = run(&doc, &Dress::default(), &down(BOTTOM, 67), false);
    assert_prefix(&doc, &Dress::default(), &run.stitched);
    let complete = run.stitched.picture.height() as usize == LENGTH;
    assert!(complete || run.stitched.warnings.lost, "{:?}", run.steps);
}

#[test]
fn a_step_over_a_quarter_of_the_view_is_refused_and_scrolling_back_recovers() {
    let doc = page(Kind::Text, LENGTH, 1);
    let run = run(&doc, &Dress::default(), &[0, 80, 260, 100, 180, 260], false);
    assert_eq!(run.steps[1], Step::Refused(Refusal::TooFar));
    assert_exact(&doc, &Dress::default(), &run, 260);
    assert!(run.stitched.warnings.lost);
    assert!(marked(&run.stitched, Doubt::AfterLoss));
}

#[test]
fn uneven_steps_back_and_forth_and_a_last_short_one() {
    let doc = page(Kind::Text, 1000, 1);
    let offsets = [
        0, 70, 140, 190, 110, 60, 119, 190, 200, 270, 215, 290, 365, 440, 515, 590, 600,
    ];
    let dress = Dress {
        header: 40,
        footer: 40,
        ..Dress::default()
    };
    let run = run(&doc, &dress, &offsets, false);
    assert!(!run.refused(), "{:?}", run.steps);
    assert_exact(&doc, &dress, &run, 600);
}

#[test]
fn a_view_above_the_first_frame_is_refused() {
    let doc = page(Kind::Text, 1000, 1);
    let run = run(&doc, &Dress::default(), &[100, 40], false);
    assert_eq!(run.steps, [Step::Refused(Refusal::AboveStart)]);
}

#[test]
fn three_unmoved_frames_over_a_second_finish() {
    let doc = page(Kind::Text, 1000, 1);
    let run = run(&doc, &Dress::default(), &[0, 80, 80, 80, 80, 80], false);
    assert_eq!(run.steps[1..4], [Step::Unchanged; 3]);
    assert_eq!(run.steps[4], Step::Finished);
    assert_exact(&doc, &Dress::default(), &run, 80);
}

/// The page with grey boxes that turn into pictures one frame after they are first seen.
fn lazy(doc: &Sheet, loaded_to: usize) -> Sheet {
    let mut sheet = doc.clone();
    for (i, top) in (500..2000).step_by(500).enumerate() {
        if top + 40 < loaded_to {
            let mut art = Sheet::white(WIDTH, 120);
            for line in 0..6 {
                art.words(60..260, line * 20, 900 + (i * 10 + line) as u64);
            }
            sheet.fill(60..260, top..top + 120, |x, y| {
                art.pixels[(y - top) * WIDTH + x]
            });
        } else {
            sheet.fill(60..260, top..top + 120, |_, _| 200);
        }
    }
    sheet
}

fn lazy_run(loads: bool) -> (Sheet, Stitched) {
    let doc = page(Kind::Text, LENGTH, 1);
    let first = picture(&Dress::default().view(&lazy(&doc, VIEW), 0, 0));
    let mut stitcher = Stitcher::new(first, at(0), manual()).expect("tall enough");
    let offsets = down(BOTTOM, 41);
    for (i, &offset) in offsets.iter().enumerate().skip(1) {
        let loaded_to = match loads {
            // The box enters at the bottom as a placeholder and loads a moment later.
            true => offsets[i - 1] + VIEW,
            // Only the first box ever loads.
            false => (offsets[i - 1] + VIEW).min(800),
        };
        let view = picture(&Dress::default().view(&lazy(&doc, loaded_to), offset, 0));
        stitcher.push(view, at(i));
    }
    let shown = if loads { LENGTH } else { 800 };
    (lazy(&doc, shown), stitcher.finish().expect("enough memory"))
}

#[test]
fn late_images_replace_their_placeholders() {
    let (expected, stitched) = lazy_run(true);
    assert_eq!(stitched.picture.height() as usize, LENGTH);
    let wrong = Dress::default().wrong_rows(&expected, &stitched.picture);
    assert!(wrong.is_empty(), "{:?}..{:?}", wrong.first(), wrong.last());
    assert!(!stitched.warnings.images_missing);
}

#[test]
fn placeholders_that_never_load_are_warned_about() {
    let (_, stitched) = lazy_run(false);
    assert!(stitched.warnings.images_missing);
}

#[test]
fn too_small_a_frame_and_a_changed_size_are_refused() {
    let low = picture(&Sheet::white(WIDTH, 199));
    let refused = Stitcher::new(low, at(0), manual()).err();
    assert_eq!(refused, Some(StitchError::TooShort));
    let first = picture(&Sheet::white(WIDTH, VIEW));
    let mut stitcher = Stitcher::new(first, at(0), manual()).expect("tall enough");
    let step = stitcher.push(picture(&Sheet::white(WIDTH, 300)), at(1));
    assert_eq!(step, Step::Refused(Refusal::SizeChanged));
}

#[test]
fn the_picture_stops_at_the_longest_height() {
    let doc = page(Kind::Text, 31_000, 1);
    let dress = Dress {
        footer: 40,
        ..Dress::default()
    };
    let run = run(&doc, &dress, &down(30_200, 80), false);
    assert_eq!(run.steps.last(), Some(&Step::Full));
    assert_eq!(run.stitched.picture.height(), MAX_ROWS);
    assert_prefix(&doc, &dress, &run.stitched);
}

#[test]
fn a_wide_frame_is_full_before_the_longest_height() {
    let first = picture(&Sheet::white(3840, VIEW));
    let stitcher = Stitcher::new(first, at(0), manual()).expect("tall enough");
    let held = (u64::from(stitcher.max_height()) + 2 * VIEW as u64) * 3840 * 4;
    assert!(held <= MAX_BYTES && held + 3840 * 4 > MAX_BYTES, "{held}");
    assert!(stitcher.max_height() < MAX_ROWS);
}

/// The page with a scroll bar 40 px wide at its right edge.
fn wide_bar(doc: &Sheet, offset: usize) -> Picture {
    let mut view = Dress::default().view(doc, offset, 0);
    let thumb = offset / 8;
    view.fill(WIDTH - 40..WIDTH, 0..VIEW, |x, y| {
        let shade = if (thumb..thumb + 60).contains(&y) {
            100
        } else {
            220
        };
        shade + (x % 3) as u8
    });
    picture(&view)
}

#[test]
fn a_wider_margin_leaves_a_wide_scroll_bar_out() {
    let mut doc = page(Kind::Text, LENGTH, 1);
    // Text right up to the bar, so that only the margin keeps the thumb out of matching.
    doc.fill(0..WIDTH, 0..LENGTH, |x, y| {
        if x >= 270 && y % 20 < 4 { 90 } else { 255 }
    });
    for line in 0..LENGTH / 20 {
        doc.words(40..270, line * 20, 500 + line as u64);
    }
    let options = Options {
        margin: 40,
        ..manual()
    };
    let mut stitcher = Stitcher::new(wide_bar(&doc, 0), at(0), options).expect("tall enough");
    for (i, offset) in down(600, 60).into_iter().enumerate().skip(1) {
        let step = stitcher.push(wide_bar(&doc, offset), at(i));
        assert_eq!(step, Step::Appended { rows: 60 });
    }
    assert_eq!(
        stitcher.finish().expect("enough memory").picture.height() as usize,
        600 + VIEW
    );
}
