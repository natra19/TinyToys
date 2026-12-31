use super::*;

/// Two tiles over one wide row, and a tile far to the right.
fn rects() -> Vec<Rect> {
    vec![
        Rect::new(0.0, 0.0, 80.0, 72.0),
        Rect::new(82.0, 0.0, 80.0, 72.0),
        Rect::new(0.0, 74.0, 80.0, 72.0),
        Rect::new(300.0, 100.0, 80.0, 32.0),
    ]
}

#[test]
fn moves_to_the_nearest_in_the_direction() {
    let go = |from, direction| navigate(&rects(), from, direction);
    assert_eq!(go(0, Direction::Right), Move::To(1));
    assert_eq!(go(0, Direction::Down), Move::To(2));
    assert_eq!(go(1, Direction::Left), Move::To(0));
    assert_eq!(go(2, Direction::Right), Move::To(3));
    assert_eq!(go(2, Direction::Up), Move::To(0));
    assert_eq!(go(3, Direction::Up), Move::To(1));
}

#[test]
fn edges_stay_or_go_to_the_filter() {
    assert_eq!(navigate(&rects(), 1, Direction::Up), Move::Filter);
    assert_eq!(navigate(&rects(), 0, Direction::Left), Move::Stay);
    assert_eq!(navigate(&rects(), 9, Direction::Up), Move::Stay);
}
