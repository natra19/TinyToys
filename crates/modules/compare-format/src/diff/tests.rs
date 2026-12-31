use std::time::Duration;

use super::*;
use crate::text::MAX_BYTES;

fn run(left: &str, right: &str, options: Options) -> Arc<Comparison> {
    Arc::new(
        compare(
            Arc::new(left.to_owned()),
            Arc::new(right.to_owned()),
            options,
            &AtomicBool::new(false),
            Instant::now() + DEADLINE,
        )
        .expect("compares"),
    )
}

fn plain(left: &str, right: &str) -> Arc<Comparison> {
    run(left, right, Options::default())
}

const IDENTICAL: &str = "The two sides are identical.";
const NO_DIFFERENCES: &str = "No differences with the current options.";

/// One token per row: sign, then the text of the left or else the right line.
fn draw(list: &RowList) -> Vec<String> {
    let comparison = list.comparison();
    let text = |side, line: Option<usize>| {
        line.map_or("·", |line| {
            &comparison.source(side)[comparison.line_range(side, line)]
        })
    };
    (0..list.len())
        .map(|row| match list.row(row).expect("row") {
            Row::Gap { hidden } => format!("…{hidden}"),
            Row::Lines {
                kind, left, right, ..
            } => {
                let sign = match kind {
                    RowKind::Context => ' ',
                    RowKind::Added => '+',
                    RowKind::Removed => '-',
                    RowKind::Changed => '~',
                };
                format!(
                    "{sign}{}|{}",
                    text(Side::Left, left),
                    text(Side::Right, right)
                )
            }
        })
        .collect()
}

fn numbered(range: Range<usize>) -> String {
    range.map(|n| format!("{n}\n")).collect()
}

#[test]
fn lines_are_paired_in_order_and_counted() {
    let comparison = plain("a\nb\nc\nd\n", "a\nB\nC\nX\nd\ne\n");
    assert_eq!(comparison.status(), "2 changes · +4 −2");
    assert_eq!(comparison.equality_message(), None);
    let side = RowList::new(Arc::clone(&comparison), DiffView::SideBySide, false);
    assert_eq!(
        draw(&side),
        [" a|a", "~b|B", "~c|C", "+·|X", " d|d", "+·|e"]
    );
    assert_eq!((side.change_row(0), side.change_row(1)), (Some(1), Some(5)));
    assert_eq!(side.change_row(2), None);
    let unified = RowList::new(comparison, DiffView::Unified, false);
    assert_eq!(
        draw(&unified),
        [
            " a|a", "-b|·", "-c|·", "+·|B", "+·|C", "+·|X", " d|d", "+·|e"
        ]
    );
    let pair = |row| match unified.row(row) {
        Some(Row::Lines { pair, .. }) => pair,
        _ => None,
    };
    assert_eq!((pair(1), pair(3)), (Some((1, 1)), Some((1, 1))));
    assert_eq!((pair(2), pair(5)), (Some((2, 2)), None));
    assert_eq!(unified.row(8), None);
}

#[test]
fn one_change_is_singular() {
    assert_eq!(plain("a", "b").status(), "1 change · +1 −1");
}

#[test]
fn empty_sides_are_all_added_or_removed() {
    let added = plain("", "a\nb\n");
    assert_eq!(added.status(), "1 change · +2 −0");
    let list = RowList::new(added, DiffView::SideBySide, true);
    assert_eq!(draw(&list), ["+·|a", "+·|b"]);
    assert_eq!(plain("a", "").status(), "1 change · +0 −1");
    let both = compare(
        Arc::default(),
        Arc::default(),
        Options::default(),
        &AtomicBool::new(false),
        Instant::now() + DEADLINE,
    );
    let error = both.expect_err("nothing to compare");
    assert_eq!(error.to_string(), "Add text on both sides to compare.");
}

#[test]
fn identical_is_not_the_same_as_no_differences() {
    assert_eq!(plain("a\n", "a\n").equality_message(), Some(IDENTICAL));
    // line endings are ignored by default, and so is a missing final break
    for right in ["a\r\nb\r\n", "a\nb", "a\r\nb\n"] {
        let comparison = plain("a\nb\n", right);
        assert_eq!(comparison.equality_message(), Some(NO_DIFFERENCES));
        assert_eq!(comparison.change_count(), 0);
    }
}

#[test]
fn compared_line_endings_mark_the_differing_cr() {
    let strict = Options {
        ignore_line_endings: false,
        ..Options::default()
    };
    let comparison = run("a\r\nb\nc\r\n", "a\nb\nc\r\n", strict);
    assert_eq!(comparison.status(), "1 change · +1 −1");
    let list = RowList::new(comparison, DiffView::Unified, false);
    let marks: Vec<_> = (0..list.len())
        .filter_map(|row| match list.row(row) {
            Some(Row::Lines {
                left_cr, right_cr, ..
            }) => Some((left_cr, right_cr)),
            _ => None,
        })
        .collect();
    assert_eq!(
        marks,
        [
            (true, false),
            (false, false),
            (false, false),
            (false, false)
        ]
    );
    assert_eq!(run("a\n", "a", strict).change_count(), 1);
    // a CR alone is part of the line
    assert_eq!(plain("a\rb", "a b").change_count(), 1);
}

#[test]
fn whitespace_and_case_options_change_only_the_key() {
    let options = |whitespace, ignore_case| Options {
        whitespace,
        ignore_case,
        ..Options::default()
    };
    let same = |left, right, options| run(left, right, options).change_count() == 0;
    let keep = options(Whitespace::Keep, false);
    let trailing = options(Whitespace::Trailing, false);
    let all = options(Whitespace::All, false);
    assert!(!same("a b ", "a b", keep));
    assert!(same("a b \t", "a b", trailing) && !same(" a", "a", trailing));
    assert!(same(" a  b", "ab", all));
    assert!(!same("Ärger", "äRGER", keep));
    assert!(same("Ärger", "äRGER", options(Whitespace::Keep, true)));
    let comparison = run("A \n", "a\n", options(Whitespace::All, true));
    assert_eq!(comparison.equality_message(), Some(NO_DIFFERENCES));
    let list = RowList::new(comparison, DiffView::SideBySide, false);
    assert_eq!(draw(&list), [" A |a"]);
}

#[test]
fn unchanged_runs_collapse_around_changes_and_expand() {
    let left = numbered(0..40);
    let right = left.replace("\n20\n", "\nx\n");
    let comparison = plain(&left, &right);
    let mut list = RowList::new(Arc::clone(&comparison), DiffView::SideBySide, true);
    assert_eq!(
        draw(&list),
        [
            "…17", " 17|17", " 18|18", " 19|19", "~20|x", " 21|21", " 22|22", " 23|23", "…16"
        ]
    );
    assert_eq!(list.change_row(0), Some(4));
    assert!(!list.expand(1) && !list.expand(99));
    assert!(list.expand(0));
    assert_eq!(list.change_row(0), Some(20));
    assert_eq!(list.len(), 25);
    assert!(list.expand(24));
    assert_eq!(list.len(), 40);
    let open = RowList::new(comparison, DiffView::SideBySide, false);
    assert_eq!(draw(&open), draw(&list));
}

#[test]
fn only_more_than_four_hidden_lines_make_a_gap() {
    for (between, expected) in [(10, None), (11, Some(5))] {
        let left = format!("a\n{}b\n", numbered(0..between));
        let right = format!("A\n{}B\n", numbered(0..between));
        let list = RowList::new(plain(&left, &right), DiffView::SideBySide, true);
        let gap = (0..list.len()).find_map(|row| match list.row(row) {
            Some(Row::Gap { hidden }) => Some(hidden),
            _ => None,
        });
        assert_eq!(gap, expected, "{between} lines");
    }
    let identical = plain(&numbered(0..10), &numbered(0..10));
    let list = RowList::new(identical, DiffView::Unified, true);
    assert_eq!(draw(&list), ["…10"]);
}

fn marked(left: &str, right: &str, options: Options) -> Option<(Vec<String>, Vec<String>)> {
    let comparison = run(left, right, options);
    let diff = comparison.words(0, 0)?;
    let take = |side, ranges: Vec<Range<usize>>| {
        ranges
            .into_iter()
            .map(|range| comparison.source(side)[range].to_owned())
            .collect()
    };
    Some((take(Side::Left, diff.left), take(Side::Right, diff.right)))
}

fn marks(left: &[&str], right: &[&str]) -> Option<(Vec<String>, Vec<String>)> {
    let own = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
    Some((own(left), own(right)))
}

#[test]
fn words_follow_the_spec() {
    let keep = Options::default();
    assert_eq!(
        marked("let max_len = 10;", "let max_size = 10;", keep),
        marks(&["max_len"], &["max_size"])
    );
    // every other character is a word of its own, spaces run together
    assert_eq!(marked("a == b", "a != b", keep), marks(&["="], &["!"]));
    assert_eq!(marked("a  b c", "a b c", keep), marks(&["  "], &[" "]));
    // each CJK character is a word
    assert_eq!(
        marked("我喜欢茶", "我喜欢水", keep),
        marks(&["茶"], &["水"])
    );
    // a combining mark stays with its word
    assert_eq!(
        marked("xin cha\u{300}o", "xin chao", keep),
        marks(&["cha\u{300}o"], &["chao"])
    );
    let lenient = Options {
        whitespace: Whitespace::All,
        ignore_case: true,
        ..keep
    };
    assert_eq!(marked("A  b x", "a b y", lenient), marks(&["x"], &["y"]));
}

#[test]
fn long_or_unrelated_lines_get_no_word_highlight() {
    let keep = Options::default();
    assert_eq!(marked("abc def", "ghi+jkl", keep), None);
    let long = "a ".repeat(1000);
    assert!(marked(&long, &format!("{}b", &long[..1999]), keep).is_some());
    assert_eq!(marked(&long, &format!("{long}b"), keep), None);
    assert_eq!(marked("", "a", keep), None);
}

#[test]
fn the_line_limit_holds_per_side() {
    let at_limit = "\n".repeat(MAX_LINES);
    assert_eq!(plain(&at_limit, "a").line_count(Side::Left), MAX_LINES);
    let over = compare(
        Arc::new("a".to_owned()),
        Arc::new("\n".repeat(MAX_LINES + 1)),
        Options::default(),
        &AtomicBool::new(false),
        Instant::now() + DEADLINE,
    );
    assert_eq!(
        over.expect_err("too long").to_string(),
        "Too many lines to compare. The limit is 200,000."
    );
}

#[test]
fn a_cancelled_job_gives_no_result() {
    let text = Arc::new("a".to_owned());
    let result = compare(
        Arc::clone(&text),
        text,
        Options::default(),
        &AtomicBool::new(true),
        Instant::now() + DEADLINE,
    );
    assert_eq!(result.expect_err("cancelled"), DiffError::Cancelled);
}

/// Distinct lines in another order, so that the search is long.
fn shuffled(lines: usize, step: usize) -> String {
    (0..lines)
        .map(|n| format!("{}\n", n * step % 50_021))
        .collect()
}

#[test]
fn a_passed_deadline_gives_a_whole_but_approximate_result() {
    let (left, right) = (shuffled(20_000, 7), shuffled(20_000, 11));
    let comparison = compare(
        Arc::new(left),
        Arc::new(right),
        Options::default(),
        &AtomicBool::new(false),
        Instant::now() - Duration::from_millis(1),
    )
    .expect("compares");
    assert!(comparison.is_approximate());
    let mut covered = (0, 0);
    for block in &comparison.blocks {
        assert_eq!((block.left.start, block.right.start), covered);
        covered = (block.left.end, block.right.end);
    }
    assert_eq!(covered, (20_000, 20_000));
    assert!(!plain("a", "b").is_approximate());
}

#[test]
fn hostile_input_never_panics() {
    let pieces = [
        "", "\n", "\r", "\r\n", " ", "\t", "a", "漢", "😀", "\u{301}", "\u{200d}",
    ];
    let mut seed = 3_u32;
    let mut text = || {
        (0..40)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                pieces[(seed >> 16) as usize % pieces.len()]
            })
            .collect::<String>()
    };
    for round in 0..300 {
        let options = Options {
            whitespace: [Whitespace::Keep, Whitespace::Trailing, Whitespace::All][round % 3],
            ignore_case: round % 2 == 0,
            ignore_line_endings: round % 5 == 0,
            as_json: false,
        };
        let comparison = run(&text(), &text(), options);
        for view in [DiffView::SideBySide, DiffView::Unified] {
            let list = RowList::new(Arc::clone(&comparison), view, round % 2 == 0);
            for row in 0..list.len() {
                if let Some(Row::Lines {
                    pair: Some((l, r)), ..
                }) = list.row(row)
                {
                    let _ = comparison.words(l, r);
                }
            }
        }
    }
}

#[test]
fn large_inputs_compare_in_time() {
    let line = "x".repeat(MAX_BYTES / MAX_LINES - 8);
    let left: String = (0..MAX_LINES).map(|n| format!("{n:06} {line}\n")).collect();
    let right = left.replace("00 x", "00 y");
    let started = Instant::now();
    let comparison = plain(&left, &right);
    println!(
        "{} bytes a side, {}: {:?}",
        left.len(),
        comparison.status(),
        started.elapsed()
    );
    let list = RowList::new(comparison, DiffView::Unified, false);
    assert_eq!(list.len(), MAX_LINES + 2000);

    let (left, right) = (shuffled(MAX_LINES, 7), shuffled(MAX_LINES, 11));
    let started = Instant::now();
    let comparison = plain(&left, &right);
    println!(
        "unrelated 200,000 lines: {:?}, approximate {}",
        started.elapsed(),
        comparison.is_approximate()
    );
}

const AS_JSON: Options = Options {
    whitespace: Whitespace::Keep,
    ignore_case: false,
    ignore_line_endings: true,
    as_json: true,
};

fn json_error(left: &str, right: &str) -> String {
    compare(
        Arc::new(left.to_owned()),
        Arc::new(right.to_owned()),
        AS_JSON,
        &AtomicBool::new(false),
        Instant::now() + DEADLINE,
    )
    .expect_err("no result")
    .to_string()
}

#[test]
fn json_compare_ignores_order_layout_comments_and_escapes() {
    let left = "{\"b\": [1, {}], // c\n \"a\": \"\\u0041\\/\", }";
    let right = "{\"a\":\"A/\",\"b\":[1,{},]}";
    let comparison = run(left, right, AS_JSON);
    assert!(comparison.is_json());
    assert_eq!(comparison.equality_message(), Some(NO_DIFFERENCES));
    assert_eq!(
        comparison.source(Side::Left),
        "{\n  \"a\": \"A/\",\n  \"b\": [\n    1,\n    {}\n  ]\n}"
    );
    assert_eq!(comparison.duplicate_note(), None);
    assert_eq!(run("[]", "[]", AS_JSON).equality_message(), Some(IDENTICAL));
}

#[test]
fn json_compare_keeps_array_order_and_number_text() {
    for (left, right) in [("[1,2]", "[2,1]"), ("1.0", "1"), ("1e2", "100")] {
        assert_eq!(
            run(left, right, AS_JSON).change_count(),
            1,
            "{left} {right}"
        );
    }
    let changed = run("{\"a\":1,\"b\":2}", "{\"b\":3,\"a\":1}", AS_JSON);
    assert_eq!(changed.status(), "1 change · +1 −1");
}

#[test]
fn json_compare_sorts_by_code_point_and_keeps_duplicates_in_order() {
    let comparison = run(
        "{\"\u{10000}\":0,\"\u{ffff}\":0,\"k\":2,\"Z\":0,\"k\":1}",
        "{}",
        AS_JSON,
    );
    assert_eq!(
        comparison.source(Side::Left),
        "{\n  \"Z\": 0,\n  \"k\": 2,\n  \"k\": 1,\n  \"\u{ffff}\": 0,\n  \"\u{10000}\": 0\n}"
    );
    assert_eq!(
        comparison.duplicate_note().as_deref(),
        Some("Duplicate keys: 1 on the left, 0 on the right.")
    );
}

#[test]
fn json_compare_writes_minimal_escapes() {
    let comparison = run("\"\\u0001\\b\\f\\n\\r\\t\\\"\\\\\\u00e9\"", "1", AS_JSON);
    assert_eq!(
        comparison.source(Side::Left),
        "\"\\u0001\\b\\f\\n\\r\\t\\\"\\\\é\""
    );
}

#[test]
fn json_compare_names_the_side_that_does_not_parse() {
    let left = json_error("{\"é\": }", "1");
    assert!(
        left.starts_with("Left isn't valid JSON: Line 1, column 7: "),
        "{left}"
    );
    let right = json_error("1", "");
    assert!(
        right.starts_with("Right isn't valid JSON: Line 1, column 1: "),
        "{right}"
    );
    let deep = format!("{}{}", "[".repeat(501), "]".repeat(501));
    assert_eq!(json_error(&deep, "1"), "Nested too deeply (limit 500).");
    let at_limit = format!("{}{}", "[".repeat(500), "]".repeat(500));
    assert_eq!(run(&at_limit, &at_limit, AS_JSON).change_count(), 0);
    let wide = format!("[{}0]", "0,".repeat(MAX_LINES));
    assert_eq!(
        json_error(&wide, "1"),
        "Too many lines to compare. The limit is 200,000."
    );
}
