use std::path::PathBuf;

use super::*;

#[test]
fn files_and_folders_are_present_or_missing() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let file = folder.path().join("a.txt");
    std::fs::write(&file, "a").expect("write");

    let present = check_exists(&ShellTarget::File(file.clone()));
    assert_eq!(present, Presence::Present);
    let as_folder = check_exists(&ShellTarget::Folder(file));
    assert_eq!(as_folder, Presence::Missing);
    let folder_target = ShellTarget::Folder(folder.path().to_owned());
    assert_eq!(check_exists(&folder_target), Presence::Present);
    let gone = ShellTarget::File(folder.path().join("gone.txt"));
    assert_eq!(check_exists(&gone), Presence::Missing);
}

#[test]
fn network_paths_are_unknown() {
    let target = ShellTarget::File(PathBuf::from(r"\\tt-no-such-host\share\a.txt"));
    assert_eq!(check_exists(&target), Presence::Unknown);
}

#[test]
fn an_app_id_nothing_has_is_missing() {
    let target = ShellTarget::App("TinyToys.Test.NoSuchApp_0000000000000!App".to_owned());
    assert_eq!(check_exists(&target), Presence::Missing);
}
