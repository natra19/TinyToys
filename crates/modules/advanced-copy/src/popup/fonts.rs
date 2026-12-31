//! Fonts for Chinese characters.
//!
//! Slint gives DirectWrite no language, and the single font it then picks for Han characters
//! can lack the simplified Chinese ones, which stay blank.

use slint::fontique_012::{fontique, shared_collection};

/// In order of preference; a character missing from one is taken from the next.
const HAN: [&str; 4] = [
    "Microsoft YaHei UI",
    "Yu Gothic UI",
    "Microsoft JhengHei UI",
    "Malgun Gothic",
];

/// Call once a window exists: the collection belongs to Slint's context.
pub(super) fn add_han_fallbacks() {
    let mut collection = shared_collection();
    let families: Vec<_> = HAN
        .iter()
        .filter_map(|name| collection.family_id(name))
        .collect();
    let key = fontique::FallbackKey::new(fontique::Script::from_bytes(*b"Hani"), None);
    if !families.is_empty() && !collection.set_fallbacks(key, families.into_iter()) {
        tracing::warn!("no fallback fonts for Chinese text");
    }
}
