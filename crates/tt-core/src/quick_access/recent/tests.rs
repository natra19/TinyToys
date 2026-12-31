use super::*;

fn app(name: &str, id: &str, exe: Option<&str>) -> InstalledApp {
    InstalledApp {
        name: name.into(),
        app_id: id.into(),
        exe_path: exe.map(str::to_owned),
    }
}

fn win(aumid: Option<&str>, exe: Option<&str>) -> OpenWindow {
    OpenWindow {
        app_user_model_id: aumid.map(str::to_owned),
        process_app_user_model_id: None,
        exe_path: exe.map(str::to_owned),
    }
}

#[test]
fn recent_store_round_trips_only_id_and_timestamp() {
    let mut entries = Vec::new();
    record_launch(&mut entries, "calc!app", 100);
    record_launch(&mut entries, "edge!app", 200);
    record_launch(&mut entries, "CALC!APP", 300);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].launched_at, 300);

    let text = to_toml_recent(&entries).expect("toml");
    assert!(text.contains("app_id"));
    assert!(text.contains("launched_at"));
    assert!(!text.contains("title"));
    let parsed = parse_recent(text.as_bytes());
    assert_eq!(parsed, entries);

    assert!(remove_launch(&mut entries, "edge!app"));
    assert_eq!(entries.len(), 1);
}

#[test]
fn merge_puts_open_windows_in_z_order_then_qa_launches_excludes_tinytoys_and_caps_at_12() {
    let installed = vec![
        app(
            "TinyToys",
            "tinytoys!app",
            Some(r"C:\Apps\TinyToys\tinytoys.exe"),
        ),
        app("Calculator", "calc!app", None),
        app(
            "Visual Studio Code",
            "vscode!app",
            Some(r"C:\Apps\Code\Code.exe"),
        ),
        app(
            "Blender",
            "blender!app",
            Some(r"C:\Apps\Blender\blender.exe"),
        ),
        app("Outlook", "outlook!app", None),
    ];
    let windows = vec![
        win(None, Some(r"C:\Apps\TinyToys\tinytoys.exe")), // excluded
        win(None, Some(r"C:\Apps\Code\Code.exe")),
        win(Some("calc!app"), None),
        win(None, Some(r"C:\Apps\Code\Code.exe")), // duplicate window of VS Code
        win(None, Some(r"C:\Unknown\uninstalled.exe")), // not in installed apps
    ];
    let launches = vec![
        RecentLaunch {
            app_id: "blender!app".into(),
            launched_at: 500,
        },
        RecentLaunch {
            app_id: "calc!app".into(),
            launched_at: 400,
        },
        RecentLaunch {
            app_id: "removed!app".into(), // no longer installed
            launched_at: 300,
        },
        RecentLaunch {
            app_id: "outlook!app".into(),
            launched_at: 200,
        },
    ];
    let merged = merge_recent(
        &windows,
        &launches,
        &installed,
        Some(r"C:\Apps\TinyToys\tinytoys.exe"),
    );
    let summary: Vec<(&str, bool, Option<u64>)> = merged
        .iter()
        .map(|e| (e.name.as_str(), e.running, e.launched_at))
        .collect();
    assert_eq!(
        summary,
        [
            ("Visual Studio Code", true, None), // open, no invented time
            ("Calculator", true, Some(400)),    // open and started from QA
            ("Blender", false, Some(500)),
            ("Outlook", false, Some(200)),
        ]
    );
}

#[test]
fn merge_caps_at_twelve() {
    let installed: Vec<InstalledApp> = (0..15)
        .map(|i| app(&format!("App{i}"), &format!("app{i}!a"), None))
        .collect();
    let launches: Vec<RecentLaunch> = (0..15)
        .map(|i| RecentLaunch {
            app_id: format!("app{i}!a"),
            launched_at: 1000 - i as u64,
        })
        .collect();
    let merged = merge_recent(&[], &launches, &installed, None);
    assert_eq!(merged.len(), MAX_RECENT);
}

#[test]
fn relative_time_formats_honestly() {
    assert_eq!(format_relative_time(1000, 1020, |_| "x".into()), "Just now");
    assert_eq!(
        format_relative_time(1000, 1240, |_| "x".into()),
        "4 min ago"
    );
    assert_eq!(
        format_relative_time(1000, 4600, |_| "x".into()),
        "1 hour ago"
    );
    assert_eq!(
        format_relative_time(1000, 11800, |_| "x".into()),
        "3 hours ago"
    );
    assert_eq!(
        format_relative_time(1000, 100_000, |_| "x".into()),
        "Yesterday"
    );
    assert_eq!(
        format_relative_time(1000, 300_000, |_| "Dec 28".into()),
        "Dec 28"
    );
}
