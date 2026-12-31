use super::*;

fn all(line: &str) -> Segment {
    Segment {
        start: 0,
        end: line.len(),
    }
}

#[test]
fn tabs_become_spaces_and_controls_become_dots() {
    let line = "a\tb\u{1}\u{202e}";
    let found = runs(line, all(line), 80, &Paint::default());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].text, "a   b··");
    assert_eq!(found[0].cols, 7);
}

#[test]
fn leading_and_trailing_spaces_stay() {
    let line = "  x  ";
    let found = runs(line, all(line), 80, &Paint::default());
    assert_eq!(found[0].text, "  x  ");
    assert_eq!(found[0].cols, 5);
}

#[test]
fn each_kind_of_wide_glyph_gets_its_own_run() {
    let line = "a漢字あ😀z";
    let found = runs(line, all(line), 80, &Paint::default());
    let shape: Vec<_> = found
        .iter()
        .map(|r| (r.text.as_str(), r.col, r.cols, r.glyphs))
        .collect();
    assert_eq!(
        shape,
        [
            ("a", 0, 1, 0),
            ("漢字", 1, 4, 2),
            ("あ", 5, 2, 1),
            ("😀", 7, 2, 1),
            ("z", 9, 1, 0),
        ]
    );
}

#[test]
fn words_and_selection_split_runs_and_are_drawn_in_ink() {
    let line = "\"key\": 12";
    let spans = [
        (0..5, Class::Key),
        (5..7, Class::Punct),
        (7..9, Class::Number),
    ];
    let word = 1..4;
    let paint = Paint {
        spans: &spans,
        words: std::slice::from_ref(&word),
        word_back: Back::AddedWord,
        selected: Some(7..10),
        cr: false,
    };
    let found = runs(line, all(line), 80, &paint);
    let shape: Vec<_> = found
        .iter()
        .map(|r| (r.text.as_str(), r.class, r.back))
        .collect();
    assert_eq!(
        shape,
        [
            ("\"", Class::Key, Back::None),
            ("key", Class::Plain, Back::AddedWord),
            ("\"", Class::Key, Back::None),
            (": ", Class::Punct, Back::None),
            // with a cell past the line: the selection goes on to the next one
            ("12 ", Class::Plain, Back::Selected),
        ]
    );
}

#[test]
fn past_sixty_four_runs_the_rest_is_one_plain_run() {
    let line = "1,".repeat(100);
    let spans: Vec<_> = (0..200)
        .map(|i| {
            let class = if i % 2 == 0 {
                Class::Number
            } else {
                Class::Punct
            };
            (i..i + 1, class)
        })
        .collect();
    let paint = Paint {
        spans: &spans,
        ..Paint::default()
    };
    let found = runs(&line, all(&line), 200, &paint);
    assert_eq!(found.len(), 64);
    assert_eq!(found[63].class, Class::Plain);
    assert_eq!(found.iter().map(|r| r.cols).sum::<usize>(), 200);
}

#[test]
fn a_cr_that_counts_is_shown() {
    let paint = Paint {
        cr: true,
        ..Paint::default()
    };
    let found = runs("a", all("a"), 80, &paint);
    let text: String = found.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(text, "a␍");
}
