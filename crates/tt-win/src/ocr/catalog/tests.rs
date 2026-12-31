use super::*;

#[test]
fn every_capability_matches_the_strict_fod_format() {
    assert_eq!(WINDOWS_OCR_LANGUAGES.len(), 34);
    for entry in WINDOWS_OCR_LANGUAGES {
        assert!(
            entry.capability.starts_with("Language.OCR~~~")
                && entry.capability.ends_with("~0.0.1.0"),
            "{}",
            entry.capability
        );
        let middle = entry
            .capability
            .trim_start_matches("Language.OCR~~~")
            .trim_end_matches("~0.0.1.0");
        assert!(
            !middle.is_empty()
                && middle
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "unsafe capability characters: {}",
            entry.capability
        );
        assert!(!entry.native_name.is_empty());
        assert!(!entry.english_name.is_empty());
    }
}

#[test]
fn lookup_handles_aliases_and_rejects_unknown_or_unsafe_tags() {
    assert_eq!(
        lookup("ja-JP").map(|e| e.capability),
        Some("Language.OCR~~~ja-JP~0.0.1.0")
    );
    assert_eq!(lookup("zh-CN").map(|e| e.tag), Some("zh-Hans-CN"));
    assert_eq!(
        lookup("zh-Hans-CN").map(|e| e.capability),
        Some("Language.OCR~~~zh-CN~0.0.1.0")
    );
    assert_eq!(lookup("zh-HK").map(|e| e.tag), Some("zh-Hant-HK"));
    assert_eq!(lookup("zh-TW").map(|e| e.tag), Some("zh-Hant-TW"));
    assert_eq!(
        lookup("bs-latn-ba").map(|e| e.capability),
        Some("Language.OCR~~~bs-LATN-BA~0.0.1.0")
    );
    assert_eq!(
        lookup("sr-cyrl-rs").map(|e| e.capability),
        Some("Language.OCR~~~sr-CYRL-RS~0.0.1.0")
    );

    // Vietnamese is not a Windows OCR FOD
    assert_eq!(lookup("vi"), None);
    assert_eq!(lookup("vi-VN"), None);
    // Injection attempts must never match
    assert_eq!(lookup("en-US & calc.exe"), None);
    assert_eq!(lookup("en-US /Source:C:\\evil"), None);
    assert_eq!(lookup(""), None);
}
