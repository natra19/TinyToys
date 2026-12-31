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
    }
}

#[test]
fn each_corner_is_twelve_pixels_inside_the_bounds() {
    let bounds = screen("left", -1000, false).bounds;
    let at = |corner| position(bounds, (200, 40), corner);
    assert_eq!(at(OverlayCorner::TopLeft), Point { x: -988, y: 12 });
    assert_eq!(at(OverlayCorner::TopRight), Point { x: -212, y: 12 });
    assert_eq!(at(OverlayCorner::BottomLeft), Point { x: -988, y: 748 });
    assert_eq!(at(OverlayCorner::BottomRight), Point { x: -212, y: 748 });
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
