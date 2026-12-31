use super::*;

#[test]
fn the_popup_is_centred_in_the_work_area_at_each_scale() {
    let width = popup_width(766.0, true, 1920, 1.0);
    assert_eq!(width, 824.0);
    assert_eq!(
        place_popup((0, 0, 1920, 1040), width, 546.0, 1.0),
        (548, 247, 824, 546)
    );
    assert_eq!(
        place_popup((1920, 40, 4800, 1600), width, 546.0, 1.5),
        (2742, 410, 1236, 819)
    );
}

#[test]
fn the_heights_of_the_design() {
    assert_eq!(popup_height(true, 2.0, 232.0, 2000, 1.0), 416.0);
    assert_eq!(popup_height(false, 2.0, 420.0, 2000, 1.0), 600.0);
    assert_eq!(popup_height(false, 2.0, 2000.0, 2000, 1.0), 650.0);
}

#[test]
fn a_small_work_area_limits_width_and_height() {
    assert_eq!(popup_width(766.0, true, 1100, 1.5), 1100.0 / 1.5 - 24.0);
    assert_eq!(popup_height(false, 2.0, 2000.0, 720, 1.5), 456.0);
}
