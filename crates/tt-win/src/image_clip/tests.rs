use super::*;
use crate::imaging;
use crate::png_file::tests::corners;

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The pixel at (x, y from the top) of a bottom-up 32-bit DIB.
fn pixel(dib: &[u8], x: usize, y: usize) -> [u8; 4] {
    let (width, height) = (u32_at(dib, 4) as usize, u32_at(dib, 8) as usize);
    let at = 40 + ((height - 1 - y) * width + x) * 4;
    [dib[at], dib[at + 1], dib[at + 2], dib[at + 3]]
}

#[test]
fn the_bitmap_is_bottom_up_opaque_and_laid_on_white() {
    let dib = dib(&corners(5, 3)).expect("made");
    assert_eq!(
        [u32_at(&dib, 0), u32_at(&dib, 4), u32_at(&dib, 8)],
        [40, 5, 3]
    );
    assert_eq!(&dib[12..16], [1, 0, 32, 0]);
    assert_eq!(u32_at(&dib, 16), 0);
    assert_eq!(u32_at(&dib, 20), 60);
    assert_eq!(dib.len(), 40 + 60);
    assert_eq!(pixel(&dib, 0, 0), [0, 0, 255, 255]);
    assert_eq!(pixel(&dib, 4, 0), [0, 255, 0, 255]);
    assert_eq!(pixel(&dib, 0, 2), [255, 0, 0, 255]);
    assert_eq!(pixel(&dib, 1, 1), [40, 40, 40, 255]);
    // Half transparent white on white.
    assert_eq!(pixel(&dib, 4, 2), [255, 255, 255, 255]);
}

#[test]
fn a_transparent_area_is_white_in_the_bitmap_and_kept_in_the_png() {
    let picture = Picture::new(2, 1, vec![0, 0, 0, 0, 10, 20, 30, 128]).expect("size");
    let dib = dib(&picture).expect("made");
    assert_eq!(pixel(&dib, 0, 0), [255, 255, 255, 255]);
    assert_eq!(pixel(&dib, 1, 0), [132, 137, 142, 255]);
    let (items, _) = prepare(&picture).expect("prepared");
    let Item::Png(png) = &items[0] else {
        panic!("PNG comes first");
    };
    assert_eq!(imaging::decode(png).expect("decodes").bgra, picture.bgra());
}

#[test]
fn only_png_above_forty_megapixels() {
    assert!(fits_dib(8000, 5000));
    assert!(!fits_dib(8000, 5001));
    assert!(!fits_dib(1920, 30_000));
    let (items, copied) = prepare(&corners(4, 4)).expect("prepared");
    assert_eq!((items.len(), copied), (2, Copied::PngAndBitmap));
}

#[cfg(feature = "test-support")]
/// Puts the user's clipboard back, also when the test fails.
struct Restore(Option<clipboard::Snapshot>);

#[cfg(feature = "test-support")]
impl Drop for Restore {
    fn drop(&mut self) {
        if let Some(snapshot) = self.0.take() {
            let restored = clipboard::restore(&snapshot, None, std::time::Duration::from_secs(5));
            assert!(restored.is_ok(), "the clipboard was not restored");
        }
    }
}

#[cfg(feature = "test-support")]
#[test]
#[ignore = "writes the user's clipboard: needs the desktop"]
fn a_copy_offers_png_and_dib() {
    let _desktop = crate::test_support::DesktopSession::acquire().expect("the desktop");
    let before = clipboard::snapshot(std::time::Duration::from_secs(2)).expect("snapshot");
    let _restore = Restore(Some(before));
    let copied = copy(&corners(16, 16), Retention::Temporary).expect("copies");
    assert_eq!(copied, Copied::PngAndBitmap);
    let png = clipboard::register_format("PNG");
    let after = clipboard::snapshot(std::time::Duration::from_secs(2)).expect("snapshot");
    let formats: Vec<u32> = after.formats.iter().map(|f| f.id).collect();
    assert!(formats.contains(&png) && formats.contains(&clipboard::format::DIB));
}
