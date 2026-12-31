use super::*;

const EXPORT: &str = r#"{
  "applyOnce": true,
  "pinnedList": [
    {"desktopAppLink": "%ALLUSERSPROFILE%\\Microsoft\\Windows\\Start Menu\\Programs\\Ledger.lnk"},
    {"packagedAppId": "Contoso.Mail_abc!App", "later": 1},
    {"desktopAppId": "Contoso.Console"},
    {"secondaryTile": {"tileId": "x", "packagedAppId": "Contoso.Web!App"}},
    {"desktopAppLink": "C:\\Invented\\Forecast.url"},
    {"packagedAppId": "contoso.mail_abc!app"},
    {"somethingNew": "y"},
    {"packagedAppId": "  "}
  ]
}"#;

fn expected() -> Vec<Pin> {
    vec![
        Pin::Link(r"%ALLUSERSPROFILE%\Microsoft\Windows\Start Menu\Programs\Ledger.lnk".into()),
        Pin::App("Contoso.Mail_abc!App".into()),
        Pin::App("Contoso.Console".into()),
    ]
}

#[test]
fn the_apps_come_in_order_without_web_links_or_duplicates() {
    assert_eq!(parse_pins(EXPORT.as_bytes()), expected());
}

#[test]
fn a_byte_order_mark_and_utf16_are_read() {
    let utf8 = [&[0xEF, 0xBB, 0xBF], EXPORT.as_bytes()].concat();
    assert_eq!(parse_pins(&utf8), expected());
    let utf16: Vec<u8> = std::iter::once(0xFEFF)
        .chain(EXPORT.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(parse_pins(&utf16), expected());
}

#[test]
fn anything_else_has_no_pins() {
    for text in [
        "",
        "<LayoutModificationTemplate/>",
        "{}",
        r#"{"pinnedList": 3}"#,
        "[1]",
    ] {
        assert_eq!(parse_pins(text.as_bytes()), []);
    }
}
