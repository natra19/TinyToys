//! Known Windows `Windows.Media.Ocr` optional features (`Language.OCR~~~<tag>~0.0.1.0`).
//!
//! This static allowlist serves two roles:
//! 1. Listing every OCR language Windows can install on demand, by its own native name.
//! 2. Strictly validating any language tag before building the elevated `dism.exe` command:
//!    only compile-time [`CatalogEntry::capability`] literals from this table are ever passed
//!    to DISM.

/// One Windows OCR Feature on Demand (FOD) capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogEntry {
    /// BCP-47 tag matching `Windows.Media.Ocr` (`AvailableRecognizerLanguages`).
    pub tag: &'static str,
    /// Exact Windows optional-feature capability name (`Language.OCR~~~<tag>~0.0.1.0`).
    pub capability: &'static str,
    /// Language name in its own script (for display in the picker).
    pub native_name: &'static str,
    /// English display name (for search and confirmation copy).
    pub english_name: &'static str,
    /// Approximate download size in megabytes, if known stably.
    pub size_mb: Option<u32>,
}

/// Every OCR capability shipped as a Windows 10/11 Language Feature on Demand.
///
/// Vietnamese (`vi-VN`) is intentionally absent: Microsoft does not ship a
/// `Language.OCR~~~vi-VN` FOD, so Screen Capture continues to offer Vietnamese via Tesseract.
pub const WINDOWS_OCR_LANGUAGES: &[CatalogEntry] = &[
    CatalogEntry {
        tag: "bg-BG",
        capability: "Language.OCR~~~bg-BG~0.0.1.0",
        native_name: "\u{0411}\u{044a}\u{043b}\u{0433}\u{0430}\u{0440}\u{0441}\u{043a}\u{0438}",
        english_name: "Bulgarian",
        size_mb: None,
    },
    CatalogEntry {
        tag: "bs-Latn-BA",
        capability: "Language.OCR~~~bs-LATN-BA~0.0.1.0",
        native_name: "Bosanski",
        english_name: "Bosnian (Latin)",
        size_mb: None,
    },
    CatalogEntry {
        tag: "cs-CZ",
        capability: "Language.OCR~~~cs-CZ~0.0.1.0",
        native_name: "\u{010c}e\u{0161}tina",
        english_name: "Czech",
        size_mb: None,
    },
    CatalogEntry {
        tag: "da-DK",
        capability: "Language.OCR~~~da-DK~0.0.1.0",
        native_name: "Dansk",
        english_name: "Danish",
        size_mb: None,
    },
    CatalogEntry {
        tag: "de-DE",
        capability: "Language.OCR~~~de-DE~0.0.1.0",
        native_name: "Deutsch",
        english_name: "German",
        size_mb: None,
    },
    CatalogEntry {
        tag: "el-GR",
        capability: "Language.OCR~~~el-GR~0.0.1.0",
        native_name: "\u{0395}\u{03bb}\u{03bb}\u{03b7}\u{03bd}\u{03b9}\u{03ba}\u{03ac}",
        english_name: "Greek",
        size_mb: None,
    },
    CatalogEntry {
        tag: "en-GB",
        capability: "Language.OCR~~~en-GB~0.0.1.0",
        native_name: "English (United Kingdom)",
        english_name: "English (United Kingdom)",
        size_mb: None,
    },
    CatalogEntry {
        tag: "en-US",
        capability: "Language.OCR~~~en-US~0.0.1.0",
        native_name: "English (United States)",
        english_name: "English (United States)",
        size_mb: None,
    },
    CatalogEntry {
        tag: "es-ES",
        capability: "Language.OCR~~~es-ES~0.0.1.0",
        native_name: "Espa\u{00f1}ol (Espa\u{00f1}a)",
        english_name: "Spanish (Spain)",
        size_mb: None,
    },
    CatalogEntry {
        tag: "es-MX",
        capability: "Language.OCR~~~es-MX~0.0.1.0",
        native_name: "Espa\u{00f1}ol (M\u{00e9}xico)",
        english_name: "Spanish (Mexico)",
        size_mb: None,
    },
    CatalogEntry {
        tag: "fi-FI",
        capability: "Language.OCR~~~fi-FI~0.0.1.0",
        native_name: "Suomi",
        english_name: "Finnish",
        size_mb: None,
    },
    CatalogEntry {
        tag: "fr-CA",
        capability: "Language.OCR~~~fr-CA~0.0.1.0",
        native_name: "Fran\u{00e7}ais (Canada)",
        english_name: "French (Canada)",
        size_mb: None,
    },
    CatalogEntry {
        tag: "fr-FR",
        capability: "Language.OCR~~~fr-FR~0.0.1.0",
        native_name: "Fran\u{00e7}ais (France)",
        english_name: "French (France)",
        size_mb: None,
    },
    CatalogEntry {
        tag: "hr-HR",
        capability: "Language.OCR~~~hr-HR~0.0.1.0",
        native_name: "Hrvatski",
        english_name: "Croatian",
        size_mb: None,
    },
    CatalogEntry {
        tag: "hu-HU",
        capability: "Language.OCR~~~hu-HU~0.0.1.0",
        native_name: "Magyar",
        english_name: "Hungarian",
        size_mb: None,
    },
    CatalogEntry {
        tag: "it-IT",
        capability: "Language.OCR~~~it-IT~0.0.1.0",
        native_name: "Italiano",
        english_name: "Italian",
        size_mb: None,
    },
    CatalogEntry {
        tag: "ja-JP",
        capability: "Language.OCR~~~ja-JP~0.0.1.0",
        native_name: "\u{65e5}\u{672c}\u{8a9e}",
        english_name: "Japanese",
        size_mb: None,
    },
    CatalogEntry {
        tag: "ko-KR",
        capability: "Language.OCR~~~ko-KR~0.0.1.0",
        native_name: "\u{d55c}\u{ad6d}\u{c5b4}",
        english_name: "Korean",
        size_mb: None,
    },
    CatalogEntry {
        tag: "nb-NO",
        capability: "Language.OCR~~~nb-NO~0.0.1.0",
        native_name: "Norsk bokm\u{00e5}l",
        english_name: "Norwegian Bokmal",
        size_mb: None,
    },
    CatalogEntry {
        tag: "nl-NL",
        capability: "Language.OCR~~~nl-NL~0.0.1.0",
        native_name: "Nederlands",
        english_name: "Dutch",
        size_mb: None,
    },
    CatalogEntry {
        tag: "pl-PL",
        capability: "Language.OCR~~~pl-PL~0.0.1.0",
        native_name: "Polski",
        english_name: "Polish",
        size_mb: None,
    },
    CatalogEntry {
        tag: "pt-BR",
        capability: "Language.OCR~~~pt-BR~0.0.1.0",
        native_name: "Portugu\u{00ea}s (Brasil)",
        english_name: "Portuguese (Brazil)",
        size_mb: None,
    },
    CatalogEntry {
        tag: "pt-PT",
        capability: "Language.OCR~~~pt-PT~0.0.1.0",
        native_name: "Portugu\u{00ea}s (Portugal)",
        english_name: "Portuguese (Portugal)",
        size_mb: None,
    },
    CatalogEntry {
        tag: "ro-RO",
        capability: "Language.OCR~~~ro-RO~0.0.1.0",
        native_name: "Rom\u{00e2}n\u{0103}",
        english_name: "Romanian",
        size_mb: None,
    },
    CatalogEntry {
        tag: "ru-RU",
        capability: "Language.OCR~~~ru-RU~0.0.1.0",
        native_name: "\u{0420}\u{0443}\u{0441}\u{0441}\u{043a}\u{0438}\u{0439}",
        english_name: "Russian",
        size_mb: None,
    },
    CatalogEntry {
        tag: "sk-SK",
        capability: "Language.OCR~~~sk-SK~0.0.1.0",
        native_name: "Sloven\u{010d}ina",
        english_name: "Slovak",
        size_mb: None,
    },
    CatalogEntry {
        tag: "sl-SI",
        capability: "Language.OCR~~~sl-SI~0.0.1.0",
        native_name: "Sloven\u{0161}\u{010d}ina",
        english_name: "Slovenian",
        size_mb: None,
    },
    CatalogEntry {
        tag: "sr-Cyrl-RS",
        capability: "Language.OCR~~~sr-CYRL-RS~0.0.1.0",
        native_name: "\u{0421}\u{0440}\u{043f}\u{0441}\u{043a}\u{0438} (\u{045b}\u{0438}\u{0440}\u{0438}\u{043b}\u{0438}\u{0446}\u{0430})",
        english_name: "Serbian (Cyrillic)",
        size_mb: None,
    },
    CatalogEntry {
        tag: "sr-Latn-RS",
        capability: "Language.OCR~~~sr-LATN-RS~0.0.1.0",
        native_name: "Srpski (latinica)",
        english_name: "Serbian (Latin)",
        size_mb: None,
    },
    CatalogEntry {
        tag: "sv-SE",
        capability: "Language.OCR~~~sv-SE~0.0.1.0",
        native_name: "Svenska",
        english_name: "Swedish",
        size_mb: None,
    },
    CatalogEntry {
        tag: "tr-TR",
        capability: "Language.OCR~~~tr-TR~0.0.1.0",
        native_name: "T\u{00fc}rk\u{00e7}e",
        english_name: "Turkish",
        size_mb: None,
    },
    CatalogEntry {
        tag: "zh-Hans-CN",
        capability: "Language.OCR~~~zh-CN~0.0.1.0",
        native_name: "\u{4e2d}\u{6587}(\u{7b80}\u{4f53})",
        english_name: "Chinese (Simplified)",
        size_mb: None,
    },
    CatalogEntry {
        tag: "zh-Hant-HK",
        capability: "Language.OCR~~~zh-HK~0.0.1.0",
        native_name: "\u{4e2d}\u{6587}(\u{7e41}\u{9ad4}\u{ff0c}\u{9999}\u{6e2f})",
        english_name: "Chinese (Traditional, Hong Kong)",
        size_mb: None,
    },
    CatalogEntry {
        tag: "zh-Hant-TW",
        capability: "Language.OCR~~~zh-TW~0.0.1.0",
        native_name: "\u{4e2d}\u{6587}(\u{7e41}\u{9ad4}\u{ff0c}\u{53f0}\u{7063})",
        english_name: "Chinese (Traditional, Taiwan)",
        size_mb: None,
    },
];

/// Normalises Windows OCR tag aliases so `zh-CN` matches `zh-Hans-CN` (as returned by
/// `OcrEngine::AvailableRecognizerLanguages`), and `zh-HK`/`zh-TW` match `zh-Hant-HK`/`TW`.
pub fn canonical_tag(tag: &str) -> &str {
    let trimmed = tag.trim();
    if trimmed.eq_ignore_ascii_case("zh-CN") || trimmed.eq_ignore_ascii_case("zh-Hans") {
        "zh-Hans-CN"
    } else if trimmed.eq_ignore_ascii_case("zh-HK") {
        "zh-Hant-HK"
    } else if trimmed.eq_ignore_ascii_case("zh-TW") || trimmed.eq_ignore_ascii_case("zh-Hant") {
        "zh-Hant-TW"
    } else {
        trimmed
    }
}

/// Whether two BCP-47 tags name the same Windows OCR catalog entry.
pub fn same_tag(a: &str, b: &str) -> bool {
    canonical_tag(a).eq_ignore_ascii_case(canonical_tag(b))
}

/// Strict allowlist lookup: returns the compile-time catalog entry for `tag`, or `None`.
pub fn lookup(tag: &str) -> Option<&'static CatalogEntry> {
    let target = canonical_tag(tag);
    WINDOWS_OCR_LANGUAGES
        .iter()
        .find(|entry| entry.tag.eq_ignore_ascii_case(target))
}

#[cfg(test)]
mod tests;
