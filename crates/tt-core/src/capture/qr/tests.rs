use qrcode::{Color, QrCode as Encoder};

use super::*;

fn blank(width: u32, height: u32) -> Picture {
    let bytes = (width * height * 4) as usize;
    Picture::new(width, height, vec![255; bytes]).expect("size")
}

/// Draws `content` with modules of `scale` pixels, its top left quiet zone at `(left, top)`.
fn draw(picture: &mut Picture, content: &[u8], left: usize, top: usize, scale: usize) {
    let code = Encoder::new(content).expect("encodable");
    let side = code.width();
    let colors = code.to_colors();
    let width = picture.width() as usize;
    for (index, color) in colors.iter().enumerate() {
        if *color == Color::Light {
            continue;
        }
        let (column, row) = (index % side + 4, index / side + 4);
        for y in 0..scale {
            for x in 0..scale {
                let at = ((top + row * scale + y) * width + left + column * scale + x) * 4;
                picture.bgra_mut()[at..at + 3].fill(0);
            }
        }
    }
}

#[test]
fn reads_the_content_of_a_code() {
    let mut picture = blank(400, 400);
    draw(
        &mut picture,
        "https://example.com/a?b=1".as_bytes(),
        20,
        20,
        6,
    );
    let codes = read(&picture);
    assert_eq!(codes.len(), 1);
    assert_eq!(codes[0].text(), "https://example.com/a?b=1");
    assert_eq!(codes[0].link(), Some("https://example.com/a?b=1"));
}

#[test]
fn keeps_vietnamese_text_and_offers_no_link_for_it() {
    let mut picture = blank(400, 400);
    draw(&mut picture, "Tiếng Việt có dấu".as_bytes(), 0, 0, 6);
    let codes = read(&picture);
    assert_eq!(codes[0].text(), "Tiếng Việt có dấu");
    assert_eq!(codes[0].link(), None);
}

#[test]
fn reads_two_codes_and_one_of_a_repeated_one() {
    let mut picture = blank(900, 300);
    draw(&mut picture, b"first", 0, 0, 6);
    draw(&mut picture, b"second", 300, 0, 6);
    draw(&mut picture, b"first", 600, 0, 6);
    let mut texts: Vec<_> = read(&picture).iter().map(|c| c.text().to_owned()).collect();
    texts.sort();
    assert_eq!(texts, ["first", "second"]);
}

#[test]
fn reads_dark_codes_on_a_transparent_background() {
    let mut picture = blank(300, 300);
    draw(&mut picture, b"see-through", 0, 0, 6);
    // Black everywhere: only the alpha tells the modules from the background.
    for pixel in picture.bgra_mut().as_chunks_mut::<4>().0 {
        let alpha = if pixel[0] == 0 { 255 } else { 0 };
        pixel.copy_from_slice(&[0, 0, 0, alpha]);
    }
    assert_eq!(read(&picture)[0].text(), "see-through");
}

#[test]
fn leaves_out_content_that_is_not_text() {
    let mut picture = blank(300, 300);
    draw(&mut picture, &[0xff, 0xfe, 0x00, 0x80], 0, 0, 6);
    assert!(read(&picture).is_empty());
}

#[test]
fn survives_noise_stripes_and_tiny_pictures() {
    assert!(read(&blank(0, 0)).is_empty());
    assert!(read(&blank(1, 5000)).is_empty());
    let mut noise = blank(640, 480);
    let mut state = 0x2545_f491_u32;
    for pixel in noise.bgra_mut().as_chunks_mut::<4>().0 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let value = if state & 1 == 0 { 0 } else { 255 };
        pixel[..3].fill(value);
    }
    assert!(read(&noise).len() <= MAX_CODES);
    // Many finder-like patterns, none a code.
    let mut finders = blank(700, 700);
    for (index, pixel) in finders
        .bgra_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let ring = |v: usize| (v % 70).abs_diff(35) / 5;
        let dark = matches!(ring(index % 700).max(ring(index / 700)), 0 | 1 | 3);
        pixel[..3].fill(if dark { 0 } else { 255 });
    }
    assert!(read(&finders).is_empty());
}

#[test]
fn offers_only_plain_web_addresses() {
    for good in [
        "http://a.example",
        "HTTPS://Example.com/x#y",
        "https://host:8/",
    ] {
        assert_eq!(safe_link(good), Some(good));
    }
    for bad in [
        "ftp://a.example",
        "file:///c:/x",
        "javascript:alert(1)",
        "http:/a.example",
        "https://",
        "https://@/x",
        "https://:80",
        "https://a.example/ x",
        "https://a.example\r\n",
        "https://a.example\\@b",
        "https://a.example/\u{202e}gpj.exe",
        " https://a.example",
        "ms-settings://x",
    ] {
        assert_eq!(safe_link(bad), None, "{bad:?}");
    }
    let long = format!("https://a.example/{}", "x".repeat(MAX_LINK));
    assert_eq!(safe_link(&long), None);
}

#[test]
fn debug_hides_the_content() {
    let code = QrCode {
        text: "secret".to_owned(),
    };
    assert_eq!(format!("{code:?}"), "QrCode(6 bytes)");
}

#[test]
fn an_address_that_could_be_read_as_another_gets_no_link() {
    for bad in [
        "https://bank.example@evil.example/",
        "https://user:secret@example.org/",
        "https://exa\u{2060}mple.org/",
        "https://example.org/a\u{61c}b",
        "https://example.org/\u{ad}",
        "https://ex\u{430}mple.org/",
        "https://ex%61mple.org/",
        "https://[::1]x/",
        "https://example.org:8o/",
        "https://:80/",
    ] {
        assert_eq!(safe_link(bad), None, "{bad:?}");
    }
    for good in [
        "https://xn--bcher-kva.example/",
        "http://[2001:db8::1]:8080/a",
        "http://127.0.0.1:8000?mail=a@b.example",
        "https://my_host.example./caf\u{e9}",
    ] {
        assert_eq!(safe_link(good), Some(good));
    }
}

#[test]
fn hidden_characters_are_spelled_out() {
    assert_eq!(
        visible("a\u{202e}b\u{a0}c\nd e"),
        "a[U+202E]b[U+00A0]c\nd e"
    );
    let vietnamese = "Ti\u{1ebf}ng Vi\u{1ec7}t";
    assert_eq!(visible(vietnamese), vietnamese);
}
