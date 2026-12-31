use super::*;
use crate::convert::MAX_TEXT_BYTES;

fn compact(text: &str) -> String {
    let json = to_json(text).expect("converts");
    let value: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
    value.to_string()
}

#[test]
fn valid_json_is_kept_byte_for_byte() {
    for text in [
        "  {\"b\":1,\r\n \"a\": 007e0}  "
            .replace("007e0", "7e0")
            .as_str(),
        "123456789012345678901234567890",
        "\"x\"",
        "\u{FEFF}[1]",
    ] {
        assert_eq!(to_json(text).as_deref(), Ok(text));
    }
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert_eq!(to_json(&deep), Ok(deep.clone()));
}

#[test]
fn csv_with_each_delimiter_and_quoted_cells() {
    let expected = r#"[["a","b"],["007","x"]]"#;
    for text in [
        "a,b\n007,x",
        "a;b\r\n007;x\r\n",
        "a\tb\r007\tx",
        "sep=|\r\na|b\r\n007|x",
        "SEP=,\na,b\n007,x",
    ] {
        assert_eq!(compact(text), expected, "{text:?}");
    }
    assert_eq!(
        compact("name,note\n\"Lê, An\",\"said \"\"hi\"\"\nthen left\""),
        r#"[["name","note"],["Lê, An","said \"hi\"\nthen left"]]"#
    );
    assert_eq!(compact("a\t\nb\t"), r#"[["a",""],["b",""]]"#);
}

#[test]
fn text_that_is_not_a_table_becomes_lines() {
    for (text, expected) in [
        ("one\r\ntwo\r\n\r\nthree\r\n", r#"["one","two","","three"]"#),
        ("a,b", r#"["a,b"]"#),
        ("a,b\nc,d,e", r#"["a,b","c,d,e"]"#),
        ("\"a,b\nc,d", r#"["\"a,b","c,d"]"#),
        ("\"a\"x,b\nc,d", r#"["\"a\"x,b","c,d"]"#),
        ("{broken", r#"["{broken"]"#),
    ] {
        assert_eq!(compact(text), expected, "{text:?}");
    }
}

#[test]
fn dtds_and_entities_are_never_expanded() {
    let bomb = "<!DOCTYPE a [<!ENTITY x \"xxxxxxxxxx\"><!ENTITY y \"&x;&x;&x;\">]><a>&y;</a>";
    assert_eq!(compact(bomb), serde_json::json!([bomb]).to_string());
    let external = "<!DOCTYPE a [<!ENTITY x SYSTEM \"file:///c:/x\">]><a>&x;</a>";
    assert_eq!(compact(external), serde_json::json!([external]).to_string());
}

#[test]
fn xml_depth_is_limited() {
    let nested = |n: usize| format!("{}{}", "<a>".repeat(n), "</a>".repeat(n));
    assert!(to_json(&nested(100)).is_ok());
    assert_eq!(to_json(&nested(101)), Err(ConvertError::TooComplex));
    assert_eq!(to_json(&nested(200_000)), Err(ConvertError::TooComplex));
}

#[test]
fn large_input_converts() {
    let csv = "a,b,c\n".repeat(200_000);
    assert!(to_json(&csv).is_ok());
    let xml = format!("<r>{}</r>", "<i k=\"1\">v</i>".repeat(100_000));
    assert!(to_json(&xml).is_ok());
}

#[test]
fn elements_with_a_huge_number_of_attributes_are_refused() {
    let attributes: String = (0..100_000).map(|i| format!(" a{i}=\"\"")).collect();
    assert_eq!(
        to_json(&format!("<r{attributes}/>")),
        Err(ConvertError::TooComplex)
    );
    let text = format!("<r q=\">\">{}</r>", "=".repeat(5000));
    assert!(compact(&text).starts_with(r#"{"r":"#));
}

/// Each case multiplies its own size in the output.
#[test]
fn output_is_capped() {
    let deep = |inner: String| format!("{}{inner}{}", "<a>".repeat(98), "</a>".repeat(98));
    for text in [
        deep("<b/>".repeat(200_000)),
        "\n".repeat(MAX_TEXT_BYTES),
        "a,".repeat(MAX_TEXT_BYTES / 2 - 2) + "a\n",
        ",\n".repeat(MAX_TEXT_BYTES / 2),
        "x".to_owned() + &"\n".repeat(3_000_000),
        "x".repeat(MAX_TEXT_BYTES + 1),
    ] {
        let start = std::time::Instant::now();
        assert_eq!(to_json(&text), Err(ConvertError::TooLarge));
        assert!(start.elapsed().as_secs() < 30);
    }
}

#[test]
fn namespace_prefixes_are_taken_from_the_source_and_limited() {
    let long = "p".repeat(100_000);
    let text = format!(
        "<r xmlns:{long}=\"u\" xmlns:a=\"u\">{}</r>",
        "<a:x a:k=\"1\"/>".repeat(10_000)
    );
    let json = to_json(&text).expect("converts");
    assert!(json.len() < 1_000_000 && json.contains("\"a:x\"") && json.contains("\"@a:k\""));

    let many: String = (0..101).map(|i| format!(" xmlns:p{i}=\"u{i}\"")).collect();
    assert_eq!(
        to_json(&format!("<r{many}/>")),
        Err(ConvertError::TooComplex)
    );
    let uri = format!("<r xmlns:p = \"{}\"/>", "u".repeat(3000));
    assert_eq!(to_json(&uri), Err(ConvertError::TooComplex));
}
