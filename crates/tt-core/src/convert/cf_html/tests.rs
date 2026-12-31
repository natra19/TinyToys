use super::*;

fn with_offsets(start: &str, end: &str, body: &str) -> Vec<u8> {
    format!("Version:0.9\r\nStartFragment:{start}\r\nEndFragment:{end}\r\n{body}").into_bytes()
}

#[test]
fn built_data_has_correct_offsets_and_round_trips() {
    let fragment = "<p>Tiếng Việt 😀</p>";
    let data = build_cf_html(fragment);
    let header = parse_header(&data);
    let by_offsets = slice(&data, header.fragment, header.len).expect("fragment");
    assert_eq!(by_offsets, fragment.as_bytes());
    let document = slice(&data, header.html, header.len).expect("document");
    assert!(document.starts_with(b"<html>") && document.ends_with(b"</html>"));
    assert_eq!(header.html.1, Some(data.len()));
    assert_eq!(CfHtml::parse(&data).fragment, fragment);
}

#[test]
fn offsets_are_used_when_there_are_no_markers() {
    // The header is 63 bytes with two-digit offsets.
    let data = with_offsets("69", "71", "<body>hi</body>");
    let header = parse_header(&data).len;
    let data = with_offsets(
        &format!("{:02}", header + 6),
        &format!("{:02}", header + 8),
        "<body>hi</body>",
    );
    assert_eq!(CfHtml::parse(&data).fragment, "hi");
}

#[test]
fn bad_offsets_fall_back_to_the_whole_body() {
    let body = "<p>é</p>";
    let header_len = parse_header(&with_offsets("00", "00", body)).len;
    let inside_utf8 = format!("{}", header_len + 4);
    let cases = [
        ("-1", "-1"),
        ("99999", "100000"),
        ("50", "10"),
        ("0", "5"),
        (inside_utf8.as_str(), "99"),
        ("abc", ""),
        ("18446744073709551616", "2"),
    ];
    for (start, end) in cases {
        assert_eq!(
            CfHtml::parse(&with_offsets(start, end, body)).fragment,
            body,
            "{start} {end}"
        );
    }
}

#[test]
fn missing_header_and_odd_input_never_panic() {
    assert_eq!(CfHtml::parse(b"<b>x</b>\0\0").fragment, "<b>x</b>");
    assert_eq!(CfHtml::parse(b"Note: <b>x</b>").fragment, "<b>x</b>");
    assert_eq!(CfHtml::parse(b"just text").fragment, "just text");
    assert_eq!(CfHtml::parse(b"Version:0.9").fragment, "");
    assert_eq!(CfHtml::parse(b"").fragment, "");
    assert_eq!(
        CfHtml::parse(&[0xFF, b'<', 0xC3]).fragment,
        "\u{FFFD}<\u{FFFD}"
    );
    let data = build_cf_html("<p>é中😀</p>");
    for end in 0..data.len() {
        CfHtml::parse(&data[..end]);
        CfHtml::parse(&data[end..]);
    }
}
