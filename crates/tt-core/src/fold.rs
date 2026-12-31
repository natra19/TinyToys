//! Case- and diacritic-insensitive folding for search, shared by Advanced Copy and Desk Notes.

use unicode_normalization::UnicodeNormalization;

#[cfg(test)]
mod tests;

/// Folds text so that searches ignore case and diacritics: `Đường` becomes `duong`.
///
/// NFC and NFD input give the same result. Only the generic combining diacritic blocks are
/// removed, so marks that change the letter itself (Japanese dakuten, Indic vowel signs) stay.
pub fn fold(text: &str) -> String {
    text.nfd()
        .flat_map(char::to_lowercase)
        .filter(|c| !is_diacritic(*c))
        .map(|c| match c {
            'đ' => 'd',
            'ς' => 'σ',
            other => other,
        })
        .nfc()
        .collect()
}

/// Whether `haystack` contains `needle` once both are folded. An empty needle always matches.
pub fn contains_folded(haystack: &str, needle: &str) -> bool {
    fold(haystack).contains(&fold(needle))
}

fn is_diacritic(c: char) -> bool {
    matches!(
        c,
        '\u{0300}'..='\u{036F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE20}'..='\u{FE2F}'
    )
}
