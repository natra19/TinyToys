use super::*;

fn kept(all: &[u32]) -> Vec<u32> {
    (0..all.len())
        .filter(|&i| treatment(all, i, "") == Treatment::Copy)
        .map(|i| all[i])
        .collect()
}

#[test]
fn skips_synthesized_text_and_bitmap_formats() {
    assert_eq!(kept(&[13, 16, 1, 7]), [13, 16]);
    assert_eq!(kept(&[8, 2, 17]), [8]);
    assert_eq!(kept(&[17, 2, 8]), [17]);
    // Placed by the source before the Unicode text, so it may differ.
    assert_eq!(kept(&[1, 13]), [1, 13]);
}

#[test]
fn refuses_what_cannot_be_copied_byte_for_byte() {
    for id in [3, 14, 0x80, 0x200, 0x300] {
        assert!(
            matches!(treatment(&[id], 0, ""), Treatment::Refuse(_)),
            "format {id}"
        );
    }
    assert!(matches!(
        treatment(&[2], 0, ""),
        Treatment::Refuse(Unfaithful::BitmapWithoutDib)
    ));
    assert!(matches!(
        treatment(&[0xC100], 0, "FileContents"),
        Treatment::Refuse(Unfaithful::VirtualFiles)
    ));
}
