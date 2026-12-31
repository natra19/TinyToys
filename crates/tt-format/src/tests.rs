use std::sync::atomic::AtomicBool;

use super::tree::Tree;
use super::*;

const FORMATS: [Format; 6] = [
    Format::Json,
    Format::Jsonc,
    Format::Xml,
    Format::Yaml,
    Format::Toml,
    Format::Sql,
];

fn everything(text: &str) {
    let cancel = AtomicBool::new(false);
    for format in FORMATS {
        for style in [Style::Beautify, Style::Minify] {
            let request = Request {
                format,
                text,
                style,
                indent: Indent::Two,
            };
            let result = run(&request, &cancel);
            assert_ne!(result.err(), Some(Error::Crashed), "{format:?} {text:?}");
        }
        let _ = Tree::build(format, text, &cancel);
    }
    let _ = detect(None, text);
}

/// AC-09: random text made of the pieces parsers care about.
#[test]
fn random_input_never_panics() {
    let pieces = [
        "{",
        "}",
        "[",
        "]",
        "(",
        ")",
        "<",
        ">",
        "/",
        "\\",
        "\"",
        "'",
        ":",
        ",",
        "=",
        ".",
        "-",
        "+",
        "#",
        "&",
        "*",
        "!",
        "?",
        "|",
        "%",
        "@",
        "`",
        "$",
        ";",
        " ",
        "  ",
        "\n",
        "\r\n",
        "\t",
        "a",
        "1",
        "e",
        "中",
        "😀",
        "\u{feff}",
        "/*",
        "*/",
        "//",
        "--",
        "<!DOCTYPE",
        "<![CDATA[",
        "]]>",
        "<!--",
        "-->",
        "<a>",
        "</a>",
        "\"\"\"",
        "'''",
        "---\n",
        "- ",
        "\\u",
        "select ",
        "true",
        "null",
    ];
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        usize::try_from(seed % 1_000_000).unwrap_or(0)
    };
    for _ in 0..1000 {
        let length = next() % 24;
        let text: String = (0..length).map(|_| pieces[next() % pieces.len()]).collect();
        everything(&text);
    }
}

#[test]
fn unsupported_styles_and_notes_have_their_messages() {
    let cancel = AtomicBool::new(false);
    let request = |format, style| Request {
        format,
        text: "a = 1",
        style,
        indent: Indent::Two,
    };
    let minified = run(&request(Format::Toml, Style::Minify), &cancel);
    assert_eq!(minified, Err(Error::NoMinify));
    let sql = run(&request(Format::Sql, Style::Beautify), &cancel).expect("formats");
    assert_eq!(
        sql.note.map(|n| n.message()).as_deref(),
        Some("SQL is not checked.")
    );
    let cancelled = run(
        &request(Format::Toml, Style::Beautify),
        &AtomicBool::new(true),
    );
    assert_eq!(cancelled, Err(Error::Cancelled));
}

/// A second mark was skipped by the XML parser but not counted, which shifted every range.
#[test]
fn any_number_of_byte_order_marks_is_stripped() {
    let cancel = AtomicBool::new(false);
    for marks in 1..4 {
        let text = format!("{}<r><aa>x</aa><bb/></r>", "\u{feff}".repeat(marks));
        let request = Request {
            format: Format::Xml,
            text: &text,
            style: Style::Beautify,
            indent: Indent::Two,
        };
        let out = run(&request, &cancel).expect("formats").text;
        assert_eq!(out, "<r>\r\n  <aa>x</aa>\r\n  <bb/>\r\n</r>", "{marks}");
        assert_eq!(detect(None, &text), Some(Format::Xml));
        let tree = tree::Tree::build(Format::Xml, &text, &cancel).expect("tree");
        assert_eq!(tree.node_count(), 3);
        let json = format!("{}[1]", "\u{feff}".repeat(marks));
        assert_eq!(detect(None, &json), Some(Format::Json));
    }
}

/// An unpaired surrogate escape and the text that looks like it are different strings.
#[test]
fn an_unpaired_surrogate_is_not_its_escaped_look_alike() {
    let text = r#"{"\ud800":1,"\\ud800":2,"\uD800":3,"\u0000":4,"\u0000ud800":5}"#;
    let request = Request {
        format: Format::Json,
        text,
        style: Style::Minify,
        indent: Indent::Two,
    };
    let done = run(&request, &AtomicBool::new(false)).expect("valid");
    assert_eq!(done.text, text);
    let Some(Note::Duplicates(found)) = done.note else {
        panic!("one duplicate");
    };
    assert_eq!(found.count, 1);
    assert_eq!(found.listed[0].key, r"\uD800");
}

/// AC-09.
#[test]
fn toml_and_yaml_have_their_own_size_limits() {
    let cancel = AtomicBool::new(false);
    for (format, limit, error) in [
        (Format::Toml, MAX_TOML, Error::TomlTooLarge),
        (Format::Yaml, MAX_YAML, Error::YamlTooLarge),
    ] {
        let text = "#".repeat(limit + 1);
        let request = Request {
            format,
            text: &text,
            style: Style::Beautify,
            indent: Indent::Two,
        };
        assert_eq!(run(&request, &cancel), Err(error));
    }
    let toml = format!("a = 1\n{}", "# c\n".repeat(MAX_TOML / 4));
    assert_eq!(detect(None, &toml), None);
    let yaml = format!("a: 1\n{}", "b: 1\n".repeat(MAX_YAML / 5));
    assert_eq!(detect(None, &yaml), None);
    assert_eq!(
        detect_cancellable(None, "a: 1\n", &AtomicBool::new(true)),
        None
    );
}

/// Over the depth limit YAML is still YAML, so that the limit's message is shown.
#[test]
fn deep_yaml_is_detected() {
    let deep = format!("a: {}1{}", "[".repeat(150), "]".repeat(150));
    assert_eq!(detect(None, &deep), Some(Format::Yaml));
}

/// Every item of a deep flow sequence gets its own line.
#[test]
fn a_deep_yaml_flow_sequence_is_refused_before_formatting() {
    let text = format!(
        "{}{}{}",
        "[".repeat(99),
        "a,".repeat(500_000),
        "]".repeat(99)
    );
    let request = Request {
        format: Format::Yaml,
        text: &text,
        style: Style::Beautify,
        indent: Indent::Two,
    };
    let start = std::time::Instant::now();
    assert_eq!(
        run(&request, &AtomicBool::new(false)),
        Err(Error::OutputTooLarge)
    );
    // Formatting it takes far longer than this.
    assert!(start.elapsed().as_secs() < 30);
}

/// A lone CR is an ordinary character, so output never breaks lines with it.
#[test]
fn a_lone_return_is_not_a_line_break() {
    let out = ok(Format::Json, "{\"a\":1,\r\"b\":2}", Style::Beautify);
    assert!(out.contains("\r\n  \"b\""), "{out:?}");
    assert_eq!(out.matches('\r').count(), out.matches("\r\n").count());
}

fn ok(format: Format, text: &str, style: Style) -> String {
    let request = Request {
        format,
        text,
        style,
        indent: Indent::Two,
    };
    run(&request, &AtomicBool::new(false))
        .expect("formats")
        .text
}
