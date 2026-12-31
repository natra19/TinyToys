use tt_core::capture::Rect;

use super::*;

#[test]
fn eight_pins_fit_and_a_closed_one_makes_room() {
    let budget = Budget::default();
    let mut slots: Vec<Slot> = (0..MAX_PINS)
        .map(|_| budget.reserve(100).expect("room"))
        .collect();
    assert_eq!(budget.reserve(100).err(), Some(Refused::Full));
    slots.pop();
    let again = budget.reserve(100);
    assert!(again.is_ok());
}

#[test]
fn the_pixels_of_all_pins_are_limited_together() {
    let budget = Budget::default();
    let first = budget.reserve(MAX_PIXELS - 10).expect("room");
    assert_eq!(budget.reserve(11).err(), Some(Refused::Full));
    assert!(budget.reserve(10).is_ok());
    drop(first);
    assert_eq!(budget.used(), (0, 0));
    assert_eq!(
        budget.reserve(MAX_PIXELS + 1).err(),
        Some(Refused::TooLarge)
    );
}

#[test]
fn zoom_stops_at_25_and_400_and_opacity_at_30_and_100() {
    let small = (400, 300);
    assert_eq!(zoomed(small, 100, 1), 125);
    assert_eq!(zoomed(small, 100, -1), 75);
    assert_eq!(zoomed(small, 400, 1), 400);
    assert_eq!(zoomed(small, 25, -1), 25);
    assert_eq!(faded(100, 1), 100);
    assert_eq!(faded(100, -1), 90);
    assert_eq!(faded(30, -1), 30);
}

#[test]
fn a_picture_larger_than_the_screen_starts_smaller() {
    assert_eq!(first_zoom((800, 600), (1920, 1040)), 100);
    assert_eq!(first_zoom((3840, 2160), (1920, 1040)), 33);
    assert_eq!(first_zoom((1000, 30_000), (1920, 1040)), 25);
}

#[test]
fn a_small_picture_sits_in_the_middle_of_a_window_that_holds_the_bar() {
    let small = layout((40, 20), 100, 2, (240, 48));
    assert_eq!(small.window, (240, 48));
    assert_eq!((small.x, small.y, small.picture), (100, 14, (40, 20)));
    let large = layout((600, 400), 50, 2, (240, 48));
    assert_eq!(large.window, (304, 204));
    assert_eq!((large.x, large.y), (2, 2));
}

#[test]
fn zoom_stops_before_the_window_is_too_long_or_holds_too_many_pixels() {
    let end = |picture: (u32, u32)| {
        let mut percent = first_zoom(picture, (1920, 1040));
        loop {
            let next = zoomed(picture, percent, 1);
            if next == percent {
                return percent;
            }
            percent = next;
        }
    };
    // a long capture: 75 % is 15,000 px high, 100 % would be 20,000
    assert_eq!(end((1200, 20_000)), 75);
    // a full screen: 200 % is 33 megapixels
    assert_eq!(end((1920, 1080)), 200);
    assert_eq!(end((7000, 5700)), 50);
    for picture in [(1200, 20_000), (1920, 1080), (6300, 6300), (1330, 30_000)] {
        let (width, height) = scaled(picture, end(picture));
        assert!(width <= MAX_SIDE && height <= MAX_SIDE, "{picture:?}");
        assert!(u64::from(width) * u64::from(height) <= MAX_SHOWN_PIXELS);
    }
    // so long that even the smallest step is too much
    assert_eq!(first_zoom((100, 400_000), (1920, 1040)), 4);
    assert_eq!(zoomed((100, 400_000), 4, 1), 4);
    assert!(layout((1, 40_000_000), 1, 2, (248, 48)).window.1 <= MAX_SIDE + 4);
}

#[test]
fn the_point_under_the_pointer_stays_when_zooming() {
    let old = layout((600, 400), 100, 2, (248, 48));
    let new = layout((600, 400), 50, 2, (248, 48));
    // the pointer 3/4 across and down the picture, at screen 1452, 802
    let to = anchored((1000, 500), &old, &new, (452, 302));
    let under = (to.0 + i64::from(new.x) + 225, to.1 + i64::from(new.y) + 150);
    assert_eq!(under, (1452, 802));
}

#[test]
fn part_of_a_pin_stays_on_the_screen() {
    let work = Rect::from_edges(0, 0, 1920, 1040);
    assert_eq!(kept((5000, -900), (800, 600), work, 48), (1872, -552));
    assert_eq!(kept((-900, 2000), (800, 600), work, 48), (-752, 992));
    assert_eq!(kept((100, 100), (800, 600), work, 48), (100, 100));
}
