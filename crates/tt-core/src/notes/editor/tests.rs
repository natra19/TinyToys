use super::*;
use crate::notes::inline;

/// An editor on `marked`, where `[` and `]` are written as `«` and `»`, and a caret as `|`.
fn editor(marked: &str) -> Editor {
    let mut text = String::new();
    let (mut anchor, mut cursor) = (0, 0);
    for c in marked.chars() {
        match c {
            '«' => anchor = text.len(),
            '»' => cursor = text.len(),
            '|' if !marked.contains("||") => (anchor, cursor) = (text.len(), text.len()),
            _ => text.push(c),
        }
    }
    let mut editor = Editor::new(text);
    editor.select(anchor, cursor);
    editor
}

fn marked(editor: &Editor) -> String {
    let (anchor, cursor) = editor.selection();
    let mut out = editor.text().to_owned();
    if anchor == cursor {
        out.insert(cursor, '|');
    } else if anchor < cursor {
        out.insert(cursor, '»');
        out.insert(anchor, '«');
    } else {
        out.insert(anchor, '«');
        out.insert(cursor, '»');
    }
    out
}

fn after(input: &str, format: Format) -> String {
    let mut editor = editor(input);
    editor.apply(format).expect("fits");
    marked(&editor)
}

/// Checks the result, that applying again gives the text back, and that one undo does too.
fn toggles(input: &str, format: Format, expected: &str) {
    let mut editor = editor(input);
    let original = editor.text().to_owned();
    editor.apply(format).expect("fits");
    assert_eq!(marked(&editor), expected, "{input} {format:?}");
    let applied = editor.text().to_owned();
    editor.apply(format).expect("fits");
    assert_eq!(editor.text(), original, "{input} {format:?} twice");
    assert!(editor.undo() && editor.text() == applied);
    assert!(editor.undo() && editor.text() == original);
}

#[test]
fn inline_marks_wrap_and_unwrap() {
    use Format::{Bold, Code, Italic, Strikethrough};
    toggles("a «word» b", Bold, "a **«word»** b");
    toggles("a «word» b", Italic, "a *«word»* b");
    toggles("a «word» b", Strikethrough, "a ~~«word»~~ b");
    toggles("a «word» b", Code, "a `«word»` b");
    toggles("in«sid»e", Bold, "in**«sid»**e");
    toggles("a« two words »b", Bold, "a« **two words** »b");
    toggles("»back«", Bold, "**»back«**");
    toggles("«Ghi chú 👨‍👩‍👧»", Italic, "*«Ghi chú 👨‍👩‍👧»*");
    toggles("**«bold»**", Italic, "***«bold»***");
    toggles("*«it»*", Bold, "***«it»***");
    toggles("~~«x»~~", Bold, "~~**«x»**~~");
    toggles("**«x»**!", Code, "**`«x»`**!");
    toggles("«a`b»", Code, "``«a`b»``");
}

#[test]
fn a_selection_that_takes_the_marks_unwraps() {
    assert_eq!(after("«**x**»", Format::Bold), "«x»");
    assert_eq!(after("a «__x y__» b", Format::Bold), "a «x y» b");
    assert_eq!(after("«`x`»", Format::Code), "«x»");
}

#[test]
fn partly_formatted_text_becomes_one_span() {
    assert_eq!(after("«a **b** c»", Format::Bold), "**«a b c»**");
    assert_eq!(after("«**a** and **b**»", Format::Bold), "**«a and b»**");
    assert_eq!(after("**a «b** c»", Format::Bold), "**a «b c»**");
}

#[test]
fn part_of_a_span_can_be_taken_out_and_put_back() {
    toggles(
        "**one «two» three**",
        Format::Bold,
        "**one** «two» **three**",
    );
    toggles("**a«b»c**", Format::Bold, "**a**«b»**c**");
    toggles("**«a» b**", Format::Bold, "«a» **b**");
}

#[test]
fn a_caret_acts_on_its_word_or_makes_an_empty_pair() {
    toggles("a wo|rd", Format::Bold, "a **wo|rd**");
    toggles(
        "Tie\u{302}\u{301}|ng",
        Format::Italic,
        "*Tie\u{302}\u{301}|ng*",
    );
    toggles("a |", Format::Bold, "a **|**");
    toggles("|", Format::Italic, "*|*");
    toggles("end|", Format::Code, "end`|`");
    toggles("**|**", Format::Italic, "***|***");
}

#[test]
fn several_lines_keep_their_markers() {
    toggles(
        "- [ ] «one\r\n\r\n## two\r\n3. three»",
        Format::Bold,
        "- [ ] **«one**\r\n\r\n## **two**\r\n3. **three»**",
    );
    assert_eq!(after("«**a**\nb»", Format::Bold), "«**a**\n**b»**");
}

#[test]
fn a_selection_never_splits_a_character() {
    // The selection ends between a letter and its combining mark.
    let mut editor = Editor::new("e\u{301}x");
    editor.select(0, 1);
    editor.apply(Format::Bold).expect("fits");
    assert_eq!(editor.text(), "**e\u{301}**x");
    // Offsets inside a character are moved back.
    editor.select(3, 4);
    assert_eq!(editor.selection(), (3, 3));
}

#[test]
fn links() {
    toggles("see «docs» now", Format::Link, "see [docs](|) now");
    toggles(
        "«https://a.example»",
        Format::Link,
        "[|](https://a.example)",
    );
    toggles("a |", Format::Link, "a [|]()");
    toggles("wo|rd", Format::Link, "[word](|)");
    assert_eq!(after("[te|xt](http://a)", Format::Link), "te|xt");
}

#[test]
fn line_formats_toggle() {
    use Format::{Bulleted, Checklist, Heading, Numbered};
    toggles("te|xt", Heading, "# te|xt");
    toggles("«a\nb»", Bulleted, "- «a\n- b»");
    toggles("«a\n\n  b\nc»", Numbered, "1. «a\n\n  1. b\n2. c»");
    toggles("  |x", Checklist, "  - [ ] |x");
    toggles("a\r\n|", Bulleted, "a\r\n- |");
    toggles("|", Checklist, "- [ ] |");
}

#[test]
fn line_formats_convert_between_kinds() {
    assert_eq!(
        after("«- a\n2. b\n- [x] c\n# d»", Format::Checklist),
        "- [ ] «a\n- [ ] b\n- [x] c\n- [ ] d»"
    );
    assert_eq!(after("«- [x] a\n- b»", Format::Numbered), "1. «a\n2. b»");
    assert_eq!(after("* a|", Format::Heading), "# a|");
    assert_eq!(after("  - a|", Format::Heading), "# a|");
    assert_eq!(after("«- a\nb»", Format::Bulleted), "«- a\n- b»");
    // A selection ending at the start of a line leaves that line alone.
    assert_eq!(after("«a\n»b", Format::Bulleted), "- «a\n»b");
}

fn entered(input: &str) -> String {
    let mut editor = editor(input);
    editor.enter().expect("fits");
    marked(&editor)
}

#[test]
fn enter_continues_and_ends_lists() {
    assert_eq!(entered("- a|"), "- a\r\n- |");
    assert_eq!(entered("x\n  * a| b"), "x\n  * a\n  * |b");
    assert_eq!(entered("9. a|\r\nz"), "9. a\r\n10. |\r\nz");
    assert_eq!(entered("- [x] done|"), "- [x] done\r\n- [ ] |");
    assert_eq!(entered("- a\n- |"), "- a\n|");
    assert_eq!(entered("  - [ ] |\nz"), "|\nz");
    assert_eq!(entered("- |a"), "- \r\n- |a");
    assert_eq!(entered("-| a"), "-\r\n| a");
    assert_eq!(entered("# T|"), "# T\r\n|");
    assert_eq!(entered("a«bc»d"), "a\r\n|d");
    assert_eq!(entered("a\r|\nb"), "a\r\n|\r\nb");
}

#[test]
fn insert_uses_the_line_ending_of_the_note() {
    let mut editor = editor("a\n«b»");
    editor.insert("1\r\n2\r3").expect("fits");
    assert_eq!(marked(&editor), "a\n1\n2\n3|");
}

#[test]
fn a_checkbox_changes_only_its_mark() {
    let body = "\r\n- [ ] a\n* [X] b\r\nc";
    let mut editor = Editor::new(body);
    assert!(editor.toggle_check(1));
    assert!(editor.toggle_check(2));
    assert_eq!(editor.text(), "\r\n- [x] a\n* [ ] b\r\nc");
    assert!(!editor.toggle_check(0) && !editor.toggle_check(3) && !editor.toggle_check(9));
    assert!(editor.undo() && editor.undo() && !editor.undo());
    assert_eq!(editor.text(), body);
}

/// Types `keys` one character at a time, as the text field reports them; `\u{8}` is backspace.
fn type_keys(editor: &mut Editor, keys: &str) {
    for key in keys.chars() {
        let mut text = editor.text().to_owned();
        let mut at = editor.selection().1;
        if key == '\u{8}' {
            at -= text[..at]
                .chars()
                .next_back()
                .expect("something")
                .len_utf8();
            text.remove(at);
        } else {
            text.insert(at, key);
            at += key.len_utf8();
        }
        editor.changed_by_ui(&text, at, at).expect("fits");
    }
}

fn undo_steps(editor: &mut Editor) -> Vec<String> {
    std::iter::from_fn(|| editor.undo().then(|| editor.text().to_owned())).collect()
}

#[test]
fn typing_is_undone_word_by_word() {
    let mut editor = Editor::new("");
    type_keys(&mut editor, "one two  three");
    assert_eq!(undo_steps(&mut editor), ["one two  ", "one ", ""]);
    assert!(editor.redo() && editor.redo() && editor.redo() && !editor.redo());
    assert_eq!(editor.text(), "one two  three");
}

#[test]
fn input_method_rewrites_stay_in_the_word() {
    let mut editor = Editor::new("");
    // EVKey retypes: "vie" then backspace and the letter with marks.
    type_keys(&mut editor, "vie\u{8}ệt");
    assert_eq!(undo_steps(&mut editor), [""]);
}

#[test]
fn pauses_caret_moves_line_breaks_and_deletions_start_steps() {
    let mut editor = Editor::new("");
    type_keys(&mut editor, "ab");
    editor.break_undo();
    type_keys(&mut editor, "cd");
    editor.select(0, 0);
    type_keys(&mut editor, "aa\n");
    editor.select(7, 7);
    type_keys(&mut editor, "\u{8}\u{8}");
    assert_eq!(
        undo_steps(&mut editor),
        ["aa\nabcd", "aaabcd", "abcd", "ab", ""]
    );
}

#[test]
fn a_repeated_letter_is_typed_at_the_caret() {
    let mut editor = Editor::new("aaaa");
    editor.select(1, 1);
    type_keys(&mut editor, "aa");
    assert_eq!(editor.selection(), (3, 3));
    assert_eq!(undo_steps(&mut editor), ["aaaa"]);
    assert_eq!(editor.selection(), (1, 1));
}

#[test]
fn other_actions_are_single_steps_and_clear_redo() {
    let mut editor = Editor::new("");
    type_keys(&mut editor, "ab");
    editor.insert("pasted text").expect("fits");
    type_keys(&mut editor, "c");
    assert!(editor.undo());
    assert_eq!(editor.text(), "abpasted text");
    assert!(editor.undo());
    type_keys(&mut editor, "d");
    assert!(!editor.redo());
    assert_eq!(undo_steps(&mut editor), ["ab", ""]);
    editor.reset("new");
    assert!(!editor.undo() && !editor.redo());
}

#[test]
fn history_holds_two_hundred_steps() {
    let mut editor = Editor::new("");
    for _ in 0..250 {
        editor.insert("x").expect("fits");
    }
    assert_eq!(undo_steps(&mut editor).len(), 200);
    assert_eq!(editor.text().len(), 50);
}

#[test]
fn history_of_a_large_note_is_bounded() {
    let mut editor = Editor::new("a".repeat(MAX_NOTE_BYTES - 100));
    for i in 0..50 {
        // Each step holds the whole note twice.
        editor.select(0, editor.text().len());
        let other = if i % 2 == 0 { "b" } else { "c" };
        let text = other.repeat(MAX_NOTE_BYTES - 100);
        editor.insert(&text).expect("fits");
    }
    let steps = undo_steps(&mut editor).len();
    assert!((1..=2).contains(&steps), "{steps}");
}

#[test]
fn the_size_limit_refuses_growth_only() {
    let full = "a".repeat(MAX_NOTE_BYTES);
    let mut editor = Editor::new(full.clone());
    assert_eq!(editor.insert("b"), Err(TooLarge));
    assert_eq!(editor.enter(), Err(TooLarge));
    assert_eq!(editor.apply(Format::Bold), Err(TooLarge));
    let longer = format!("{full}b");
    assert_eq!(editor.changed_by_ui(&longer, 0, 0), Err(TooLarge));
    assert_eq!(editor.text(), full);
    // A loaded note over the limit can still shrink.
    let mut editor = Editor::new(longer);
    assert_eq!(editor.changed_by_ui(&full, 0, 0), Ok(()));
}

#[test]
fn debug_shows_no_content() {
    assert!(!format!("{:?}", Editor::new("secret")).contains("secret"));
}

#[test]
fn random_actions_are_safe_and_undo_to_the_start() {
    const PIECES: [&str; 16] = [
        "a", " ", "*", "**", "_", "~~", "`", "[", "](", "\r\n", "\n", "- ", "1. ", "é", "e\u{301}",
        "👍",
    ];
    const FORMATS: [Format; 9] = [
        Format::Bold,
        Format::Italic,
        Format::Strikethrough,
        Format::Code,
        Format::Link,
        Format::Heading,
        Format::Bulleted,
        Format::Numbered,
        Format::Checklist,
    ];
    let mut seed = 0x1226_u64;
    let mut below = move |limit: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % limit as u64) as usize
    };
    for _ in 0..3_000 {
        let start: String = (0..below(12))
            .map(|_| PIECES[below(PIECES.len())])
            .collect();
        let mut editor = Editor::new(start.clone());
        for _ in 0..6 {
            let length = editor.text().len() + 1;
            editor.select(below(length), below(length));
            match below(5) {
                0 => editor.enter().expect("fits"),
                1 => editor.insert(PIECES[below(PIECES.len())]).expect("fits"),
                2 => {
                    editor.toggle_check(below(3));
                }
                _ => editor.apply(FORMATS[below(FORMATS.len())]).expect("fits"),
            }
            let (anchor, cursor) = editor.selection();
            let text = editor.text();
            assert!(text.is_char_boundary(anchor), "{start:?} {text:?}");
            assert!(text.is_char_boundary(cursor), "{start:?} {text:?}");
            for line in text.lines() {
                let _ = inline::styled(line);
            }
        }
        while editor.undo() {}
        assert_eq!(editor.text(), start);
    }
}

#[test]
fn formatting_many_lines_is_fast() {
    let mut editor = Editor::new("some **text** here\r\n".repeat(2_000));
    let started = std::time::Instant::now();
    editor.select(0, editor.text().len());
    editor.apply(Format::Bold).expect("fits");
    editor.apply(Format::Checklist).expect("fits");
    // One very long line with many spans.
    let mut editor = Editor::new("*a* b ".repeat(30_000));
    editor.select(0, editor.text().len());
    editor.apply(Format::Italic).expect("fits");
    editor.apply(Format::Bold).expect("fits");
    assert!(started.elapsed().as_secs() < 8, "{:?}", started.elapsed());
}
