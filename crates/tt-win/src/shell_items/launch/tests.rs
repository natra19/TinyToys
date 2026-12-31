use std::sync::mpsc;
use std::time::Duration;

use super::*;

fn outcome(target: ShellTarget) -> Result<(), LaunchFailure> {
    let (sender, receiver) = mpsc::channel();
    launch(target, move |result| {
        let _ = sender.send(result);
    });
    receiver
        .recv_timeout(Duration::from_secs(20))
        .expect("an outcome")
}

#[test]
fn errors_map_to_the_messages() {
    let map = |code: windows::Win32::Foundation::WIN32_ERROR| failure(&code.to_hresult().into());
    assert_eq!(map(ERROR_FILE_NOT_FOUND), LaunchFailure::NotFound);
    assert_eq!(map(ERROR_PATH_NOT_FOUND), LaunchFailure::NotFound);
    assert_eq!(map(ERROR_CANCELLED), LaunchFailure::Cancelled);
    let denied = LaunchFailure::Failed(LaunchError::AccessDenied);
    assert_eq!(map(ERROR_ACCESS_DENIED), denied);
    let no_app = LaunchFailure::Failed(LaunchError::NoApp);
    assert_eq!(map(ERROR_NO_ASSOCIATION), no_app);
}

#[test]
fn only_an_exe_gets_its_folder_as_working_directory() {
    let exe = ShellTarget::File(r"C:\a\b.exe".into());
    assert_eq!(working_directory(&exe), Some(Path::new(r"C:\a")));
    let text = ShellTarget::File(r"C:\a\b.txt".into());
    assert_eq!(working_directory(&text), None);
}

/// Nothing exists to be started, and no error window is allowed.
#[test]
fn targets_that_are_not_there_start_nothing() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let gone = ShellTarget::File(folder.path().join("gone.exe"));
    assert_eq!(outcome(gone), Err(LaunchFailure::NotFound));
    let app = ShellTarget::App("TinyToys.Test.NoSuchApp!App".to_owned());
    assert_eq!(outcome(app), Err(LaunchFailure::NotFound));
    let other = Err(LaunchFailure::Failed(LaunchError::Other));
    assert_eq!(outcome(ShellTarget::File("notepad.exe".into())), other);
}

#[test]
#[ignore = "uses the real desktop"]
fn a_pinned_script_runs() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let marker = folder.path().join("marker");
    let script = folder.path().join("go.cmd");
    let text = format!("@echo off\r\necho ok> \"{}\"\r\n", marker.display());
    std::fs::write(&script, text).expect("write");

    assert_eq!(outcome(ShellTarget::File(script)), Ok(()));
    let started = Instant::now();
    while !marker.exists() && started.elapsed() < Duration::from_secs(10) {
        thread::sleep(Duration::from_millis(50));
    }
    assert!(marker.exists());
}
