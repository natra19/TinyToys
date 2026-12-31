use unicode_normalization::UnicodeNormalization;

use super::*;

fn input<'a>(text: Option<&'a str>, html: Option<&'a [u8]>) -> Input<'a> {
    Input {
        text,
        html,
        ..Input::default()
    }
}

#[test]
fn formats_follow_the_content_in_popup_order() {
    use Format::*;
    let html = build_cf_html("<b>a</b>");
    assert_eq!(
        available_formats(&input(Some("a"), None)),
        [PlainText, Json, TextFile]
    );
    assert_eq!(
        available_formats(&input(Some("a\nb"), Some(&html))),
        [PlainText, Markdown, Json, NoLineBreaks, TextFile, HtmlFile]
    );
    assert_eq!(
        available_formats(&input(None, Some(&html))),
        [PlainText, Markdown, HtmlFile]
    );
    let image = Input {
        has_image: true,
        ..Input::default()
    };
    assert_eq!(available_formats(&image), [PngFile]);
}

#[test]
fn files_only_or_empty_content_offers_nothing() {
    assert!(available_formats(&Input::default()).is_empty());
    assert!(available_formats(&input(Some(""), Some(b""))).is_empty());
    assert_eq!(
        convert(Format::Json, &Input::default()),
        Err(ConvertError::NotAvailable)
    );
}

#[test]
fn private_content_offers_no_file_formats() {
    let html = build_cf_html("<b>a</b>");
    let private = Input {
        text: Some("a\nb"),
        html: Some(&html),
        has_image: true,
        private: true,
    };
    use Format::*;
    assert_eq!(
        available_formats(&private),
        [PlainText, Markdown, Json, NoLineBreaks]
    );
    assert_eq!(convert(TextFile, &private), Err(ConvertError::NotAvailable));
}

#[test]
fn text_over_the_limit_is_refused() {
    let big = "a".repeat(MAX_TEXT_BYTES + 1);
    let oversized = input(Some(&big), None);
    assert!(oversized.is_too_large());
    assert!(available_formats(&oversized).is_empty());
    assert_eq!(
        convert(Format::PlainText, &oversized),
        Err(ConvertError::TooLarge)
    );
    let exact = "a".repeat(MAX_TEXT_BYTES);
    assert!(!available_formats(&input(Some(&exact), None)).is_empty());
}

#[test]
fn plain_text_keeps_code_points_of_nfc_and_nfd_vietnamese() {
    let nfc = "Tiếng Việt: đường phố 😀\r\n";
    let nfd: String = nfc.nfd().collect();
    for text in [nfc, nfd.as_str()] {
        let html = build_cf_html("<p>other</p>");
        let result = convert(Format::PlainText, &input(Some(text), Some(&html)));
        assert_eq!(result, Ok(Output::Text(text.to_owned())));
    }
}

#[test]
fn html_without_text_gives_plain_text_with_the_same_code_points() {
    let nfd: String = "Đường Việt".nfd().collect();
    let html = build_cf_html(&format!("<p><b>{nfd}</b></p><p>x</p>"));
    let result = convert(Format::PlainText, &input(None, Some(&html)));
    assert_eq!(result, Ok(Output::Text(format!("{nfd}\r\n\r\nx"))));
}

#[test]
fn files_carry_the_expected_bytes() {
    let html = build_cf_html("<b>é</b>");
    let content = input(Some("é"), Some(&html));
    assert_eq!(
        convert(Format::TextFile, &content),
        Ok(Output::File {
            kind: FileKind::Text,
            contents: "é".as_bytes().to_vec()
        })
    );
    let Ok(Output::File { contents, .. }) = convert(Format::HtmlFile, &content) else {
        panic!("expected a file");
    };
    let document = String::from_utf8(contents).expect("utf-8");
    assert!(document.starts_with('\u{FEFF}'));
    assert!(document.contains("<html>") && document.contains("<b>é</b>"));
}

#[test]
fn debug_output_does_not_contain_content() {
    let content = input(Some("secret"), Some(b"<p>secret</p>"));
    let output = Output::Text("secret".into());
    let parsed = CfHtml::parse(b"<p>secret</p>");
    let printed = format!("{content:?} {output:?} {parsed:?}");
    assert!(!printed.contains("secret"), "{printed}");
}
