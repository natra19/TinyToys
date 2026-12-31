use std::sync::atomic::AtomicBool;

use super::*;
use crate::{Format, Indent, Request, Style, run};

fn format(format: Format, text: &str, style: Style) -> Result<String, Error> {
    let request = Request {
        format,
        text,
        style,
        indent: Indent::Two,
    };
    run(&request, &AtomicBool::new(false)).map(|result| result.text)
}

fn beautify(text: &str) -> String {
    format(Format::Jsonc, text, Style::Beautify).expect("valid")
}

fn minify(text: &str) -> String {
    format(Format::Jsonc, text, Style::Minify).expect("valid")
}

fn syntax(text: &str) -> (usize, usize, String) {
    match format(Format::Json, text, Style::Beautify) {
        Err(Error::Syntax(e)) => (e.at.line, e.at.column, e.reason),
        other => panic!("expected a syntax error, got {other:?}"),
    }
}

/// AC-01.
#[test]
fn numbers_order_duplicates_and_escapes_are_copied() {
    let source =
        r#"{"b":1.50,"a":12345678901234567890123,"b":1E400,"s":"\u0041\/\n","z":[-0,{}, [ ]]}"#;
    let expected = concat!(
        "{\r\n",
        "  \"b\": 1.50,\r\n",
        "  \"a\": 12345678901234567890123,\r\n",
        "  \"b\": 1E400,\r\n",
        "  \"s\": \"\\u0041\\/\\n\",\r\n",
        "  \"z\": [\r\n    -0,\r\n    {},\r\n    []\r\n  ]\r\n}"
    );
    assert_eq!(beautify(source), expected);
    assert_eq!(minify(expected), source.replace(' ', ""));
}

/// AC-01.
#[test]
fn comments_stay_on_their_line_or_before_their_token() {
    let source = "// head\n{ // open\n\"a\": 1, // one\n/* before b */\n\"b\": [ /* none */ ],\n\"c\": 3 // last\n}\n// tail\n";
    let expected = "// head\n{ // open\n  \"a\": 1, // one\n  /* before b */\n  \"b\": [ /* none */\n  ],\n  \"c\": 3 // last\n}\n// tail\n";
    assert_eq!(beautify(source), expected);
    assert_eq!(beautify(expected), expected);
    let small = minify(source);
    assert_eq!(
        small,
        "// head\n{// open\n\"a\":1,// one\n/* before b */\"b\":[/* none */],\"c\":3// last\n}// tail\n"
    );
    assert_eq!(minify(&beautify(&small)), small);
}

#[test]
fn a_line_comment_never_swallows_the_comma_or_colon_after_it() {
    let source = "{\"a\" // k\n: 1 // v\n, \"b\": 2}";
    let out = beautify(source);
    assert!(parse(&out, &AtomicBool::new(false)).is_ok(), "{out}");
    assert!(parse(&minify(source), &AtomicBool::new(false)).is_ok());
}

#[test]
fn the_first_line_break_of_the_input_is_used() {
    assert_eq!(beautify("[1,\n2]"), "[\n  1,\n  2\n]");
    assert_eq!(beautify("[1]"), "[\r\n  1\r\n]");
}

#[test]
fn errors_point_at_line_and_character_column() {
    assert_eq!(
        syntax("{\"中😀\": 1,}"),
        (1, 9, "trailing comma".to_owned())
    );
    assert_eq!(syntax("[\n \"é😀\" x]").0, 2);
    assert_eq!(syntax("[\n \"é😀\" x]").1, 7);
    assert_eq!(syntax("{\"a\" 1}").2, "expected ':'");
    assert_eq!(syntax("// c\n1").2, "comments aren't allowed in JSON");
    assert_eq!(syntax("[1] 2").2, "unexpected text after the value");
}

#[test]
fn invalid_tokens_and_structures_are_refused() {
    let bad = [
        "",
        "{",
        "[1",
        "\"a",
        "/* a",
        "01",
        "1.",
        "1e",
        "-",
        "+1",
        ".5",
        "tru",
        "nulls",
        "\"\\x\"",
        "\"\\u12\"",
        "\"a\tb\"",
        "[,]",
        "{,}",
        "[1,,2]",
        "{\"a\":}",
        "{1:2}",
        "[}",
        "]",
        "'a'",
        "NaN",
        "/",
    ];
    for text in bad {
        for dialect in [Format::Json, Format::Jsonc] {
            let result = format(dialect, text, Style::Beautify);
            assert!(
                matches!(result, Err(Error::Syntax(_))),
                "{text:?}: {result:?}"
            );
        }
    }
}

#[test]
fn parse_keeps_members_in_order_with_duplicates_and_drops_comments() {
    let cancel = AtomicBool::new(false);
    let value = parse(
        "{\"b\":1.0,//c\n\"\\u0061\":\"\\ud83d\\ude00\\ud800\",\"b\":[null,true,],}",
        &cancel,
    )
    .expect("valid");
    let member = |key: &str, value| Member {
        key: key.to_owned(),
        value,
    };
    let expected = Value::Object(vec![
        member("b", Value::Number("1.0".into())),
        member("a", Value::String("😀\0ud800".to_owned())),
        member("b", Value::Array(vec![Value::Null, Value::Bool(true)])),
    ]);
    assert_eq!(value, expected);
}

#[test]
fn duplicate_keys_are_counted_after_unescaping_and_located() {
    let text = "{\"b\": 1,\n  \"\\u0062\": {\"b\": 2}, \"b\": 3}";
    let found = find_duplicates(text, Dialect::Json, &AtomicBool::new(false)).expect("valid");
    assert_eq!(found.count, 2);
    assert_eq!((found.listed[0].at.line, found.listed[0].at.column), (2, 3));
    assert_eq!(
        (found.listed[0].first.line, found.listed[0].first.column),
        (1, 2)
    );
}

#[test]
fn only_fifty_duplicates_are_listed() {
    let text = format!("{{{}\"a\":0}}", "\"a\":0,".repeat(60));
    let found = find_duplicates(&text, Dialect::Json, &AtomicBool::new(false)).expect("valid");
    assert_eq!(
        (found.count, found.listed.len()),
        (60, MAX_LISTED_DUPLICATES)
    );
}

/// AC-09.
#[test]
fn nesting_is_limited_without_a_stack_overflow() {
    let fine = format!("{}{}", "[".repeat(500), "]".repeat(500));
    assert!(format(Format::Json, &fine, Style::Beautify).is_ok());
    for depth in [501, 10_000, 1_000_000] {
        let text = "[".repeat(depth);
        assert_eq!(
            format(Format::Json, &text, Style::Beautify),
            Err(Error::TooDeep(500))
        );
        assert_eq!(
            parse(&text, &AtomicBool::new(false)),
            Err(Error::TooDeep(500))
        );
    }
}

/// AC-09.
#[test]
fn input_and_output_limits_are_reported() {
    let big = " ".repeat(crate::MAX_INPUT + 1);
    assert_eq!(
        format(Format::Json, &big, Style::Minify),
        Err(Error::InputTooLarge)
    );
    // Many short items, deeply indented.
    let deep = format!(
        "{}{}1{}",
        "[".repeat(499),
        "1,".repeat(100_000),
        "]".repeat(499)
    );
    assert_eq!(
        format(Format::Json, &deep, Style::Beautify),
        Err(Error::OutputTooLarge)
    );
}

#[test]
fn a_set_flag_cancels() {
    let text = format!("[{}1]", "1,".repeat(10_000));
    assert_eq!(parse(&text, &AtomicBool::new(true)), Err(Error::Cancelled));
}
