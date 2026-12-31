use super::*;

fn frame() -> CropFrame {
    CropFrame::new(Rect::from_edges(100, 200, 500, 1200))
}

fn at(x: i32, y: i32) -> Point {
    Point { x, y }
}

fn drag(frame: &mut CropFrame, from: Point, to: Point) -> Rect {
    frame.pressed(from, 6);
    frame.moved(to);
    frame.released();
    frame.rect()
}

#[test]
fn an_edge_and_a_corner_follow_the_pointer_but_stay_on_the_picture() {
    let mut f = frame();
    assert_eq!(
        drag(&mut f, at(101, 700), at(151, 900)),
        Rect::from_edges(150, 200, 500, 1200)
    );
    assert_eq!(
        drag(&mut f, at(498, 1198), at(9000, 900)),
        Rect::from_edges(150, 200, 500, 902)
    );
    // never thinner than the least side
    assert_eq!(drag(&mut f, at(150, 500), at(9000, 500)).width, 8);
}

#[test]
fn the_middle_moves_the_frame_and_a_press_outside_does_nothing() {
    let mut f = frame();
    drag(&mut f, at(500, 1200), at(300, 700));
    assert_eq!(
        drag(&mut f, at(200, 400), at(9000, 9000)),
        Rect::from_edges(300, 700, 500, 1200)
    );
    // Esc during a drag puts it back
    let before = f.rect();
    f.pressed(at(400, 900), 6);
    f.moved(at(350, 850));
    assert!(f.cancel());
    assert_eq!(f.rect(), before);
    f.pressed(at(110, 210), 6);
    assert!(!f.cancel(), "a press outside takes nothing");
}

#[test]
fn arrows_move_and_ctrl_arrows_resize() {
    let mut f = frame();
    f.nudge(-10, -10, false);
    assert_eq!(f.rect(), Rect::from_edges(100, 200, 500, 1200));
    f.nudge(-10, -1, true);
    assert_eq!(f.rect(), Rect::from_edges(100, 200, 490, 1199));
    f.nudge(1, 1, false);
    assert_eq!(f.rect(), Rect::from_edges(101, 201, 491, 1200));
}
