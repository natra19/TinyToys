use std::sync::atomic::AtomicBool;

use tt_win::http::HttpErrorKind;

use super::errors::{Action, Failure, describe};
use super::{find, size_text};
use crate::viewer::{Document, Language};

#[test]
fn errors_say_what_the_spec_says() {
    let timed_out = describe(&Failure::Http(HttpErrorKind::TimedOut.into()), 30);
    assert_eq!(timed_out.title, "Timed out");
    assert_eq!(
        timed_out.sentence,
        "Timed out after 30 s. The server may still have received the request."
    );
    assert_eq!(
        timed_out.actions,
        [Action::SendAgain, Action::ChangeTimeout]
    );
    let name = describe(&Failure::Http(HttpErrorKind::NameNotResolved.into()), 30);
    assert_eq!(
        (name.title.as_str(), name.sentence.as_str()),
        ("Name not found", "Host name not found.")
    );
    assert_eq!(
        describe(&Failure::Redirects, 30).sentence,
        "More than 10 redirects."
    );
    assert_eq!(
        describe(&Failure::TooLarge, 30).title,
        "Response too large to show"
    );
}

#[test]
fn find_is_case_insensitive_over_lines_and_counts_characters() {
    let flag = AtomicBool::new(false);
    let document = Document::new("Sáng SÁNG\nx\nsáng".into(), Language::Plain, &flag).expect("doc");
    let (hits, more) = find::search(&document, "sáng", &flag);
    assert!(!more);
    assert_eq!(hits.len(), 3);
    assert_eq!(find::column(&document, &hits[1]), 5);
    assert_eq!(hits[2].0, 2);
    let many = Document::new("a".repeat(20_000).into(), Language::Plain, &flag).expect("doc");
    let (hits, more) = find::search(&many, "a", &flag);
    assert!(more && hits.len() == find::MAX_HITS);
}

#[test]
fn sizes() {
    assert_eq!(size_text(12), "12 bytes");
    assert_eq!(size_text(1536), "1.5 kB");
    assert_eq!(size_text(48 * 1024 * 1024), "48 MB");
}
