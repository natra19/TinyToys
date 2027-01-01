use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::sync::mpsc;
use std::time::Duration;

use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{CF_HDROP, ReleaseStgMedium};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

use super::*;

/// The paths in the data object's `CF_HDROP`.
fn dropped_files(data: &IDataObject) -> Vec<PathBuf> {
    let format = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    // SAFETY: a well-formed format description; the medium is released below.
    let mut medium = unsafe { data.GetData(&format) }.expect("CF_HDROP");
    // SAFETY: for CF_HDROP with TYMED_HGLOBAL the union holds the drop handle.
    let drop = HDROP(unsafe { medium.u.hGlobal }.0);
    // SAFETY: a live HDROP; u32::MAX asks for the count.
    let count = unsafe { DragQueryFileW(drop, u32::MAX, None) };
    let files = (0..count)
        .map(|index| {
            let mut buffer = [0_u16; 1024];
            // SAFETY: a live HDROP and a buffer that is passed with its length.
            let length = unsafe { DragQueryFileW(drop, index, Some(&mut buffer)) } as usize;
            PathBuf::from(OsString::from_wide(&buffer[..length]))
        })
        .collect();
    // SAFETY: the medium came from GetData and is not used again.
    unsafe { ReleaseStgMedium(&mut medium) };
    files
}

#[test]
fn the_data_object_offers_the_file() {
    let dir = tempfile::tempdir().expect("folder");
    let path = dir.path().join("Ảnh chụp.png");
    std::fs::write(&path, b"x").expect("writes");
    let files = in_ole(|| Ok(dropped_files(&data_object(&path)?))).expect("data");
    assert_eq!(files.len(), 1);
    // The shell may spell the temp folder's short name out.
    assert_eq!(files[0].file_name(), path.file_name());
    assert!(files[0].is_file());
}

#[test]
fn the_data_object_of_several_files_offers_each_across_folders() {
    let first = tempfile::tempdir().expect("folder");
    let second = tempfile::tempdir().expect("folder");
    let paths = [first.path().join("a.png"), second.path().join("b.mp4")];
    for path in &paths {
        std::fs::write(path, b"x").expect("writes");
    }
    let files = in_ole(|| Ok(dropped_files(&many_data_object(&paths)?))).expect("data");
    assert_eq!(files.len(), 2);
    assert!(files.iter().all(|file| file.is_file()));
}

#[test]
fn a_missing_file_starts_no_drag() {
    let dir = tempfile::tempdir().expect("folder");
    let (send, outcome) = mpsc::channel();
    start(dir.path().join("none.png"), 0, move |result| {
        let _ = send.send(result);
    })
    .expect("starts");
    let result = outcome
        .recv_timeout(Duration::from_secs(30))
        .expect("answers");
    assert!(matches!(result, Err(DragError::Windows(_))));
}

#[cfg(feature = "test-support")]
/// By hand: run it, then hold the primary button when it says so and drop on a folder window.
#[test]
#[ignore = "a real drag: needs the desktop and a person or injected mouse input"]
fn a_drag_copies_the_file() {
    let _desktop = crate::test_support::DesktopSession::acquire().expect("the desktop");
    let dir = tempfile::tempdir().expect("folder");
    let path = dir.path().join("Screenshot 2026-12-29 14-20-05.png");
    std::fs::write(&path, b"x").expect("writes");
    println!("hold the primary button now");
    std::thread::sleep(Duration::from_secs(3));
    let (send, outcome) = mpsc::channel();
    start(path.clone(), 0, move |result| {
        let _ = send.send(result);
    })
    .expect("starts");
    let result = outcome
        .recv_timeout(Duration::from_secs(60))
        .expect("answers")
        .expect("drags");
    assert_eq!(result, Dropped::Copied);
    assert!(path.exists(), "a copy, not a move");
}
