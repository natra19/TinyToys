use super::*;

fn found(text: &str) -> Option<Format> {
    detect(None, text)
}

/// AC-04.
#[test]
fn the_extension_comes_first() {
    for (extension, format) in [
        ("JSON", Format::Json),
        ("jsonc", Format::Jsonc),
        ("svg", Format::Xml),
        ("xaml", Format::Xml),
        ("csproj", Format::Xml),
        ("config", Format::Xml),
        ("yml", Format::Yaml),
        ("toml", Format::Toml),
        ("sql", Format::Sql),
    ] {
        assert_eq!(detect(Some(extension), "<x/>"), Some(format), "{extension}");
    }
    assert_eq!(detect(Some("txt"), "<x/>"), Some(Format::Xml));
    assert_eq!(detect(Some("json"), "{} // c"), Some(Format::Jsonc));
}

/// AC-04.
#[test]
fn content_is_tried_in_the_order_of_the_spec() {
    let cases = [
        ("  <a>", Some(Format::Xml)),
        ("{\"a\": 1}", Some(Format::Json)),
        ("42", Some(Format::Json)),
        ("{\"a\": 1 // c\n}", Some(Format::Jsonc)),
        ("{\"a\": 1,}", Some(Format::Json)),
        ("[a]\nb = 1", Some(Format::Toml)),
        ("a = 1", Some(Format::Toml)),
        ("SELECT * from t", Some(Format::Sql)),
        ("with x as (select 1) select 1", Some(Format::Sql)),
        ("select: 1", Some(Format::Yaml)),
        ("{a: 1}", Some(Format::Json)),
        ("[1, 2", Some(Format::Json)),
        ("a: 1", Some(Format::Yaml)),
        ("- a\n- b", Some(Format::Yaml)),
        ("# c\n---\nk: v", Some(Format::Yaml)),
        ("just words", None),
        ("", None),
        ("  \n", None),
    ];
    for (text, format) in cases {
        assert_eq!(found(text), format, "{text:?}");
    }
}

#[test]
fn deep_input_is_classified_without_a_stack_overflow() {
    for unit in ["[", "{\"a\":", "a = [", "- ", "k: {"] {
        let _ = found(&unit.repeat(10_000));
    }
}
