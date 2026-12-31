use super::*;

#[test]
fn vietnamese_nfc_and_nfd_fold_to_plain_letters() {
    let nfc = "Đường Trường Sơn đã mở";
    let nfd: String = nfc.nfd().collect();
    assert_ne!(nfc, nfd);
    assert_eq!(fold(nfc), "duong truong son da mo");
    assert_eq!(fold(&nfd), fold(nfc));
}

#[test]
fn search_ignores_case_and_diacritics_both_ways() {
    assert!(contains_folded("Tiếng Việt", "VIET"));
    assert!(contains_folded("Tieng Viet", "việt"));
    assert!(contains_folded("anything", ""));
    assert!(!contains_folded("Tiếng Việt", "nhật"));
}

#[test]
fn marks_that_change_the_letter_are_kept() {
    assert!(!contains_folded("がっこう", "かっこう"));
    assert_eq!(fold("한글 😀"), "한글 😀");
}

#[test]
fn long_runs_of_combining_marks_stay_linear() {
    for mark in ["\u{301}", "\u{3099}", "\u{323}\u{302}"] {
        let text = format!("a{}", mark.repeat(1_000_000));
        let start = std::time::Instant::now();
        assert!(fold(&text).len() <= text.len());
        assert!(start.elapsed().as_secs() < 30);
    }
}
