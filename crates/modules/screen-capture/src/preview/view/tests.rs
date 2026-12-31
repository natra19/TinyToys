use tt_core::capture::stitch::{Doubt, Mark};

use super::*;

/// A long picture in an 800 by 600 canvas with 12 px around it.
fn long() -> View {
    View::new((1552, 30_000), (800, 600), 12)
}

#[test]
fn opens_fitted_to_the_width() {
    let view = long();
    assert_eq!(view.percent(), 50);
    assert_eq!(view.scaled(), (776, 15_000));
    assert_eq!(view.seen(), (776, 576));
    assert_eq!(view.origin(), (12, 12));
}

#[test]
fn a_small_picture_is_not_blown_up_and_is_centred() {
    let view = View::new((200, 100), (800, 600), 12);
    assert_eq!(view.percent(), 100);
    assert_eq!(view.origin(), (300, 12));
}

#[test]
fn zoom_stays_between_10_and_400_percent() {
    let mut view = long();
    for _ in 0..20 {
        view.step(1, view.centre());
    }
    assert_eq!(view.percent(), 400);
    for _ in 0..20 {
        view.step(-1, view.centre());
    }
    assert_eq!(view.percent(), 10);
}

#[test]
fn zoom_keeps_the_point_under_the_pointer() {
    let mut view = long();
    view.set_zoom(1.0, (400, 300));
    view.scroll_to(100, 5000);
    let row = f64::from(view.scroll.1 + 300 - 12) / view.zoom;
    view.set_zoom(2.0, (400, 300));
    let after = f64::from(view.scroll.1 + 300 - 12) / view.zoom;
    assert!((row - after).abs() <= 1.0, "{row} became {after}");
}

#[test]
fn scrolling_stops_at_the_ends() {
    let mut view = long();
    view.scroll_by(0, -50);
    assert_eq!(view.scroll, (0, 0));
    view.jump_to_end(true);
    assert_eq!(view.scroll, (0, 15_000 - 576));
    view.page(1);
    assert_eq!(view.scroll.1, 15_000 - 576);
    view.page(-1);
    assert_eq!(view.scroll.1, 15_000 - 576 - 518);
}

#[test]
fn a_fitted_picture_follows_the_window() {
    let mut view = long();
    view.resize((412, 600));
    assert_eq!(view.percent(), 25);
    view.set_zoom(1.0, view.centre());
    view.resize((800, 600));
    assert_eq!(view.percent(), 100);
}

#[test]
fn the_overview_shows_all_of_it() {
    let view = long();
    let overview = Overview::new(view.picture, (64, 600));
    assert_eq!(overview.size, (31, 600));
    assert_eq!(overview.view_box(&view, 8), (0, 23));
    let mut at_end = view;
    at_end.jump_to_end(true);
    let (top, height) = overview.view_box(&at_end, 8);
    assert_eq!(top + height, 600);
    assert!((overview.row_at(300) - 15_000.0).abs() < 1.0);
}

fn mark(top: u32) -> Mark {
    Mark {
        top,
        bottom: top + 32,
        doubt: Doubt::AfterLoss,
    }
}

#[test]
fn f8_goes_round_the_places_both_ways() {
    let mut view = long();
    let mut places = Places::new(&[mark(1000), mark(10_000), mark(20_000)], 0, 30_000);
    assert_eq!(places.label(), "Check 3 places");
    let middle = |view: &View| (f64::from(view.scroll.1) + 288.0) / view.zoom;
    for expected in [1016.0, 10_016.0, 20_016.0, 1016.0] {
        places.jump(false, &mut view);
        assert!((middle(&view) - expected).abs() <= 2.0);
    }
    places.jump(true, &mut view);
    assert!((middle(&view) - 20_016.0).abs() <= 2.0);
}

#[test]
fn places_outside_the_crop_are_left_out() {
    let places = Places::new(&[mark(10), mark(500), mark(5000)], 100, 1000);
    assert_eq!(places.rows(), [(400, 432)]);
    assert_eq!(places.label(), "Check 1 place");
    assert_eq!(Places::default().label(), "");
}
