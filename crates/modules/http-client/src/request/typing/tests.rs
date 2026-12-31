use super::*;

/// `|` is the caret; two of them are the anchor and the caret.
fn split(marked: &str) -> (String, usize, usize) {
    let anchor = marked.find('|').expect("a caret");
    let rest = marked.replacen('|', "", 1);
    match rest.find('|') {
        Some(caret) => (rest.replacen('|', "", 1), anchor, caret),
        None => (rest, anchor, anchor),
    }
}

fn run(marked: &str, key: Key, language: Language) -> Option<String> {
    let (text, anchor, caret) = split(marked);
    let change = typing(&text, anchor, caret, key, language)?;
    let mut out = change.applied(&text);
    let (low, high) = (
        change.anchor.min(change.caret),
        change.anchor.max(change.caret),
    );
    if high > low {
        out.insert(high, '|');
    }
    out.insert(low, '|');
    Some(out)
}

fn json(marked: &str, key: Key) -> Option<String> {
    run(marked, key, Language::Json)
}

fn xml(marked: &str, c: char) -> Option<String> {
    run(marked, Key::Char(c), Language::Xml)
}

#[test]
fn enter_keeps_the_indent_and_opens_a_line_between_brackets() {
    assert_eq!(
        json("  \"a\": 1,|", Key::Return).unwrap(),
        "  \"a\": 1,\n  |"
    );
    assert_eq!(json("{|}", Key::Return).unwrap(), "{\n  |\n}");
    assert_eq!(json("  [|]", Key::Return).unwrap(), "  [\n    |\n  ]");
    assert_eq!(json("{|", Key::Return).unwrap(), "{\n  |");
    assert_eq!(json("é|x|", Key::Return).unwrap(), "é\n|");
    let enter = |m| run(m, Key::Return, Language::Xml).unwrap();
    assert_eq!(enter("<a>|</a>"), "<a>\n  |\n</a>");
    assert_eq!(enter("<a>|"), "<a>\n  |");
    assert_eq!(enter("<a/>|"), "<a/>\n|");
    assert_eq!(enter("</a>|"), "</a>\n|");
}

#[test]
fn tab_moves_the_selected_lines_and_shift_tab_back() {
    assert_eq!(json("a|b", Key::Tab).unwrap(), "a  |b");
    assert_eq!(json("a|b\ncd|\ne", Key::Tab).unwrap(), "  a|b\n  cd|\ne");
    assert_eq!(json("|a\n|b", Key::Tab).unwrap(), "|  a\n|b");
    assert_eq!(json("  a|b\n    c|", Key::Backtab).unwrap(), "a|b\n  c|");
    assert_eq!(json("    x|", Key::Backtab).unwrap(), "  x|");
    assert_eq!(json(" |x", Key::Backtab).unwrap(), "|x");
    assert_eq!(json("x|", Key::Backtab).unwrap(), "x|");
}

#[test]
fn brackets_and_quotes_close_themselves_in_json() {
    let typed = |m, c| json(m, Key::Char(c));
    assert_eq!(typed("|", '{').unwrap(), "{|}");
    assert_eq!(typed("{|}", '{').unwrap(), "{{|}}");
    assert_eq!(typed("[1, |]", '[').unwrap(), "[1, [|]]");
    assert_eq!(typed("{\"a\": |}", '"').unwrap(), "{\"a\": \"|\"}");
    assert_eq!(typed("|word", '{'), None);
    assert_eq!(typed("ab|", '"'), None);
    assert_eq!(typed("\"a |", '{'), None);
    assert_eq!(typed("\"{|", '{'), None);
    assert_eq!(typed("\"a|\"", '"').unwrap(), "\"a\"|");
    assert_eq!(typed("\"a\\|\"", '"').unwrap(), "\"a\\\"|");
    assert_eq!(typed("{{a|}}", '}').unwrap(), "{{a}|}");
    assert_eq!(typed("{{a}|}", '}').unwrap(), "{{a}}|");
    // an opener is still waiting for its closer
    assert_eq!(typed("{{|}", '}'), None);
    assert_eq!(typed("x |y| z", '"').unwrap(), "x \"|y|\" z");
    assert_eq!(typed("|ab|", '[').unwrap(), "[|ab|]");
    assert_eq!(run("|", Key::Char('{'), Language::Text), None);
}

#[test]
fn backspace_removes_an_empty_pair() {
    assert_eq!(json("{|}", Key::Backspace).unwrap(), "|");
    assert_eq!(json("a: \"|\"", Key::Backspace).unwrap(), "a: |");
    assert_eq!(json("{x|}", Key::Backspace), None);
    assert_eq!(json("|", Key::Backspace), None);
    assert_eq!(json("\"a\"|\"b\"", Key::Backspace), None);
    assert_eq!(run("{|}", Key::Backspace, Language::Text), None);
}

#[test]
fn xml_tags_are_closed_and_completed() {
    assert_eq!(xml("<a|", '>').unwrap(), "<a>|</a>");
    assert_eq!(
        xml("<ns:a x=\"1\"|", '>').unwrap(),
        "<ns:a x=\"1\">|</ns:a>"
    );
    for open in [
        "<a/|",
        "<!-- <a|",
        "<![CDATA[<a|",
        "<?xml v|",
        "</a|",
        "a |",
        "<a x=\"|\"",
    ] {
        assert_eq!(xml(open, '>'), None, "{open}");
    }
    assert_eq!(xml("<a><b></b><|", '/').unwrap(), "<a><b></b></a>|");
    assert_eq!(
        xml("<a><b c='>'><br/><|", '/').unwrap(),
        "<a><b c='>'><br/></b>|"
    );
    assert_eq!(
        xml("<a><!-- <b> --><|", '/').unwrap(),
        "<a><!-- <b> --></a>|"
    );
    assert_eq!(xml("<|", '/'), None);
}
