use std::time::Duration;

use tt_core::capture::Picture;
use tt_core::capture::document::TextRaster;

use super::layout::{Line, Word, merge_columns, spans, text};
use super::picture::cut;
use super::windows_engine::read_within;
use super::*;
use crate::text_raster::GdiText;

fn language(tag: &str) -> Language {
    Language {
        tag: tag.to_owned(),
        name: tag.to_owned(),
        display_name: tag.to_owned(),
    }
}

#[test]
fn chooses_the_setting_then_the_first_user_language() {
    let user = ["vi-VN".to_owned(), "en-US".to_owned()];
    assert_eq!(wanted_language("ja", &user), Some("ja"));
    assert_eq!(wanted_language(" ", &user), Some("vi-VN"));
    assert_eq!(wanted_language("", &[]), None);
    let available = [language("en-GB"), language("en-US"), language("ja")];
    let tag = |wanted| matching(&available, wanted).map(|found| found.tag.as_str());
    assert_eq!(tag("en-us"), Some("en-US"));
    assert_eq!(tag("en-AU"), Some("en-GB"));
    assert_eq!(tag("ja-JP"), Some("ja"));
    assert_eq!(tag("vi-VN"), None);
}

#[test]
fn slices_cover_everything_and_every_point_has_one_owner() {
    for (len, max) in [(1, 64), (64, 64), (65, 64), (1000, 64), (30_000, 2048)] {
        let slices = spans(len, max, 16);
        for slice in &slices {
            assert!(slice.len <= max && slice.start + slice.len <= len);
        }
        for pair in slices.windows(2) {
            assert!(pair[1].start < pair[0].start + pair[0].len, "no gap");
            assert_eq!(pair[0].core_end, pair[1].core_start);
        }
        for point in 0..len {
            let middle = point as f32 + 0.5;
            let owners: Vec<_> = slices.iter().filter(|s| s.owns(middle)).collect();
            assert_eq!(owners.len(), 1, "{len} {max} {point}");
            let at = owners[0];
            assert!(point >= at.start && point < at.start + at.len);
        }
    }
}

fn word(text: &str, left: f32, top: f32) -> Word {
    Word {
        text: text.to_owned(),
        left,
        top,
        width: 40.0,
        height: 20.0,
    }
}

#[test]
fn joins_a_line_cut_by_a_column_edge_and_keeps_others_apart() {
    let left: Vec<Line> = vec![
        vec![word("one", 0.0, 100.0)],
        vec![word("above", 0.0, 10.0)],
    ];
    let right: Vec<Line> = vec![
        vec![word("two", 50.0, 102.0)],
        vec![word("far", 400.0, 10.0)],
    ];
    let merged = merge_columns(vec![left, right]);
    assert_eq!(text(&merged), "above\nfar\none two");
}

#[test]
fn writes_cjk_without_spaces() {
    let line = vec![
        word("中", 0.0, 0.0),
        word("文", 40.0, 0.0),
        word("ok", 80.0, 0.0),
    ];
    assert_eq!(text(&[line, Vec::new()]), "中文 ok");
}

fn picture(width: u32, height: u32) -> Picture {
    Picture::new(width, height, vec![255; (width * height * 4) as usize]).expect("size")
}

#[test]
fn doubles_cuts_and_flattens() {
    let mut source = picture(3, 1);
    source
        .bgra_mut()
        .copy_from_slice(&[0, 0, 0, 255, 0, 0, 0, 0, 100, 100, 100, 255]);
    let same = cut(&source, (1, 0), (2, 1), 1);
    assert_eq!(same.bgra, [255, 255, 255, 255, 100, 100, 100, 255]);
    let double = cut(&source, (0, 0), (2, 1), 2);
    assert_eq!((double.width, double.height), (4, 2));
    let blue: Vec<u8> = double.bgra[..16].iter().step_by(4).copied().collect();
    assert_eq!(blue, [0, 64, 191, 255]);
    let padded = double.at_least(6);
    assert_eq!(
        (padded.width, padded.height, padded.bgra.len()),
        (6, 6, 144)
    );
}

#[test]
fn turns_colours_into_greys() {
    let mut source = picture(2, 1);
    source
        .bgra_mut()
        .copy_from_slice(&[255, 0, 0, 255, 200, 200, 200, 255]);
    let grey = cut(&source, (0, 0), (2, 1), 1).grey();
    assert_eq!(grey.bgra, [28, 28, 28, 255, 200, 200, 200, 255]);
}

#[test]
fn writes_a_bottom_up_bmp_with_padded_rows() {
    let mut source = picture(1, 2);
    source
        .bgra_mut()
        .copy_from_slice(&[1, 2, 3, 255, 4, 5, 6, 255]);
    let bmp = cut(&source, (0, 0), (1, 2), 1).to_bmp();
    assert_eq!(bmp.len(), 54 + 8);
    assert_eq!(&bmp[..2], b"BM");
    assert_eq!(bmp[2..6], 62u32.to_le_bytes());
    assert_eq!(bmp[54..], [4, 5, 6, 0, 1, 2, 3, 0]);
}

/// Black text on white at `(left, top)`.
fn write(picture: &mut Picture, words: &str, px: u32, (left, top): (u32, u32)) {
    let mask = GdiText.rasterise(words, px).expect("GDI draws");
    let width = picture.width();
    for y in 0..mask.height() {
        for x in 0..mask.width() {
            let value = 255 - mask.coverage()[(y * mask.width() + x) as usize];
            let at = (((top + y) * width + left + x) * 4) as usize;
            picture.bgra_mut()[at..at + 3].fill(value);
        }
    }
}

/// The tag of an English reader, or `None` after saying why the test does nothing.
fn english() -> Option<String> {
    let available = languages().expect("Windows lists its readers");
    let found = matching(&available, "en-US").map(|language| language.tag.clone());
    if found.is_none() {
        eprintln!("SKIPPED: Windows has no English reader here");
    }
    found
}

#[test]
fn reads_a_small_rendered_line() {
    let Some(tag) = english() else { return };
    let mut page = picture(420, 60);
    write(&mut page, "The quick brown fox jumps", 16, (10, 10));
    let read = read(&page, &tag, &Cancel::new()).expect("read");
    assert_eq!(read, "The quick brown fox jumps");
}

#[test]
fn reads_each_line_of_a_tall_and_wide_picture_once() {
    let Some(tag) = english() else { return };
    // Taller and wider than one slice, with lines on and around the edges of the slices.
    let mut page = picture(4200, 4400);
    let tops = [40, 1000, 1880, 1960, 2040, 2120, 3000, 3800, 3900, 4300];
    let names = [
        "alpha", "bravo", "charlie", "delta", "foxtrot", "golf", "hotel", "india", "juliet", "kilo",
    ];
    let mut expected = Vec::new();
    for (top, name) in tops.into_iter().zip(names) {
        // Runs across the edge between the first two columns of slices.
        let line = format!("the {name} window reads every single word of this long line");
        write(&mut page, &line, 24, (1500, top));
        expected.push(line);
    }
    let read = read(&page, &tag, &Cancel::new()).expect("read");
    let found: Vec<&str> = read.lines().collect();
    assert_eq!(found, expected);
}

#[test]
fn refuses_an_unknown_language_and_stops_when_told() {
    let page = picture(100, 100);
    let cancel = Cancel::new();
    assert_eq!(read(&page, "tlh", &cancel), Err(OcrError::NoReader));
    assert_eq!(read(&page, "not a tag!", &cancel), Err(OcrError::NoReader));
    cancel.cancel();
    assert_eq!(read(&page, "en-US", &cancel), Err(OcrError::Cancelled));
    let Some(tag) = english() else { return };
    let late = read_within(&picture(2000, 2000), &tag, &Cancel::new(), Duration::ZERO);
    assert_eq!(late, Err(OcrError::TimedOut));
}

#[test]
fn finds_nothing_in_a_blank_or_tiny_picture() {
    let Some(tag) = english() else { return };
    for (width, height) in [(0, 0), (1, 1), (300, 200)] {
        let read = read(&picture(width, height), &tag, &Cancel::new());
        assert_eq!(read, Ok(String::new()), "{width}x{height}");
    }
}

#[test]
fn knows_the_user_languages() {
    assert!(!user_languages().expect("Windows lists them").is_empty());
}
