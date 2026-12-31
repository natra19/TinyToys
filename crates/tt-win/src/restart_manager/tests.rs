use std::fs::{self, File};

use tempfile::TempDir;

use super::*;

fn me() -> u32 {
    std::process::id()
}

#[test]
fn a_file_this_process_holds_is_listed_with_its_identity_until_closed() {
    let folder = TempDir::new().expect("temp dir");
    let path = folder.path().join("held.txt");
    let file = File::create(&path).expect("creates");
    let users = file_users(&path).expect("asks");
    let mine = users
        .iter()
        .find(|u| u.identity.pid == me())
        .expect("listed");
    // SAFETY: the pseudo handle of this process needs no closing.
    let process = unsafe { windows::Win32::System::Threading::GetCurrentProcess() };
    assert_eq!(
        Some(mine.identity.created),
        crate::focus::creation_time(process)
    );
    drop(file);
    let users = file_users(&path).expect("asks");
    assert!(users.iter().all(|u| u.identity.pid != me()));
}

#[test]
fn folders_and_missing_files_are_refused() {
    let folder = TempDir::new().expect("temp dir");
    assert_eq!(file_users(folder.path()), Err(FileUsersError::Folder));
    let gone = folder.path().join("gone");
    assert_eq!(file_users(&gone), Err(FileUsersError::Missing));
}

/// Windows allows 64 sessions: more checks than that pass only if each one ends its own.
#[test]
fn every_check_ends_its_session() {
    let folder = TempDir::new().expect("temp dir");
    let path = folder.path().join("idle.txt");
    fs::write(&path, "x").expect("writes");
    for _ in 0..70 {
        assert_eq!(file_users(&path), Ok(Vec::new()));
    }
}

#[test]
fn a_growing_list_is_asked_again_and_only_a_few_times() {
    let mut calls = 0;
    let rows = list(|needed, count, buffer| {
        calls += 1;
        if calls < 3 {
            *needed = calls * 10;
            ERROR_MORE_DATA
        } else {
            assert!(buffer.is_some() && *count >= 20);
            *count = 2;
            ERROR_SUCCESS
        }
    });
    assert_eq!(rows.map(|r| r.len()), Ok(2));

    let mut calls = 0;
    let never = list(|needed, _, _| {
        calls += 1;
        *needed = calls;
        ERROR_MORE_DATA
    });
    assert_eq!(
        never.err(),
        Some(FileUsersError::Windows(ERROR_MORE_DATA.0))
    );
    assert_eq!(calls, TRIES);
}

#[test]
fn kinds_follow_the_application_type() {
    let mut row = RM_PROCESS_INFO {
        ApplicationType: RmService,
        ..Default::default()
    };
    row.strServiceShortName[..3].copy_from_slice(&[b'a' as u16, b'b' as u16, b'c' as u16]);
    assert!(user(&row).kind == AppKind::Service("abc".to_owned()));
    for (kind, expected) in [
        (RmMainWindow, AppKind::App),
        (RmExplorer, AppKind::Explorer),
        (RmConsole, AppKind::Console),
        (RmCritical, AppKind::Critical),
    ] {
        row.ApplicationType = kind;
        assert!(user(&row).kind == expected);
    }
}
