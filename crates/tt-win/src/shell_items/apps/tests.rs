use super::*;

/// Read only. Counts and shapes; nothing of this machine is printed.
#[test]
fn the_installed_apps_can_be_read() {
    let apps = installed_apps().expect("apps");
    assert!(apps.len() > 3);
    assert!(
        apps.iter()
            .all(|a| !a.name.is_empty() && !a.app_id.is_empty())
    );
    assert!(apps.iter().any(|a| a.exe.is_some()));
    assert!(
        apps.iter()
            .filter_map(|a| a.exe.as_deref())
            .all(|exe| has_extension(exe, "exe"))
    );
    assert!(
        apps.windows(2)
            .all(|p| p[0].name.to_lowercase() <= p[1].name.to_lowercase())
    );
}

#[test]
fn a_known_folder_id_spells_a_path() {
    let system32 = r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\notepad.exe";
    let path = path_in_id(system32).expect("path");
    assert!(path.ends_with("notepad.exe") && path.is_absolute());
    assert_eq!(path_in_id("Vendor.App"), None);
    assert_eq!(path_in_id(r"{not-a-guid}\a.exe"), None);
}
