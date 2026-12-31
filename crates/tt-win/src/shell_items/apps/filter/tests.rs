use super::*;

fn keeps(name: &str, app_id: &str, target: Option<&str>, arguments: Option<&str>) -> bool {
    is_app(&Entry {
        name,
        app_id,
        target,
        arguments,
    })
}

#[test]
fn programs_and_packaged_apps_stay() {
    assert!(keeps(
        "Editor",
        "Vendor.Editor",
        Some(r"C:\a\editor.exe"),
        None
    ));
    assert!(keeps("Calculator", "Vendor.Calc_abc!App", None, None));
    assert!(keeps(
        "Services",
        "x",
        Some(r"C:\Windows\System32\services.msc"),
        None
    ));
    let install = Some("/i {0000}");
    assert!(keeps(
        "Setup",
        "x",
        Some(r"C:\Windows\System32\msiexec.exe"),
        install
    ));
}

#[test]
fn web_links_are_dropped() {
    assert!(!keeps("Site", "https://example.com/", None, None));
    assert!(!keeps(
        "Site",
        "Vendor.Link",
        Some("http://example.com"),
        None
    ));
}

#[test]
fn help_and_readme_entries_are_dropped_in_any_language() {
    for target in [
        r"C:\a\help.CHM",
        r"C:\a\lisezmoi.txt",
        r"C:\a\doc.html",
        r"C:\a\web.url",
    ] {
        assert!(!keeps("Aide", "x", Some(target), None), "{target}");
    }
    assert!(!keeps("Aide", r"{0000}\a\help.chm", None, None));
}

#[test]
fn uninstallers_are_known_by_their_target() {
    for target in [
        r"C:\a\unins000.exe",
        r"C:\a\uninst.exe",
        r"C:\a\AppUninstall.exe",
    ] {
        assert!(!keeps("Entfernen", "x", Some(target), None), "{target}");
    }
    let msiexec = Some(r"C:\Windows\System32\msiexec.exe");
    for arguments in ["/x {0000}", "/X{0000}", "/uninstall {0000}"] {
        assert!(
            !keeps("Remove", "x", msiexec, Some(arguments)),
            "{arguments}"
        );
    }
    assert!(!keeps("Uninstall Thing", "Vendor.Remove", None, None));
}
