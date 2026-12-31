use std::path::PathBuf;

use windows::Win32::Graphics::Gdi::GetTextFaceW;

use super::*;

fn mask(text: &str, px: u32) -> TextMask {
    GdiText.rasterise(text, px).expect("rendered")
}

/// First and last row and column with any coverage.
fn ink(mask: &TextMask) -> (u32, u32, u32, u32) {
    let (mut left, mut top, mut right, mut bottom) = (mask.width(), mask.height(), 0, 0);
    for (i, _) in mask.coverage().iter().enumerate().filter(|(_, c)| **c > 0) {
        let (x, y) = (i as u32 % mask.width(), i as u32 / mask.width());
        (left, top) = (left.min(x), top.min(y));
        (right, bottom) = (right.max(x), bottom.max(y));
    }
    (left, top, right, bottom)
}

#[test]
fn the_font_is_segoe_ui_semibold() {
    // SAFETY: a memory DC owned by `Dc`.
    let dc = Dc(unsafe { CreateCompatibleDC(None) });
    let _font = font(&dc, 24).expect("font");
    let mut name = [0_u16; 64];
    // SAFETY: the DC is live and the buffer is passed with its length.
    let length = unsafe { GetTextFaceW(dc.0, Some(&mut name)) } as usize;
    let name = String::from_utf16_lossy(&name[..length]);
    assert_eq!(name.trim_end_matches('\0'), "Segoe UI Semibold");
}

#[test]
fn the_edges_are_grey_and_the_size_follows_the_text() {
    for px in [14, 18, 24, 36, 72] {
        let one = mask("Hello", px);
        assert!(one.height() >= px && one.height() <= px * 2, "{px}");
        assert!(one.width() > px * 2 && one.width() < px * 4, "{px}");
        assert!(one.coverage().contains(&255));
        assert!(one.coverage().iter().any(|&c| c > 0 && c < 255));
        let (left, top, right, bottom) = ink(&one);
        assert!(left > 0 && top > 0);
        assert!(right < one.width() - 1 && bottom < one.height() - 1);
    }
}

#[test]
fn lines_stack_and_the_widest_sets_the_width() {
    let one = mask("Hello world", 24);
    let two = mask("Hi\r\nHello world", 24);
    assert_eq!(two.width(), one.width());
    assert_eq!(two.height(), 2 * one.height());
    assert_eq!(mask("\n\na", 24).height(), 3 * one.height());
}

#[test]
fn nothing_visible_is_an_empty_mask() {
    assert_eq!(mask("", 24).coverage().len(), 0);
    assert_eq!(mask("\n\n", 24).coverage().len(), 0);
    assert!(mask("   ", 24).coverage().iter().all(|&c| c == 0));
}

#[test]
fn too_large_a_text_fails() {
    assert!(GdiText.rasterise(&"W".repeat(2000), 500).is_none());
}

#[test]
fn stacked_marks_are_drawn_inside_the_line() {
    for text in ["ẲỄỔẶỰ", "A\u{306}\u{309}E\u{302}\u{303}U\u{31B}\u{323}"] {
        let marked = mask(text, 48);
        let (_, top, _, bottom) = ink(&marked);
        let (_, plain_top, _, plain_bottom) = ink(&mask("AEOAU", 48));
        assert!(top < plain_top && bottom > plain_bottom, "{text}");
        assert!(top > 0 && bottom < marked.height() - 1, "{text}");
    }
}

#[test]
fn composed_and_decomposed_vietnamese_have_the_same_width() {
    let composed = mask("Tiếng Việt", 32);
    let decomposed = mask("Tie\u{302}\u{301}ng Vie\u{323}\u{302}t", 32);
    assert!(composed.width().abs_diff(decomposed.width()) <= 4);
}

#[test]
fn an_emoji_leaves_ink() {
    let (left, _, right, _) = ink(&mask("😀", 48));
    assert!(right > left + 16);
}

/// Black on white PNGs to look at: `TT_SHOTS` names the folder.
#[test]
#[ignore = "writes samples to look at; set TT_SHOTS"]
fn samples() {
    let folder = PathBuf::from(std::env::var_os("TT_SHOTS").expect("TT_SHOTS"));
    let text = "Tiếng Việt: Đường phố ẲỄỔẶỰ ặ ệ ữ\n\
                NFD: Tie\u{302}\u{301}ng Vie\u{323}\u{302}t A\u{306}\u{309}\n\
                Emoji 😀🎉✅➡ 漢字 한글 ไทย\n\
                jfgy | WAVE 0123456789";
    for px in [14, 18, 24, 48] {
        let mask = mask(text, px);
        let bgra: Vec<u8> = mask
            .coverage()
            .iter()
            .flat_map(|&c| [255 - c, 255 - c, 255 - c, 255])
            .collect();
        let picture =
            tt_core::capture::Picture::new(mask.width(), mask.height(), bgra).expect("size");
        let png = crate::png_file::encode_picture(&picture).expect("png");
        std::fs::write(folder.join(format!("text-{px}.png")), png).expect("writes");
    }
}
