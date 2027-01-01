use super::*;
use crate::png_file;

#[test]
fn a_picture_has_a_thumbnail_and_a_text_file_has_none() {
    let folder = tempfile::tempdir().expect("a folder");
    let picture = tt_core::capture::Picture::new(320, 200, vec![180; 320 * 200 * 4]).expect("size");
    let bytes = png_file::encode_picture(&picture).expect("a PNG");
    let path = folder.path().join("a.png");
    std::fs::write(&path, bytes).expect("written");
    let found = load_thumbnail(&path, 160).expect("a thumbnail");
    assert!(found.width >= 160 && found.width > found.height);
    let text = folder.path().join("a.txt");
    std::fs::write(&text, "no picture").expect("written");
    assert_eq!(load_thumbnail(&text, 160), None);
    assert_eq!(media_duration(&text), None);
}
