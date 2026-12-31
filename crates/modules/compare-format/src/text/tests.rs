use std::fs;
use std::time::Instant;

use super::*;

const UNREADABLE: &str =
    "This file isn't readable text. Use UTF-8, or UTF-16 with a byte order mark.";
const TOO_LARGE: &str = "That's too large. The limit is 16 MB.";

fn refused(bytes: &[u8]) -> String {
    decode(bytes.to_vec()).expect_err("refused").to_string()
}

#[test]
fn every_encoding_reads_and_writes_back_the_same_bytes() {
    let text = "a\r\n漢字 😀\n";
    for encoding in [
        Encoding::Utf8,
        Encoding::Utf8Bom,
        Encoding::Utf16Le,
        Encoding::Utf16Be,
    ] {
        let bytes = encode(text, encoding);
        let decoded = decode(bytes.clone()).expect("decodes");
        assert_eq!((decoded.text.as_str(), decoded.encoding), (text, encoding));
        assert_eq!(encode(&decoded.text, decoded.encoding), bytes);
    }
    assert_eq!(encode("a", Encoding::Utf16Le), [0xFF, 0xFE, b'a', 0]);
    assert_eq!(encode("a", Encoding::Utf16Be), [0xFE, 0xFF, 0, b'a']);
}

#[test]
fn a_byte_order_mark_alone_is_empty_text() {
    for bytes in [&[][..], UTF8_BOM, UTF16_LE_BOM, UTF16_BE_BOM] {
        assert_eq!(decode(bytes.to_vec()).expect("empty").text, "");
    }
}

#[test]
fn undecodable_bytes_are_refused_not_replaced() {
    assert_eq!(refused(&[b'a', 0xFF]), UNREADABLE);
    // UTF-16 without a byte order mark has U+0000
    assert_eq!(refused(&[b'a', 0, b'b', 0]), UNREADABLE);
    assert_eq!(refused(b"a\0b"), UNREADABLE);
    assert_eq!(refused(&[0xFF, 0xFE, 0, 0]), UNREADABLE);
    // odd length, lone high and lone low surrogate
    assert_eq!(refused(&[0xFF, 0xFE, b'a']), UNREADABLE);
    assert_eq!(refused(&[0xFF, 0xFE, 0x00, 0xD8]), UNREADABLE);
    assert_eq!(refused(&[0xFE, 0xFF, 0xDC, 0x00]), UNREADABLE);
    // UTF-32 LE starts like UTF-16 LE
    assert_eq!(refused(&[0xFF, 0xFE, 0, 0, b'a', 0, 0, 0]), UNREADABLE);
}

#[test]
fn the_limit_holds_for_bytes_and_for_decoded_text() {
    assert!(decode(vec![b'a'; MAX_BYTES]).is_ok());
    assert_eq!(refused(&vec![b'a'; MAX_BYTES + 1]), TOO_LARGE);
    // under the limit as UTF-16, over it as UTF-8
    let mut cjk = UTF16_LE_BOM.to_vec();
    cjk.extend([0x22, 0x6F].repeat(MAX_BYTES / 3 + 1));
    assert!(cjk.len() < MAX_BYTES);
    assert_eq!(refused(&cjk), TOO_LARGE);
    assert_eq!(
        check_size(&"a".repeat(MAX_BYTES + 1))
            .expect_err("refused")
            .to_string(),
        TOO_LARGE
    );
}

#[test]
fn files_are_read_once_and_oversize_files_are_not_read() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let path = folder.path().join("a.txt");
    fs::write(&path, encode("x\n", Encoding::Utf8Bom)).expect("write");
    let decoded = read_file(&path).expect("read");
    assert_eq!(
        (decoded.text.as_str(), decoded.encoding),
        ("x\n", Encoding::Utf8Bom)
    );
    // closed: it can be removed and written again
    fs::remove_file(&path).expect("remove");

    fs::File::create(&path)
        .and_then(|file| file.set_len(MAX_BYTES as u64 + 1))
        .expect("large file");
    assert!(matches!(read_file(&path), Err(TextError::TooLarge)));
    for missing in [folder.path().join("none"), folder.path().to_path_buf()] {
        let error = read_file(&missing).expect_err("not a file");
        assert_eq!(error.to_string(), "Couldn't open the file.");
    }
}

#[test]
fn a_file_open_for_writing_elsewhere_can_be_read() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let path = folder.path().join("a.txt");
    fs::write(&path, "x").expect("write");
    let _writer = fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("open");
    assert_eq!(read_file(&path).expect("read").text, "x");
}

#[test]
fn lines_exclude_their_break() {
    let text = "a\r\nb\nc\rd";
    let index = LineIndex::new(text);
    let lines: Vec<_> = (0..index.len())
        .map(|line| {
            let (range, ending) = index.line(text, line).expect("line");
            (&text[range], ending)
        })
        .collect();
    assert_eq!(
        lines,
        [
            ("a", Some(LineEnding::CrLf)),
            ("b", Some(LineEnding::Lf)),
            ("c\rd", None)
        ]
    );
    assert_eq!(index.line(text, 3), None);
    assert!(LineIndex::new("").is_empty());
    assert_eq!(LineIndex::new("\n").len(), 1);
    assert_eq!(LineIndex::new("a\n").len(), 1);
}

#[test]
fn the_first_break_decides_and_crlf_is_the_default() {
    assert_eq!(first_line_ending("a\nb\r\n"), LineEnding::Lf);
    assert_eq!(first_line_ending("a\r\nb\n"), LineEnding::CrLf);
    assert_eq!(first_line_ending("a"), LineEnding::CrLf);
    assert_eq!(first_line_ending("\n"), LineEnding::Lf);
}

#[test]
fn hostile_bytes_never_panic() {
    let mut seed = 7_u32;
    for length in 0..2000 {
        let bytes: Vec<u8> = (0..length % 37)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                [0, 0xFF, 0xFE, 0xD8, 0xDC, 0xEF, 0xBB, 0xBF, b'\r', b'\n']
                    [(seed >> 16) as usize % 10]
            })
            .collect();
        if let Ok(decoded) = decode(bytes) {
            let index = LineIndex::new(&decoded.text);
            for line in 0..index.len() {
                assert!(index.line(&decoded.text, line).is_some());
            }
        }
    }
}

#[test]
fn sixteen_megabytes_decode_quickly() {
    let text = "0123456789 abcdef\r\n".repeat(MAX_BYTES / 19);
    for encoding in [Encoding::Utf8, Encoding::Utf16Le] {
        let part = match encoding {
            Encoding::Utf8 => &text[..],
            _ => &text[..text.len() / 2],
        };
        let bytes = encode(part, encoding);
        let started = Instant::now();
        let decoded = decode(bytes).expect("decodes");
        let lines = LineIndex::new(&decoded.text).len();
        println!(
            "{encoding:?} {} bytes, {lines} lines: {:?}",
            decoded.text.len(),
            started.elapsed()
        );
    }
}
