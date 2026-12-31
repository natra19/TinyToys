use std::path::Path;

use super::files::{Gate, gate};
use super::text;

#[test]
fn text_from_a_file_is_one_short_line_without_hidden_characters() {
    let hostile = "Shop\n\n\u{202E}Send\u{200B} this\tfile\r\nAlways allow";
    assert_eq!(text::name(hostile), "Shop Send this file Always allow");
    let long = text::name(&"a".repeat(500));
    assert_eq!(long.chars().count(), text::NAME + 1);
    assert!(long.ends_with('…'));
    // marks stacked on one letter count too
    let stacked = format!("a{}", "\u{0301}".repeat(5_000));
    assert!(text::name(&stacked).chars().count() <= 4 * text::NAME + 1);
}

#[test]
fn a_host_keeps_its_end_and_says_when_it_is_not_english() {
    let long = format!("{}.evil.test", "good.example.".repeat(60));
    let shown = text::host(&long);
    assert!(shown.ends_with(".evil.test"), "{shown}");
    assert!(shown.chars().count() < long.chars().count());
    assert!(text::host("p\u{0430}ypal.test").ends_with("(has non-English letters)"));
    // hidden characters are not shown, and still warned about
    let hidden = text::host("api.exam\u{200B}ple.test");
    assert_eq!(hidden, "api.example.test (has non-English letters)");
}

#[test]
fn a_masked_part_does_not_hide_non_english_letters() {
    let mask = tt_http::mask::MASK;
    let shown = text::host(&format!("p\u{0430}ypal.{mask}.test"));
    assert!(shown.ends_with("(has non-English letters)"), "{shown}");
    let plain = format!("api.{mask}.test");
    assert_eq!(text::host(&plain), plain);
}

#[test]
fn a_file_is_read_only_after_an_answer() {
    let folder = tempfile::tempdir().expect("folder");
    let root = folder.path().join("shop");
    std::fs::create_dir(&root).expect("root");
    let root = std::fs::canonicalize(&root).expect("canonical");
    std::fs::write(root.join("in.bin"), "in").expect("file");
    let outside = folder.path().join("out.bin");
    std::fs::write(&outside, "out").expect("file");
    let outside = outside.to_string_lossy().into_owned();
    let no = |_: &Path| false;

    // inside the collection folder is no permission
    assert!(matches!(gate(Some(&root), "in.bin", &no), Gate::Ask(_)));
    assert!(matches!(gate(Some(&root), "../out.bin", &no), Gate::Ask(_)));
    assert!(matches!(gate(Some(&root), &outside, &no), Gate::Ask(_)));
    assert!(matches!(gate(None, &outside, &no), Gate::Ask(_)));
    assert!(matches!(
        gate(Some(&root), r"\\server\share\x", &no),
        Gate::Network
    ));
    assert!(matches!(gate(None, "//server/share/x", &no), Gate::Network));
    // a device spelling of a local file: only the guard before the open calls it a network path
    let device = std::fs::canonicalize(&outside).expect("canonical");
    let device = device.to_string_lossy();
    assert!(device.starts_with(r"\\?\"));
    assert!(matches!(gate(None, &device, &no), Gate::Network));
    assert!(matches!(
        gate(Some(&root), "none.bin", &no),
        Gate::Refused(_)
    ));
    assert!(matches!(gate(None, "relative.bin", &no), Gate::Refused(_)));
    let yes = |_: &Path| true;
    assert!(matches!(gate(Some(&root), &outside, &yes), Gate::Send(_)));
}
