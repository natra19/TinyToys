use std::sync::atomic::AtomicBool;

use super::*;
use crate::{Format, Indent, Note, Request, Style, run};

fn request(text: &str, style: Style) -> Result<(String, Option<Note>), Error> {
    let request = Request {
        format: Format::Xml,
        text,
        style,
        indent: Indent::Two,
    };
    run(&request, &AtomicBool::new(false)).map(|r| (r.text, r.note))
}

fn beautify(text: &str) -> String {
    request(text, Style::Beautify).expect("valid").0
}

fn minify(text: &str) -> String {
    request(text, Style::Minify).expect("valid").0
}

/// AC-02.
#[test]
fn element_only_content_is_indented_and_the_rest_is_copied() {
    let source = "<?xml version=\"1.0\"?>\n<a  z='2' y=\"1\"><!-- c --><?pi x?><b/><m>one <i>two</i> three &amp; &#65;</m><c><![CDATA[<raw>]]></c><d>  </d><e xml:space=\"preserve\"> <f/> </e></a>\n";
    let expected = "<?xml version=\"1.0\"?>\n<a  z='2' y=\"1\">\n  <!-- c -->\n  <?pi x?>\n  <b/>\n  <m>one <i>two</i> three &amp; &#65;</m>\n  <c><![CDATA[<raw>]]></c>\n  <d>  </d>\n  <e xml:space=\"preserve\"> <f/> </e>\n</a>\n";
    assert_eq!(beautify(source), expected);
    assert_eq!(beautify(expected), expected);
    assert_eq!(minify(expected), source.replace('\n', ""));
}

/// AC-02.
#[test]
fn a_doctype_and_custom_entities_are_copied_with_a_warning() {
    let source = "<!DOCTYPE a [\n <!ENTITY e \"boom\">\n]><a><b k=\"&e;\">&e;</b></a>";
    let (text, note) = request(source, Style::Beautify).expect("formats");
    assert_eq!(note, Some(Note::Doctype));
    assert_eq!(
        text,
        "<!DOCTYPE a [\n <!ENTITY e \"boom\">\n]>\n<a>\n  <b k=\"&e;\">&e;</b>\n</a>"
    );
}

/// AC-09.
#[test]
fn billion_laughs_and_external_entities_are_never_expanded() {
    let mut bomb = "<!DOCTYPE a [<!ENTITY l0 \"ha\">".to_owned();
    for level in 1..10 {
        let inner = format!("&l{};", level - 1).repeat(10);
        bomb += &format!("<!ENTITY l{level} \"{inner}\">");
    }
    bomb += "]><a>&l9;</a>";
    assert!(minify(&bomb).len() <= bomb.len());
    let external = "<!DOCTYPE a [<!ENTITY x SYSTEM \"http://192.0.2.1/x\">]><a>&x;</a>";
    assert!(beautify(external).ends_with("<a>&x;</a>"));
}

#[test]
fn errors_point_at_line_and_character_column() {
    for (text, line, column) in [
        ("<a>\n中😀<b></c></a>", 2, 6),
        ("\n\n  <a>中<x:y/></a>", 3, 8),
        ("<a k=\"中\" k=\"2\"/>", 1, 10),
    ] {
        match request(text, Style::Beautify) {
            Err(Error::Syntax(e)) => assert_eq!((e.at.line, e.at.column), (line, column), "{e}"),
            other => panic!("{text:?}: {other:?}"),
        }
    }
}

#[test]
fn malformed_documents_are_refused() {
    let bad = [
        "",
        "  ",
        "<",
        "<a",
        "<a>",
        "</a>",
        "<a></b>",
        "<a/><b/>",
        "<a/>x",
        "x<a/>",
        "<a><!-- </a>",
        "<a><![CDATA[</a>",
        "<a k=></a>",
        "<a k='1></a>",
        "<a>&nope;</a>",
        "<?xml",
        "<!DOCTYPE a [",
        "<a>]]>",
    ];
    for text in bad {
        let result = request(text, Style::Beautify);
        assert!(result.is_err() || text == "<a>]]>", "{text:?}: {result:?}");
    }
}

/// AC-09.
#[test]
fn depth_attributes_and_namespaces_are_limited() {
    let nested = |n| format!("{}{}", "<a>".repeat(n), "</a>".repeat(n));
    assert!(request(&nested(100), Style::Beautify).is_ok());
    for depth in [101, 10_000] {
        assert_eq!(
            request(&nested(depth), Style::Beautify),
            Err(Error::TooDeep(100))
        );
    }
    assert_eq!(
        request(&"<a>".repeat(100_000), Style::Minify),
        Err(Error::TooDeep(100))
    );
    let attributes: String = (0..200_000).map(|i| format!(" a{i}='1'")).collect();
    let many = format!("<a{attributes}/>");
    assert_eq!(request(&many, Style::Beautify), Err(Error::TooComplexXml));
    let spaces: String = (0..101).map(|i| format!("<b xmlns:n{i}='u'/>")).collect();
    let many = format!("<a>{spaces}</a>");
    assert_eq!(request(&many, Style::Beautify), Err(Error::TooComplexXml));
}
