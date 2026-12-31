use super::*;

const BLUE: Rgb = Rgb(47, 111, 235);

fn folder() -> tempfile::TempDir {
    tempfile::tempdir().expect("temporary folder")
}

#[test]
fn a_missing_file_is_empty_and_made_with_its_folder() {
    let folder = folder();
    let path = folder.path().join("deeper").join("colors.toml");
    let mut history = History::load(path.clone());
    assert!(history.colors().is_empty());
    assert_eq!(history.clear(), Change::Unchanged);
    assert!(!path.exists(), "nothing differed");
    assert_eq!(history.add(BLUE, 12), Change::Saved);
    assert_eq!(History::load(path).colors(), [BLUE]);
    assert!(!folder.path().join("deeper/colors.toml.tmp").exists());
}

#[test]
fn unknown_keys_are_kept() {
    let folder = folder();
    let path = folder.path().join("colors.toml");
    fs::write(&path, "later = 1\ncolors = []\n").expect("written");
    assert_eq!(History::load(path.clone()).add(BLUE, 12), Change::Saved);
    let text = fs::read_to_string(path).expect("read");
    assert!(text.contains("later = 1"), "{text}");
}

#[test]
fn a_file_that_cannot_be_understood_is_never_overwritten() {
    let folder = folder();
    let path = folder.path().join("colors.toml");
    for broken in [&b"not toml ["[..], b"colors = 1", &[0xff, 0xfe, 0x00]] {
        fs::write(&path, broken).expect("written");
        let mut history = History::load(path.clone());
        assert_eq!(history.add(BLUE, 12), Change::NotSaved);
        assert_eq!(history.colors(), [BLUE]);
        assert_eq!(history.clear(), Change::NotSaved);
        assert_eq!(fs::read(&path).expect("read"), broken);
    }
}
