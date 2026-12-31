use super::*;

#[test]
fn columns_count_characters_not_bytes() {
    let text = "ab\n中文😀x";
    let offset = text.find('x').unwrap();
    assert_eq!(position(text, offset), Position { line: 2, column: 4 });
}

#[test]
fn crlf_and_lf_break_lines_and_a_lone_return_does_not() {
    let text = "a\r\nb\rc\nd";
    assert_eq!(position(text, text.len()), Position { line: 3, column: 2 });
    assert_eq!(position("a\rb", 3), Position { line: 1, column: 4 });
}

#[test]
fn offsets_inside_a_character_and_past_the_end_are_clamped() {
    assert_eq!(position("é", 1), Position { line: 1, column: 1 });
    assert_eq!(position("é", 99), Position { line: 1, column: 2 });
}

#[test]
fn a_cursor_can_go_back() {
    let mut cursor = Cursor::new("a\nb");
    assert_eq!(cursor.at(3).line, 2);
    assert_eq!(cursor.at(0), Position { line: 1, column: 1 });
}
