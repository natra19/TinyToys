use super::*;

fn screen(path: &str, x: i32, primary: bool) -> Screen {
    Screen {
        path: path.to_owned(),
        bounds: Rect {
            x,
            y: 0,
            width: 1000,
            height: 800,
        },
        primary,
        dpi: 96,
    }
}

#[test]
fn each_anchor_is_twelve_pixels_inside_the_bounds() {
    let bounds = screen("left", -1000, false).bounds;
    let at = |corner| position(bounds, (200, 40), corner, 0, 0, 96);
    for (corner, x, y) in [
        (OverlayCorner::TopLeft, -988, 12),
        (OverlayCorner::TopCenter, -600, 12),
        (OverlayCorner::TopRight, -212, 12),
        (OverlayCorner::MiddleLeft, -988, 380),
        (OverlayCorner::MiddleRight, -212, 380),
        (OverlayCorner::BottomLeft, -988, 748),
        (OverlayCorner::BottomCenter, -600, 748),
        (OverlayCorner::BottomRight, -212, 748),
    ] {
        assert_eq!(at(corner), Point { x, y }, "{corner:?}");
    }
}

#[test]
fn offsets_are_scaled_by_the_monitor_and_clamped_to_it() {
    let bounds = screen("left", -1000, false).bounds;
    let at = |x, y, dpi| position(bounds, (200, 40), OverlayCorner::TopLeft, x, y, dpi);
    assert_eq!(at(10, 20, 96), Point { x: -978, y: 32 });
    assert_eq!(at(10, 20, 144), Point { x: -973, y: 42 });
    assert_eq!(at(-500, -500, 96), Point { x: -1000, y: 0 });
    assert_eq!(at(4000, 4000, 192), Point { x: -200, y: 760 });
}

#[test]
fn a_missing_monitor_falls_back_to_the_primary() {
    let screens = [screen("a", 0, false), screen("b", 1000, true)];
    let path = |setting: &OverlayMonitor, active| {
        choose(&screens, setting, active).map(|s| s.path.clone())
    };
    let fixed = OverlayMonitor::Device("a".to_owned());
    assert_eq!(path(&fixed, Some("b")), Some("a".to_owned()));
    let gone = OverlayMonitor::Device("c".to_owned());
    assert_eq!(path(&gone, Some("a")), Some("b".to_owned()));
    assert_eq!(
        path(&OverlayMonitor::Active, Some("a")),
        Some("a".to_owned())
    );
    assert_eq!(path(&OverlayMonitor::Active, None), Some("b".to_owned()));
    assert_eq!(choose(&[], &fixed, None), None);
}
