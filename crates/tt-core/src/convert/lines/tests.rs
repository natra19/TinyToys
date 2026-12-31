use super::{ConvertError, MAX_TEXT_BYTES};

fn remove_line_breaks(text: &str) -> String {
    super::remove_line_breaks(text).expect("within the limit")
}

#[test]
fn spec_examples() {
    let cases = [
        ("The quick brown\nfox jumps.", "The quick brown fox jumps."),
        (
            "First line\nof one.\n\n\nSecond\nparagraph.\n",
            "First line of one.\n\nSecond paragraph.",
        ),
        ("a well-\nknown fact", "a well-known fact"),
        ("more infor-\nmation", "more infor-mation"),
        ("pages 3 -\n5", "pages 3 - 5"),
    ];
    for (input, expected) in cases {
        for newline in ["\n", "\r\n", "\r"] {
            let kept = if newline == "\r\n" { "\r\n" } else { "\n" };
            assert_eq!(
                remove_line_breaks(&input.replace('\n', newline)),
                expected.replace('\n', kept),
                "{input:?} with {newline:?}"
            );
        }
    }
}

#[test]
fn line_ends_are_trimmed_and_whitespace_lines_separate_paragraphs() {
    assert_eq!(remove_line_breaks("  a \t\n  b  \n \t \nc"), "a b\n\nc");
    assert_eq!(remove_line_breaks(" \n\n"), "");
    assert_eq!(remove_line_breaks(""), "");
}

#[test]
fn chinese_and_japanese_join_without_a_space() {
    assert_eq!(
        remove_line_breaks("中文\n内容。\n下一行"),
        "中文内容。下一行"
    );
    assert_eq!(remove_line_breaks("これは\nテストです"), "これはテストです");
    assert_eq!(
        remove_line_breaks("中文\nEnglish\n中文"),
        "中文 English 中文"
    );
    assert_eq!(remove_line_breaks("한국어\n텍스트"), "한국어 텍스트");
}

#[test]
fn soft_hyphens_at_line_ends_are_removed() {
    assert_eq!(remove_line_breaks("infor\u{AD}\nmation"), "information");
    assert_eq!(remove_line_breaks("end\u{AD}\n\nnext\u{AD}"), "end\n\nnext");
}

#[test]
fn decomposed_vietnamese_and_emoji() {
    // "à-" written with a combining grave accent.
    assert_eq!(remove_line_breaks("a\u{300}-\nb"), "a\u{300}-b");
    assert_eq!(remove_line_breaks("vui 😀\n😀 nhé"), "vui 😀 😀 nhé");
}

#[test]
fn input_and_output_are_capped() {
    let big = "a".repeat(MAX_TEXT_BYTES + 1);
    assert_eq!(super::remove_line_breaks(&big), Err(ConvertError::TooLarge));
    let growing = format!("\r\n{}", "a\n\n".repeat(MAX_TEXT_BYTES / 3 - 2));
    assert_eq!(
        super::remove_line_breaks(&growing),
        Err(ConvertError::TooLarge)
    );
}
