use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

use super::*;

const OURS: &str = "Screenshot 2026-12-29 14-20-05.png";
const PARTIAL: &str = ".tinytoys-capture-x1.tmp";

fn file(folder: &Path, name: &str) -> PathBuf {
    let path = folder.join(name);
    fs::write(&path, b"x").expect("writes");
    path
}

fn junction(link: &Path, target: &Path) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let done = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .expect("cmd runs");
    assert!(done.status.success());
}

#[test]
fn only_our_files_directly_inside_are_deleted() {
    let dir = tempfile::tempdir().expect("folder");
    let (ours, partial) = (file(dir.path(), OURS), file(dir.path(), PARTIAL));
    let other = file(dir.path(), "notes.txt");
    let below = dir.path().join("sub");
    fs::create_dir(&below).expect("folder");
    let deeper = file(&below, OURS);
    // A folder that has one of our names.
    let folder = dir.path().join("Screenshot 2026-12-29 14-20-06.png");
    fs::create_dir(&folder).expect("folder");
    clean(dir.path()).expect("cleans");
    assert!(!ours.exists() && !partial.exists());
    assert!(other.exists() && deeper.exists() && folder.exists());
}

#[test]
fn a_junction_inside_is_not_followed() {
    let dir = tempfile::tempdir().expect("folder");
    let elsewhere = tempfile::tempdir().expect("folder");
    let precious = file(elsewhere.path(), OURS);
    let link = dir.path().join("Screenshot 2026-12-29 14-20-07.png");
    junction(&link, elsewhere.path());
    let plain = dir.path().join("link");
    junction(&plain, elsewhere.path());
    clean(dir.path()).expect("cleans");
    assert!(precious.exists());
    assert!(link.symlink_metadata().is_ok() && plain.symlink_metadata().is_ok());
}

#[test]
fn a_temp_folder_that_is_a_junction_is_left_alone() {
    let dir = tempfile::tempdir().expect("folder");
    let elsewhere = tempfile::tempdir().expect("folder");
    let precious = file(elsewhere.path(), OURS);
    let folder = dir.path().join("capture-temp");
    junction(&folder, elsewhere.path());
    clean(&folder).expect("does nothing");
    assert!(precious.exists());
}

#[test]
fn a_missing_folder_is_not_found_and_the_start_clean_runs_once() {
    let dir = tempfile::tempdir().expect("folder");
    let missing = clean(&dir.path().join("none")).expect_err("missing");
    assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    clean_at_start(dir.path());
    let later = file(dir.path(), OURS);
    clean_at_start(dir.path());
    assert!(later.exists());
}
