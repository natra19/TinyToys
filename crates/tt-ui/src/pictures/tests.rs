use super::*;

fn alpha(bitmap: &Bitmap, x: u32, y: u32) -> u8 {
    bitmap.rgba[((y * bitmap.width + x) * 4 + 3) as usize]
}

#[test]
fn the_shadow_is_wider_than_the_icon_faint_and_lower() {
    let shadow = contact_shadow(&[255; 40 * 40 * 4], 40, 40).expect("a square");
    assert_eq!((shadow.width, shadow.height), (52, 52));
    assert_eq!(alpha(&shadow, 26, 26), 51);
    assert_eq!(alpha(&shadow, 0, 0), 0);
    assert!(alpha(&shadow, 26, 49) > alpha(&shadow, 26, 2));
    assert_eq!(contact_shadow(&[0; 12], 40, 40), None);
}
