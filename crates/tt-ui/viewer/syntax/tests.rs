use std::sync::atomic::AtomicBool;

use super::*;

fn build(text: &str, language: Language) -> Syntax {
    Syntax::build(text, language, &AtomicBool::new(false)).expect("not cancelled")
}

/// The class of each byte of `range`.
fn classes(syntax: &Syntax, text: &str, range: Range<usize>) -> Vec<Class> {
    let mut out = Vec::new();
    for (span, class) in syntax.spans(text, range.clone()) {
        assert_eq!(span.start, range.start + out.len(), "spans are contiguous");
        out.extend(span.map(|_| class));
    }
    assert_eq!(out.len(), range.len());
    out
}

fn class_of(text: &str, language: Language, needle: &str) -> Class {
    let syntax = build(text, language);
    let at = text.find(needle).expect("needle");
    classes(&syntax, text, 0..text.len())[at]
}

#[test]
fn json_keys_values_and_comments() {
    let text =
        "{\"name\" : \"Ada\", \"n\": -1.5e3, \"ok\": true, // note\n /* a\n b */ \"q\\\"\": null}";
    let class = |needle| class_of(text, Language::Json, needle);
    assert_eq!(class("name"), Class::Key);
    assert_eq!(class("Ada"), Class::Str);
    assert_eq!(class("-1.5e3"), Class::Number);
    assert_eq!(class("true"), Class::Literal);
    assert_eq!(class("note"), Class::Comment);
    assert_eq!(class(" b */"), Class::Comment);
    assert_eq!(class("q\\"), Class::Key);
    assert_eq!(class("null"), Class::Literal);
    assert_eq!(class("{"), Class::Punct);
}

#[test]
fn xml_names_values_cdata_and_comments() {
    let text = "<?xml version=\"1.0\"?><!DOCTYPE a [<!ENTITY x \"y\">]><a id='7'><!-- <b> --><![CDATA[<c>]]>text</a>";
    let class = |needle| class_of(text, Language::Xml, needle);
    assert_eq!(class("xml"), Class::Comment);
    assert_eq!(class("ENTITY"), Class::Comment);
    assert_eq!(class("a id"), Class::Key);
    assert_eq!(class("id="), Class::Number);
    assert_eq!(class("7"), Class::Str);
    assert_eq!(class("<b>"), Class::Comment);
    assert_eq!(class("<c>"), Class::Plain);
    assert_eq!(class("]]>"), Class::Punct);
    assert_eq!(class("text"), Class::Plain);
    assert_eq!(class("</a"), Class::Punct);
}

/// Colouring a part from the nearest mark gives what colouring everything gives.
#[test]
fn any_part_of_a_large_text_is_coloured_like_the_whole() {
    let json = format!(
        "[/* {} */\n\"{}\", {{\"k\": \"{}\"}}, // {}\n{} 1]",
        "comment * / ".repeat(1500),
        "esc\\\\\\\" ".repeat(1500),
        "漢".repeat(3000),
        "line ".repeat(2000),
        "{\"a\":1,\"b\":true},".repeat(800),
    );
    let xml = format!(
        "<r><!-- {} --><![CDATA[{}]]><e a=\"{}\">{}</e></r>",
        "-- > ".repeat(2000),
        "]] > ".repeat(2000),
        "v ".repeat(4000),
        "<i k='1'/>".repeat(1200),
    );
    for (text, language) in [(json, Language::Json), (xml, Language::Xml)] {
        let syntax = build(&text, language);
        assert!(syntax.marks.len() > 4, "{language:?}");
        let whole = Syntax {
            lexer: syntax.lexer,
            marks: vec![(0, State::Start)],
        };
        let all = classes(&whole, &text, 0..text.len());
        for start in (0..text.len()).step_by(977) {
            let end = (start + 120).min(text.len());
            let part = classes(&syntax, &text, start..end);
            assert_eq!(part, all[start..end], "{language:?} at {start}");
        }
    }
}

#[test]
fn building_stops_when_cancelled() {
    let text = "1,".repeat(10_000);
    assert!(Syntax::build(&text, Language::Json, &AtomicBool::new(true)).is_none());
}
