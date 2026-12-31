use super::*;

#[test]
fn only_a_buffer_of_the_exact_size_is_a_picture() {
    assert!(Picture::new(2, 3, vec![0; 24]).is_some());
    assert!(Picture::new(2, 3, vec![0; 23]).is_none());
    assert!(Picture::new(2, 3, vec![0; 28]).is_none());
    assert!(Picture::new(u32::MAX, u32::MAX, Vec::new()).is_none());
}

#[test]
fn debug_output_holds_no_pixels() {
    let picture = Picture::new(1, 1, vec![7; 4]).expect("picture");
    assert_eq!(format!("{picture:?}"), "Picture(1x1)");
}
