use std::fs;
use std::io;
use std::path::Path;

use super::*;

#[test]
fn replacing_keeps_the_old_content_as_the_backup() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let [target, new, backup] = ["note", "new", "backup"].map(|name| folder.path().join(name));
    fs::write(&target, "old").expect("write");
    fs::write(&new, "new").expect("write");

    replace_file(&target, &new, &backup).expect("replace");

    assert_eq!(fs::read_to_string(&target).expect("read"), "new");
    assert_eq!(fs::read_to_string(&backup).expect("read"), "old");
    assert!(!new.exists());
}

#[test]
fn moving_onto_an_existing_file_is_refused() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let [from, to] = ["from", "to"].map(|name| folder.path().join(name));
    fs::write(&from, "from").expect("write");
    fs::write(&to, "to").expect("write");

    let error = move_new(&from, &to).expect_err("must not overwrite");

    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read_to_string(&to).expect("read"), "to");
}

#[test]
fn a_missing_target_is_reported_as_not_found() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let [target, new, backup] = ["note", "new", "backup"].map(|name| folder.path().join(name));
    fs::write(&new, "new").expect("write");

    let error = replace_file(&target, &new, &backup).expect_err("nothing to replace");

    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(new.exists());
}

fn names(folder: &Path) -> Vec<String> {
    fs::read_dir(folder)
        .expect("list")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

#[test]
fn writing_creates_or_replaces_as_told_and_leaves_no_temporary_file() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let target = folder.path().join("out.json");

    write(&target, b"one", Existing::Keep).expect("create");
    write(&target, b"two", Existing::Replace).expect("replace");

    assert_eq!(fs::read(&target).expect("read"), b"two");
    assert_eq!(names(folder.path()), ["out.json"]);
}

#[test]
fn a_target_that_appeared_without_confirmation_is_kept() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let target = folder.path().join("out.json");
    fs::write(&target, "theirs").expect("write");

    let error = write(&target, b"mine", Existing::Keep).expect_err("not confirmed");

    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read_to_string(&target).expect("read"), "theirs");
    assert_eq!(names(folder.path()), ["out.json"]);
}

#[test]
fn a_read_only_target_is_not_replaced() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let target = folder.path().join("out.json");
    fs::write(&target, "theirs").expect("write");
    let mut permissions = fs::metadata(&target).expect("metadata").permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&target, permissions.clone()).expect("protect");

    let result = write(&target, b"mine", Existing::Replace);
    let content = fs::read_to_string(&target).expect("read");
    let left = names(folder.path());
    // so that the folder can be removed
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&target, permissions).expect("unprotect");

    assert!(result.is_err());
    assert_eq!(content, "theirs");
    assert_eq!(left, ["out.json"]);
}

#[test]
fn a_missing_folder_is_an_error() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let target = folder.path().join("none").join("out.json");
    assert!(write(&target, b"x", Existing::Keep).is_err());
    assert!(write(Path::new("out.json"), b"x", Existing::Keep).is_err());
}
