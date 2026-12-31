use super::*;
use crate::quick_access::{Group, Item, pinned_group};

fn app(name: &str, id: &str, exe: Option<&str>) -> InstalledApp {
    InstalledApp {
        name: name.into(),
        app_id: id.into(),
        exe_path: exe.map(str::to_owned),
    }
}

#[test]
fn directory_deduplicates_sorts_and_builds_letter_index() {
    let raw = [
        app("Éditor", "ed!1", None),
        app("7-Zip", "7z!1", Some(r"C:\Program Files\7-Zip\7zFM.exe")),
        app("Calculator", "calc!1", None),
        app("Calculator", "CALC!1", None), // duplicate app_id
        app("Alpha", "a!1", Some(r"C:\Apps\Alpha\alpha.exe")),
        app("Alpha Clone", "a!2", Some(r"C:\Apps\Alpha\alpha.exe")), // same canonical exe
        app("Notes", "n!1", Some(r"C:\Apps\VendorA\notes.exe")),
        app("Notes", "n!2", Some(r"C:\Apps\VendorB\notes.exe")),
    ];
    let dir = build_directory(&raw);
    let names: Vec<&str> = dir.apps.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(
        names,
        ["7-Zip", "Alpha", "Calculator", "Éditor", "Notes", "Notes"]
    );
    assert_eq!(dir.apps[4].detail.as_deref(), Some("VendorA"));
    assert_eq!(dir.apps[5].detail.as_deref(), Some("VendorB"));

    // `#` present because of 7-Zip; `E` points to Éditor; `B` disabled
    let hash = dir.letters.iter().find(|l| l.letter == '#').expect("#");
    assert_eq!(hash.first_app, Some(0));
    let b = dir.letters.iter().find(|l| l.letter == 'B').expect("B");
    assert!(!b.enabled && b.first_app.is_none());
    let e = dir.letters.iter().find(|l| l.letter == 'E').expect("E");
    assert_eq!(e.first_app, Some(3));
}

#[test]
fn search_all_includes_folder_members_and_deduplicates_installed_apps() {
    let mut loose = pinned_group();
    loose.items.push(Item::new(
        Target::App("ms.edge".into()),
        Some("Browser".into()), // renamed alias!
    ));
    let mut dev = Group::new("Development");
    dev.at = Some(0);
    dev.items.push(Item::new(
        Target::App("ms.vscode".into()),
        Some("Visual Studio Code".into()),
    ));
    let board = Board {
        groups: vec![loose, dev],
        ..Board::default()
    };
    let dir = build_directory(&[
        app("Microsoft Edge", "ms.edge", None),
        app("Visual Studio Code", "ms.vscode", None),
        app("Microsoft To Do", "ms.todo", None),
    ]);

    // Query matches installed name of renamed pin ("Microsoft Edge"), folder member, and unpinned app
    let res = search_all(&board, &dir, "micro");
    assert_eq!(res.pinned.len(), 1);
    assert_eq!(res.pinned[0].at, ItemRef::new(0, 0));
    assert_eq!(res.pinned[0].folder_name, None);
    assert_eq!(res.apps.len(), 1);
    assert_eq!(dir.apps[res.apps[0]].name, "Microsoft To Do");

    // Folder member carries its folder name
    let dev_res = search_all(&board, &dir, "code");
    assert_eq!(dev_res.pinned.len(), 1);
    assert_eq!(dev_res.pinned[0].at, ItemRef::new(1, 0));
    assert_eq!(
        dev_res.pinned[0].folder_name.as_deref(),
        Some("Development")
    );
    assert!(dev_res.apps.is_empty());
}
