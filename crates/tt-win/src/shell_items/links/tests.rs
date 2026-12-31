use super::*;

/// Writes a shortcut in a temporary folder; nothing is started or shown.
fn write_link(at: &Path, target: &str) -> windows::core::Result<()> {
    let target = crate::handle::wide(target);
    let at: Vec<u16> = at.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: both strings are NUL-terminated and outlive the calls.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(PCWSTR(target.as_ptr()))?;
        link.cast::<IPersistFile>()?.Save(PCWSTR(at.as_ptr()), true)
    }
}

#[test]
fn a_shortcut_gives_its_exe() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let at = folder.path().join("a.lnk");
    let system = std::env::var("SystemRoot").expect("SystemRoot");
    let apartment = Apartment::enter().expect("apartment");
    write_link(&at, &format!(r"{system}\System32\notepad.exe")).expect("link");
    drop(apartment);

    let exe = pinned_exe(&ShellTarget::File(at)).expect("exe");
    assert!(has_extension(&exe, "exe"));
    assert_eq!(
        exe.file_stem().map(|s| s.to_ascii_lowercase()),
        Some("notepad".into())
    );
}

#[test]
fn only_exes_and_shortcuts_have_one() {
    let exe = PathBuf::from(r"C:\a\b.EXE");
    assert_eq!(
        pinned_exe(&ShellTarget::File(exe.clone())),
        Some(exe.clone())
    );
    assert_eq!(pinned_exe(&ShellTarget::Folder(exe)), None);
    assert_eq!(pinned_exe(&ShellTarget::File("C:\\a\\b.txt".into())), None);
}
