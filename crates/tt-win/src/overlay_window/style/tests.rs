use super::alpha;

#[test]
fn opacity_maps_to_the_window_alpha() {
    assert_eq!(alpha(100), 255);
    assert_eq!(alpha(85), 217);
    assert_eq!(alpha(70), 179);
    assert_eq!(alpha(200), 255);
}
