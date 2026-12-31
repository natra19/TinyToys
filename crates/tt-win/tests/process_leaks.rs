//! Repeated reads must not collect handles or icons. Alone in its binary so that other tests
//! do not move the counts.

#![cfg(feature = "test-support")]
#![allow(clippy::unwrap_used)]

use tt_win::process::{Rights, Snapshot, Target, details, facts, icon};
use tt_win::test_support::{own_gui_resources, own_handle_count};

#[test]
fn reading_and_opening_leak_nothing() {
    let windows = std::env::var_os("SystemRoot").unwrap();
    let explorer = std::path::Path::new(&windows).join("explorer.exe");
    let own = std::process::id();
    let mut snapshot = Snapshot::default();
    let identity = snapshot
        .take()
        .unwrap()
        .iter()
        .find(|r| r.identity.pid == own)
        .unwrap()
        .identity;
    let mut round = move || {
        let _ = snapshot.take().unwrap();
        let _ = facts(identity).unwrap();
        let _ = details(identity).unwrap();
        let _ = Target::open(identity, Rights::End);
        let _ = icon(&explorer, 32).unwrap();
    };
    // The first rounds load libraries and fill caches.
    for _ in 0..5 {
        round();
    }
    let before = (own_handle_count(), own_gui_resources());
    for _ in 0..50 {
        round();
    }
    let after = (own_handle_count(), own_gui_resources());
    assert!(
        after.0 < before.0 + 25,
        "handles {} -> {}",
        before.0,
        after.0
    );
    assert!(
        after.1 < before.1 + 10,
        "GUI objects {} -> {}",
        before.1,
        after.1
    );
}
