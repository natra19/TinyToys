use super::*;

fn lookup(name: &str) -> Option<String> {
    match name {
        "USERPROFILE" => Some(r"C:\Users\a".into()),
        "APPDATA" => Some(r"C:\Users\a\AppData\Roaming".into()),
        _ => None,
    }
}

#[test]
fn the_longest_folder_wins_and_expands_back() {
    let path = r"c:\users\A\AppData\Roaming\x.txt";
    let stored = shorten_path(path, lookup);
    assert_eq!(stored, r"%APPDATA%\x.txt");
    assert_eq!(
        expand_path(&stored, lookup).as_deref(),
        Some(r"C:\Users\a\AppData\Roaming\x.txt")
    );
    assert_eq!(shorten_path(r"C:\Users\a", lookup), "%USERPROFILE%");
}

#[test]
fn only_whole_components_match() {
    assert_eq!(shorten_path(r"C:\Users\ab\x", lookup), r"C:\Users\ab\x");
    assert_eq!(shorten_path(r"D:\đường\x", lookup), r"D:\đường\x");
}

#[test]
fn unknown_variables_and_relative_paths() {
    assert_eq!(expand_path(r"%NOPE%\x", lookup), None);
    assert_eq!(
        expand_path(r"C:\100%\x", lookup).as_deref(),
        Some(r"C:\100%\x")
    );
    assert!(is_absolute(r"C:\x") && is_absolute(r"\\s\x") && is_absolute(r"%windir%\x"));
    assert!(!is_absolute("x.txt") && !is_absolute("C:x") && !is_absolute("%a"));
}
