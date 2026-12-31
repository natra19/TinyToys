use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use unicode_segmentation::UnicodeSegmentation;

use super::*;
use crate::viewer::{Document, Language};

const PIECES: [&str; 14] = [
    "a",
    "b",
    " ",
    "\t",
    "漢",
    "あ",
    "😀",
    "👨\u{200d}👩\u{200d}👧",
    "e\u{301}",
    "ệ",
    "🇻🇳",
    "\u{1}",
    "\u{200b}",
    "word ",
];

/// A small deterministic generator: xorshift.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }

    fn line(&mut self, pieces: usize) -> String {
        (0..pieces)
            .map(|_| PIECES[self.below(PIECES.len())])
            .collect()
    }
}

fn index_of(line: &str, columns: usize) -> (RowIndex, Content) {
    let cancel = AtomicBool::new(false);
    let document = Document::new(Arc::from(line), Language::Plain, &cancel).expect("document");
    let content = Content::plain(document);
    let index = RowIndex::build(&content, columns, &cancel).expect("index");
    (index, content)
}

fn check(line: &str, columns: usize) {
    let found: Vec<Segment> = segments(line, 0, columns).collect();
    let boundaries: Vec<usize> = line
        .grapheme_indices(true)
        .map(|g| g.0)
        .chain([line.len()])
        .collect();
    let mut at = 0;
    for segment in &found {
        assert_eq!(segment.start, at, "gap in {line:?} at {columns}");
        assert!(boundaries.contains(&segment.end), "split in {line:?}");
        let mut col = 0;
        let mut count = 0;
        for grapheme in line[segment.start..segment.end].graphemes(true) {
            let width = width_at(grapheme, col, columns);
            col += width;
            count += usize::from(width > 0);
        }
        assert!(col <= columns || count == 1, "too wide: {line:?} {columns}");
        at = segment.end;
    }
    assert_eq!(at, line.len());

    let (index, _content) = index_of(line, columns);
    assert_eq!(index.len(), found.len(), "count of {line:?} at {columns}");
    for (k, &segment) in found.iter().enumerate() {
        assert_eq!(index.segment(0, Side::Left, line, k), Some(segment));
        let holder = index.segment_of(0, Side::Left, line, segment.start, false);
        assert_eq!(holder, (k, segment), "{line:?} at {columns}");
        if k > 0 {
            let above = index.segment_of(0, Side::Left, line, segment.start, true);
            assert_eq!(above, (k - 1, found[k - 1]));
        }
    }
    assert_eq!(index.segment(0, Side::Left, line, found.len()), None);
}

#[test]
fn any_line_wraps_into_whole_graphemes_that_cover_it() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for _ in 0..400 {
        let length = random.below(60);
        let line = random.line(length);
        check(&line, 1 + random.below(30));
    }
}

#[test]
fn long_lines_are_found_from_marks() {
    let mut random = Random(42);
    let mixed = random.line(6000);
    assert!(mixed.len() > LONG_LINE);
    check(&mixed, 7);
    check(&"x".repeat(10_000), 33);
}

#[test]
fn a_tab_reaches_the_next_multiple_of_four_and_never_leaves_the_row() {
    assert_eq!(width_at("\t", 0, 80), 4);
    assert_eq!(width_at("\t", 6, 80), 2);
    assert_eq!(width_at("\t", 9, 10), 1);
    assert_eq!(width_at("漢", 0, 80), 2);
    assert_eq!(width_at("e\u{301}", 0, 80), 1);
    assert_eq!(width_at("\u{202e}", 0, 80), 1);
}

#[test]
fn a_wide_character_that_does_not_fit_starts_the_next_row() {
    let found: Vec<_> = segments("abc漢d", 0, 4).collect();
    assert_eq!(found[0].end, 3);
    assert_eq!(found.len(), 2);
}

#[test]
fn clicks_round_to_the_nearest_grapheme_boundary() {
    let line = "a漢b";
    let all = Segment {
        start: 0,
        end: line.len(),
    };
    assert_eq!(byte_at(line, all, 0.4, 80), 0);
    assert_eq!(byte_at(line, all, 0.6, 80), 1);
    assert_eq!(byte_at(line, all, 1.9, 80), 1);
    assert_eq!(byte_at(line, all, 2.1, 80), 4);
    assert_eq!(byte_at(line, all, 99.0, 80), 5);
    assert_eq!(column_of(line, all, 4, 80), 3);
}

#[test]
fn the_view_stops_at_the_row_cap() {
    let text = "x\n".repeat(ROW_CAP + 10);
    let (index, _content) = index_of(&text, 80);
    assert_eq!(index.len(), ROW_CAP);
    assert!(index.capped);
    let (exact, _content) = index_of(&"x\n".repeat(ROW_CAP), 80);
    assert!(!exact.capped);
}

#[test]
fn indexing_stops_when_cancelled() {
    let (_, content) = index_of("a\nb", 10);
    assert!(RowIndex::build(&content, 10, &AtomicBool::new(true)).is_none());
}

#[test]
fn a_row_never_holds_more_than_its_bytes() {
    for line in [
        "\u{200b}".repeat(100_000),
        format!("a{}", "\u{301}".repeat(100_000)),
        "👨\u{200d}".repeat(20_000),
        format!(
            "{}e\u{301}{}",
            "\u{200b}".repeat(2_730),
            "\u{200b}".repeat(3_000)
        ),
    ] {
        let rows: Vec<Segment> = segments(&line, 0, 80).collect();
        assert!(rows.iter().all(|s| s.end - s.start <= MAX_ROW_BYTES));
        assert!(rows.windows(2).all(|w| w[0].end == w[1].start));
        assert_eq!(rows.last().map(|s| s.end), Some(line.len()));
        // a grapheme of sane length stays whole
        if let Some(at) = line.find("e\u{301}") {
            assert!(rows.iter().all(|s| s.start != at + 1));
        }
    }
}
