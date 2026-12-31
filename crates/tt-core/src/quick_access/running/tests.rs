use super::*;

fn window(id: Option<&str>, process: Option<&str>, exe: &str) -> OpenWindow {
    OpenWindow {
        app_user_model_id: id.map(Into::into),
        process_app_user_model_id: process.map(Into::into),
        exe_path: Some(exe.into()),
    }
}

#[test]
fn ids_first_then_the_exe_path() {
    let pinned = Pinned {
        app_id: Some("Vendor.App".into()),
        exe_path: Some(r"C:\a\app.exe".into()),
    };
    let windows = [
        window(Some("vendor.app"), None, r"C:\other.exe"),
        window(None, Some("Vendor.App"), r"C:\other.exe"),
        window(None, None, "c:/A/APP.exe"),
        window(Some("Vendor.WebApp"), None, r"C:\a\app.exe"),
        window(None, None, r"C:\b\app.exe"),
    ];
    assert_eq!(matching_windows(&pinned, &windows), [0, 1, 2]);
}

#[test]
fn hosts_never_match_by_path() {
    for exe in [r"C:\j\javaw.exe", r"C:\p\Python.exe", r"C:\x\Update.exe"] {
        let pinned = Pinned {
            app_id: None,
            exe_path: Some(exe.into()),
        };
        assert!(matching_windows(&pinned, &[window(None, None, exe)]).is_empty());
    }
    assert!(matching_windows(&Pinned::default(), &[OpenWindow::default()]).is_empty());
}

#[test]
fn only_apps_and_programs_can_be_marked() {
    assert!(can_be_running(&Target::App("a".into())));
    assert!(can_be_running(&Target::File(r"C:\A.LNK".into())));
    assert!(!can_be_running(&Target::File(r"C:\a.txt".into())));
    assert!(!can_be_running(&Target::Folder(r"C:\a.exe".into())));
}
