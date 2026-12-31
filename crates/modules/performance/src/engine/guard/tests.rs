use super::*;

#[test]
fn only_our_process_and_our_executable_file_are_ours() {
    let exe = Path::new(r"C:\Apps\TinyToys\tinytoys.exe");
    let other = std::process::id().wrapping_add(4);
    let own = |path: &str| is_own(other, Some(Path::new(path)), Some(exe));
    assert!(own(r"c:\apps\tinytoys\TINYTOYS.EXE"));
    assert!(!own(r"C:\Apps\TinyToys\helper.exe"));
    assert!(!own(r"C:\Windows\System32\taskmgr.exe"));
    assert!(!is_own(other, None, Some(exe)));
    assert!(is_own(std::process::id(), None, None));
}

#[test]
fn the_system_root_is_the_windows_folder() {
    assert!(system_root().join("System32").is_dir());
}
