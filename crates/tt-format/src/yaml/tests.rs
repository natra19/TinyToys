use std::sync::atomic::AtomicBool;

use super::*;

fn formatted(text: &str) -> Result<String, Error> {
    format(text, Indent::Two, &AtomicBool::new(false))
}

/// AC-02.
#[test]
fn layout_changes_and_comments_anchors_quotes_and_blocks_stay() {
    let source = "# head\nbase: &b\n  a:   1   # one\n  s: 'it''s'\n  d: \"x\\ty\"\n  lit: |+\n    keep   trailing  \n      indented\n\nmerge:\n  <<: *b\nlist: [a,   'b', {c: d}]\n---\nsecond: ~\n# tail\n";
    let out = formatted(source).expect("formats");
    assert_ne!(out, source);
    for kept in [
        "# head",
        "# one",
        "&b",
        "*b",
        "'it''s'",
        "\"x\\ty\"",
        "keep   trailing  \n",
        "'b'",
        "---",
        "# tail",
    ] {
        assert!(out.contains(kept), "{kept:?} missing in {out:?}");
    }
    assert!(out.contains("a: 1 # one"), "{out}");
    assert_eq!(formatted(&out).expect("again"), out);
}

#[test]
fn crlf_input_stays_crlf_and_four_spaces_indent() {
    let out = format(
        "a:\r\n - b:    1\r\n",
        Indent::Four,
        &AtomicBool::new(false),
    )
    .expect("formats");
    assert_eq!(out.matches('\n').count(), out.matches("\r\n").count());
}

#[test]
fn duplicate_keys_and_syntax_errors_have_a_character_column() {
    match formatted("中: 1\n中: 2\n") {
        Err(Error::Syntax(e)) => assert_eq!((e.at.line, e.at.column), (2, 1), "{e}"),
        other => panic!("{other:?}"),
    }
    match formatted("a: \"中😀\" x\n") {
        Err(Error::Syntax(e)) => assert_eq!((e.at.line, e.at.column), (1, 9), "{e}"),
        other => panic!("{other:?}"),
    }
}

/// AC-09.
#[test]
fn hostile_documents_give_an_error() {
    for text in [
        "[".repeat(10_000),
        "- ".repeat(10_000),
        "{a: ".repeat(10_000),
        (0..1_000)
            .map(|i| format!("{}a:\n", " ".repeat(i)))
            .collect(),
    ] {
        assert_eq!(formatted(&text), Err(Error::TooDeep(100)));
    }
    let mut bomb = "a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n".to_owned();
    for level in 1..10 {
        let inner = vec![format!("*a{}", level - 1); 10].join(", ");
        bomb += &format!("a{level}: &a{level} [{inner}]\n");
    }
    assert!(matches!(formatted(&bomb), Err(Error::Syntax(_))));
    for text in ["a: [", "a: \"x", "a: 'x", "a: *nope\n", "%YAML\n---\n:\n:"] {
        assert!(formatted(text).is_err(), "{text:?}");
    }
}

/// Through `run`, which gives the parsers the stack they need.
#[test]
fn nesting_up_to_the_limit_never_crashes_the_process() {
    let text: String = (0..99).map(|i| format!("{}a:\n", " ".repeat(i))).collect();
    let request = crate::Request {
        format: crate::Format::Yaml,
        text: &text,
        style: crate::Style::Beautify,
        indent: Indent::Two,
    };
    // `yaml_parser` overflows a shift above column 63 when overflow checks are on.
    let result = crate::run(&request, &AtomicBool::new(false));
    assert!(
        matches!(result, Ok(_) | Err(Error::Crashed | Error::WouldChange)),
        "{result:?}"
    );
}
