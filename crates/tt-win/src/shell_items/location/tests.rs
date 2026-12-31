use super::*;

const FIXED: u32 = 3;

#[test]
fn network_and_unclear_paths_are_not_local() {
    let fixed = |_: &str| FIXED;
    for path in [
        r"\\server\share\a.txt",
        "//server/share",
        r"\\?\UNC\server\share",
        r"\\.\pipe\x",
        r"relative\a.txt",
        "C:a.txt",
        "",
    ] {
        assert_eq!(classify(path, fixed), Location::Elsewhere, "{path}");
    }
}

#[test]
fn the_drive_type_decides_for_drive_paths() {
    let types = |root: &str| match root {
        r"Z:\" => DRIVE_REMOTE,
        r"Q:\" => DRIVE_UNKNOWN,
        _ => FIXED,
    };
    assert_eq!(classify(r"C:\a", types), Location::Local);
    assert_eq!(classify(r"\\?\C:\a", types), Location::Local);
    assert_eq!(classify("c:/a", types), Location::Local);
    assert_eq!(classify(r"Z:\a", types), Location::Elsewhere);
    assert_eq!(classify(r"Q:\a", types), Location::Elsewhere);
}

#[test]
fn the_system_drive_is_local() {
    assert_eq!(of(Path::new(r"C:\Windows")), Location::Local);
}
