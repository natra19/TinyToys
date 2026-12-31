use super::*;

#[test]
fn ordinary_capture_never_waits() {
    assert!(retry(
        false,
        |fallback| fallback,
        || panic!("a toast above is not asked about"),
        |_| panic!("unexpected wait")
    ));
}

#[test]
fn waits_for_both_focus_and_the_flyout_to_leave() {
    let mut states = [false, true, true].into_iter();
    let mut blockers = [true, false].into_iter();
    let mut waits = Vec::new();
    assert!(retry(
        true,
        |_| states.next().unwrap(),
        || blockers.next().unwrap(),
        |at| waits.push(at.as_millis())
    ));
    assert_eq!(waits, [20, 55]);
}

#[test]
fn a_surface_that_stays_does_not_prevent_the_capture() {
    let mut waits = 0;
    assert!(retry(true, |_| true, || true, |_| waits += 1));
    assert_eq!(waits, 5);
}

#[test]
fn denial_is_bounded() {
    let mut waits = Vec::new();
    let mut attempts = Vec::new();
    assert!(!retry(
        true,
        |fallback| {
            attempts.push(fallback);
            false
        },
        || panic!("no focus"),
        |at| waits.push(at.as_millis())
    ));
    assert_eq!(attempts, [false, false, true, false, false, false]);
    assert_eq!(waits, [20, 55, 110, 200, 350]);
}

#[test]
fn shell_identity_needs_both_host_and_surface() {
    let core = "Windows.UI.Core.CoreWindow";
    assert!(shell_class(
        core,
        r"systemapps\package\startmenuexperiencehost.exe"
    ));
    assert!(shell_class("MultitaskingViewFrame", "explorer.exe"));
    assert!(shell_class(
        "TopLevelWindowForOverflowXamlIsland",
        "explorer.exe"
    ));
    assert!(!shell_class("CabinetWClass", "explorer.exe"));
    assert!(!shell_class(core, r"apps\searchhost.exe"));
    assert!(!shell_class(core, r"systemapps\package\editor.exe"));
    assert!(!shell_class("Editor", r"systemapps\package\searchhost.exe"));
}
