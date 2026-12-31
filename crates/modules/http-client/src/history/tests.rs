use jiff::tz::TimeZone;
use tt_http::model::{Auth, SecretValue};
use tt_http::store::local::{LocalStore, Sent};

use super::*;
use crate::adapters::Dpapi;
use crate::request::Draft;

#[test]
fn an_entry_is_listed_filtered_and_opened_without_the_secret() {
    let folder = tempfile::tempdir().expect("folder");
    let store = LocalStore::new(folder.path().to_owned(), Dpapi);
    let mut draft = Draft::default();
    "https://a.example/books".clone_into(&mut draft.request.url);
    draft.request.auth = Auth::Bearer {
        token: SecretValue::Template("marker-secret".into()),
    };
    store
        .add_history(
            &Sent {
                when_ms: 1_000,
                request: &draft.request,
                api_key: None,
                status: Some(200),
                duration_ms: 84,
                size: 12,
                body: None,
            },
            500,
        )
        .expect("stored");
    let raw = std::fs::read(folder.path().join("history.jsonl")).expect("list");
    assert!(!String::from_utf8_lossy(&raw).contains("marker-secret"));
    let entries = store.load_history().value;
    let listed = lines(&entries, "BOOKS", 1_000);
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].status.as_str(), listed[0].time.as_str()),
        ("200", "84 ms")
    );
    assert!(lines(&entries, "404", 1_000).is_empty());
    let opened = open(&entries[0]).expect("opens");
    assert!(opened.unsaved);
    assert_eq!(edit_fields(&opened), "");
}

fn edit_fields(draft: &Draft) -> &str {
    crate::request::edit::auth_fields(&draft.request.auth).1
}

#[test]
fn today_shows_the_time_only() {
    let zone = TimeZone::UTC;
    assert_eq!(when_text(3_600_000, 7_200_000, &zone), "01:00");
    assert_eq!(when_text(3_600_000, 90_000_000, &zone), "1970-01-01 01:00");
}
