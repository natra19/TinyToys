use super::*;

#[test]
fn ids_round_trip() {
    for color in Color::ALL {
        assert_eq!(Color::from_id(color.id()), Some(*color));
    }
    for icon in Icon::ALL {
        assert_eq!(Icon::from_id(icon.id()), Some(*icon));
    }
    assert_eq!(Color::from_id("Lilac"), None);
}

#[test]
fn default_names_of_paths() {
    let file = |path: &str| Item::new(Target::File(path.into()), None);
    assert_eq!(
        file(r"%USERPROFILE%\a\budget.xlsx").default_name(),
        "budget.xlsx"
    );
    assert_eq!(file(r"C:\Work\").default_name(), "Work");
    assert_eq!(file(r"C:\").default_name(), r"C:\");
    assert_eq!(file(r"\\server\share").default_name(), "share");
}

#[test]
fn targets_compare_without_case_or_trailing_separator() {
    let a = Target::File(r"C:\Work\A.txt".into());
    assert!(a.same_as(&Target::Folder("c:/work/a.TXT/".into())));
    assert!(!a.same_as(&Target::App(r"C:\Work\A.txt".into())));
}
