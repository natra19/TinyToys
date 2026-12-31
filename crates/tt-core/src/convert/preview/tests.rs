use super::*;

#[test]
fn short_text_is_unchanged_apart_from_line_breaks() {
    assert_eq!(preview("a\r\nb\rc"), "a\nb\nc");
}

#[test]
fn keeps_six_lines() {
    assert_eq!(preview("1\n2\n3\n4\n5\n6\n7\n8"), "1\n2\n3\n4\n5\n6…");
    assert_eq!(preview("1\n2\n3\n4\n5\n6"), "1\n2\n3\n4\n5\n6");
}

#[test]
fn never_cuts_inside_a_grapheme() {
    let family = "👨\u{200D}👩\u{200D}👧";
    let out = preview(&family.repeat(1000));
    let body = out.strip_suffix('…').expect("cut");
    assert!(body.chars().count() <= MAX_CHARS);
    assert_eq!(body.len() % family.len(), 0);
}

#[test]
fn a_huge_cluster_is_dropped_whole() {
    let zalgo = format!("a{}", "\u{0301}".repeat(100_000));
    assert_eq!(preview(&zalgo), "…");
}
