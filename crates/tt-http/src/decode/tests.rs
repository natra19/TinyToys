use std::io::Write;

use flate2::Compression;
use flate2::write::{DeflateEncoder, GzEncoder, ZlibEncoder};

use super::*;

/// `hello hello hello hello\n` through `brotli` 1.x and `zstd`, made with Node's `zlib`.
const PLAIN: &[u8] = b"hello hello hello hello\n";
const BROTLI: &[u8] = &[
    0x1B, 0x17, 0x00, 0xF8, 0x8D, 0x94, 0x6E, 0xDE, 0x44, 0x55, 0x86, 0xD6, 0x0A, 0x20, 0x6C, 0x6F,
    0x4A, 0x11, 0x79, 0xE2, 0x80, 0xAE, 0x16,
];
/// With a content checksum.
const ZSTD: &[u8] = &[
    0x28, 0xB5, 0x2F, 0xFD, 0x24, 0x18, 0x6D, 0x00, 0x00, 0x38, 0x68, 0x65, 0x6C, 0x6C, 0x6F, 0x20,
    0x0A, 0x01, 0x00, 0x99, 0x4B, 0x11, 0xA8, 0x7C, 0x2E, 0xA8,
];

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data).expect("memory");
    encoder.finish().expect("memory")
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data).expect("memory");
    encoder.finish().expect("memory")
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data).expect("memory");
    encoder.finish().expect("memory")
}

fn decode_in(
    encoding: &str,
    data: &[u8],
    piece: usize,
    limit: u64,
) -> Result<Vec<u8>, DecodeError> {
    let mut decoder = Decoder::new([encoding], limit)?;
    let mut out = Vec::new();
    for chunk in data.chunks(piece) {
        decoder.push(chunk, &mut |bytes| out.extend_from_slice(bytes))?;
    }
    decoder.finish(&mut |bytes| out.extend_from_slice(bytes))?;
    Ok(out)
}

/// Text that does not compress to almost nothing, larger than one piece.
fn large() -> Vec<u8> {
    let mut state = 1u32;
    (0..300_000)
        .map(|_| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            b'a' + (state >> 24) as u8 % 16
        })
        .collect()
}

fn samples() -> Vec<(&'static str, Vec<u8>, Vec<u8>)> {
    let large = large();
    vec![
        ("gzip", gzip(&large), large.clone()),
        ("x-gzip", gzip(PLAIN), PLAIN.to_vec()),
        ("deflate", zlib(&large), large.clone()),
        ("deflate", deflate(&large), large.clone()),
        ("br", BROTLI.to_vec(), PLAIN.to_vec()),
        ("zstd", ZSTD.to_vec(), PLAIN.to_vec()),
    ]
}

#[test]
fn every_encoding_decodes_however_it_is_cut() {
    for (encoding, data, plain) in samples() {
        for piece in [1, 7, 4096, usize::MAX] {
            let out = decode_in(encoding, &data, piece, MAX_DECODED);
            assert!(
                out.as_ref() == Ok(&plain),
                "{encoding} by {piece}: {:?}",
                out.err()
            );
        }
    }
}

#[test]
fn cut_off_data_is_broken() {
    for (encoding, data, _) in samples() {
        let name = encoding.to_owned();
        for length in [1, data.len() / 2, data.len() - 1] {
            assert_eq!(
                decode_in(encoding, &data[..length], 1024, MAX_DECODED),
                Err(DecodeError::Broken(name.clone())),
                "{encoding} at {length}"
            );
        }
        // No bytes at all is an empty body, as for a HEAD answer.
        assert_eq!(decode_in(encoding, b"", 1, MAX_DECODED), Ok(Vec::new()));
    }
}

#[test]
fn garbage_and_damage_are_broken() {
    for encoding in ["gzip", "deflate", "br", "zstd"] {
        let junk = [0xFFu8; 64];
        assert!(
            decode_in(encoding, &junk, 3, MAX_DECODED).is_err(),
            "{encoding}"
        );
    }
    let mut wrong_sum = gzip(PLAIN);
    let at = wrong_sum.len() - 6;
    wrong_sum[at] ^= 1;
    assert!(decode_in("gzip", &wrong_sum, 9, MAX_DECODED).is_err());
    let mut wrong_adler = zlib(PLAIN);
    *wrong_adler.last_mut().expect("bytes") ^= 1;
    assert!(decode_in("deflate", &wrong_adler, 9, MAX_DECODED).is_err());
    for (encoding, mut data) in [("deflate", zlib(PLAIN)), ("br", BROTLI.to_vec())] {
        data.push(0);
        assert!(
            decode_in(encoding, &data, 1024, MAX_DECODED).is_err(),
            "{encoding}"
        );
    }
    let error = decode_in("gzip", b"plain text", 4, MAX_DECODED).expect_err("broken");
    assert_eq!(
        error.to_string(),
        "Couldn't decode \"gzip\". Shown as received."
    );
}

#[test]
fn several_members_and_frames() {
    let two = [gzip(b"ab"), gzip(b"cd")].concat();
    assert_eq!(decode_in("gzip", &two, 1, 100), Ok(b"abcd".to_vec()));
    let skippable = [0x50, 0x2A, 0x4D, 0x18, 3, 0, 0, 0, 9, 9, 9];
    let frames = [ZSTD, &skippable, ZSTD].concat();
    assert_eq!(decode_in("zstd", &frames, 5, 100), Ok(PLAIN.repeat(2)));
}

#[test]
fn a_gzip_header_with_optional_fields() {
    let mut encoder = flate2::GzBuilder::new()
        .filename("a.txt")
        .comment("c")
        .extra(vec![1, 2, 3])
        .write(Vec::new(), Compression::default());
    encoder.write_all(PLAIN).expect("memory");
    let data = encoder.finish().expect("memory");
    assert_eq!(decode_in("gzip", &data, 1, 100), Ok(PLAIN.to_vec()));
}

#[test]
fn a_zstd_window_above_eight_megabytes_is_refused() {
    // Magic, no flags, window exponent 14 (16 MiB), an empty last block.
    let data = [0x28, 0xB5, 0x2F, 0xFD, 0x00, 14 << 3, 1, 0, 0];
    assert!(decode_in("zstd", &data, 64, 100).is_err());
}

#[test]
fn chains_are_undone_from_the_last_one() {
    let data = zlib(&gzip(PLAIN));
    assert_eq!(
        decode_in("gzip, deflate", &data, 2, 100),
        Ok(PLAIN.to_vec())
    );
    let mut decoder = Decoder::new(["gzip", " Deflate ,identity"], 100).expect("known");
    let mut out = Vec::new();
    decoder
        .push(&data, &mut |b| out.extend_from_slice(b))
        .expect("ok");
    decoder
        .finish(&mut |b| out.extend_from_slice(b))
        .expect("ok");
    assert_eq!(out, PLAIN);
}

#[test]
fn unknown_and_endless_chains_are_refused() {
    let new = |header: &str| Decoder::new([header], 1).err();
    assert_eq!(new("gzip, sdch"), Some(DecodeError::Broken("sdch".into())));
    assert!(new("gzip,gzip,gzip,gzip,gzip,gzip").is_some());
    assert_eq!(new("identity"), None);
}

#[test]
fn a_bomb_stops_at_the_limit_in_any_layer() {
    let bomb = gzip(&vec![0; 4 << 20]);
    let mut decoder = Decoder::new(["gzip"], 1 << 20).expect("known");
    let mut seen = 0;
    let result = decoder.push(&bomb, &mut |bytes| seen += bytes.len());
    assert_eq!(result, Err(DecodeError::TooLarge));
    assert!(seen <= 1 << 20);
    assert_eq!(decoder.push(b"x", &mut |_| {}), Err(DecodeError::TooLarge));
    // The layer in the middle is held to the limit too.
    assert_eq!(
        decode_in("gzip, gzip", &gzip(&bomb), 64, 1000),
        Err(DecodeError::TooLarge)
    );
    assert_eq!(decode_in("", b"12345", 2, 4), Err(DecodeError::TooLarge));
    assert_eq!(decode_in("", b"1234", 2, 4), Ok(b"1234".to_vec()));
}

#[test]
fn truncation_by_content_length() {
    assert_eq!(truncated("GET", 200, Some("1000"), 5), Some((5, 1000)));
    assert_eq!(truncated("GET", 200, Some("5"), 5), None);
    assert_eq!(truncated("HEAD", 200, Some("1000"), 0), None);
    for status in [204, 304] {
        assert_eq!(truncated("GET", status, Some("1000"), 0), None);
    }
    assert_eq!(truncated("GET", 200, None, 0), None);
    assert_eq!(truncated("GET", 200, Some("x"), 0), None);
}

fn readable(text: &str) -> Text {
    Text::Text {
        text: text.into(),
        unreadable: false,
    }
}

#[test]
fn charset_bom_then_header_then_utf8() {
    assert_eq!(text("é".as_bytes(), None), readable("é"));
    let latin = Some("text/plain; charset=\"ISO-8859-1\"");
    assert_eq!(text(&[0xE9], latin), readable("é"));
    assert_eq!(text(&[0xEF, 0xBB, 0xBF, 0xC3, 0xA9], latin), readable("é"));
    assert_eq!(text(&[0xFF, 0xFE, b'a', 0], None), readable("a"));
    assert_eq!(text(b"a", Some("x/y; charset=nope")), readable("a"));
    assert_eq!(
        text(&[b'a', 0xE9], None),
        Text::Text {
            text: "a\u{FFFD}".into(),
            unreadable: true
        }
    );
    assert_eq!(text(&[1, 0, 2], None), Text::Binary);
}

#[test]
fn header_values_are_utf8_else_latin1() {
    assert_eq!(header_text("é".as_bytes()), "é");
    assert_eq!(header_text(&[0xE9]), "é");
}
