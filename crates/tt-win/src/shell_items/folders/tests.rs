use tt_core::quick_access::KNOWN_FOLDERS;

use super::*;

#[test]
fn every_name_the_layout_file_may_use_resolves() {
    for name in KNOWN_FOLDERS {
        assert!(known_folder(name).is_some(), "{name}");
    }
    assert!(known_folder("systemroot").is_some());
    assert!(known_folder("TEMP").is_none());
}
