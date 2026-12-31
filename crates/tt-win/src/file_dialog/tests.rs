//! No dialog is shown here: `Show` needs the desktop.

use windows::Win32::UI::Shell::{
    FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST, FOS_OVERWRITEPROMPT, FOS_PICKFOLDERS,
};
use windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow;

use super::*;

fn request() -> Request {
    Request {
        filters: vec![Filter {
            name: "JSON".to_owned(),
            pattern: "*.json;*.jsonc".to_owned(),
        }],
        file_name: "a.formatted.json".to_owned(),
        default_extension: "json".to_owned(),
    }
}

#[test]
fn dialogs_are_configured_without_being_shown() {
    in_apartment(|| {
        // SAFETY: plain getters on a live dialog.
        let save = unsafe { create(Kind::Save, &request())?.GetOptions() }?;
        assert!(save.contains(FOS_OVERWRITEPROMPT) && !save.contains(FOS_FILEMUSTEXIST));
        // SAFETY: as above.
        let open = unsafe { create(Kind::Open, &Request::default())?.GetOptions() }?;
        assert!(open.contains(FOS_FILEMUSTEXIST));
        // SAFETY: as above.
        let folder = unsafe { create(Kind::Folder, &Request::default())?.GetOptions() }?;
        assert!(folder.contains(FOS_PICKFOLDERS));
        assert!(save.contains(FOS_DONTADDTORECENT) && open.contains(FOS_DONTADDTORECENT));
        let events: IFileDialogEvents = Events {
            confirmed: Arc::default(),
            state: Arc::default(),
        }
        .into();
        let dialog = create(Kind::Save, &request())?;
        // SAFETY: as in `show`.
        unsafe { dialog.Unadvise(dialog.Advise(&events)?) }
    })
    .expect("dialog");
}

#[test]
fn a_target_replaces_only_a_path_the_dialog_asked_about() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let path = folder.path().join("out.json");
    std::fs::write(&path, "theirs").expect("write");
    let other = folder.path().join("other.json");

    let unasked = SaveTarget::new(path.clone(), std::slice::from_ref(&other));
    assert!(unasked.write(b"mine").is_err());
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "theirs");

    let asked = SaveTarget::new(path.clone(), std::slice::from_ref(&path));
    asked.write(b"mine").expect("confirmed");
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "mine");
}

#[test]
fn a_close_that_came_before_the_window_still_cancels() {
    let dialog = Dialog(Arc::default());
    let cancelled = |state: &State| {
        let mut ran = false;
        state.cancel_if_closed(|| ran = true);
        ran
    };
    assert!(!cancelled(&dialog.0));
    dialog.close();
    assert!(cancelled(&dialog.0));
}

#[test]
fn a_thread_is_known_only_while_its_dialog_is_up() {
    let state = State::default();
    let known = || {
        let mut found = None;
        state.while_up(|id| found = Some(id));
        found
    };
    assert_eq!(known(), None);
    state.up(7, || assert_eq!(known(), Some(7)));
    assert_eq!(known(), None);
}

#[test]
fn another_process_s_window_is_left_alone() {
    // SAFETY: no preconditions; the desktop window belongs to Windows.
    let desktop = unsafe { GetDesktopWindow() };
    assert!(!is_ours(desktop));
}
