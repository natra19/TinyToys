use std::path::PathBuf;

use super::*;

/// An ordinary window.
fn window(id: isize) -> RawWindow {
    RawWindow {
        window: id,
        pid: id as u32,
        title: format!("w{id}"),
        last_active_popup: id,
        visible: true,
        ..RawWindow::default()
    }
}

fn ids(windows: Vec<RawWindow>, foreground: isize, excluded: &[isize]) -> Vec<isize> {
    let snapshot = Snapshot {
        windows,
        foreground,
    };
    listed(&snapshot, excluded)
        .into_iter()
        .map(|e| snapshot.windows[e.target].window)
        .collect()
}

#[test]
fn hidden_cloaked_tool_untitled_core_and_deleted_windows_are_left_out() {
    let windows = vec![
        window(1),
        RawWindow {
            visible: false,
            ..window(2)
        },
        RawWindow {
            cloaked: true,
            ..window(3)
        },
        RawWindow {
            tool_window: true,
            ..window(4)
        },
        RawWindow {
            no_activate: true,
            ..window(5)
        },
        RawWindow {
            title: String::new(),
            ..window(6)
        },
        RawWindow {
            class: "Windows.UI.Core.CoreWindow".into(),
            ..window(7)
        },
        RawWindow {
            task_list_deleted: true,
            ..window(8)
        },
        RawWindow {
            tool_window: true,
            app_window: true,
            ..window(9)
        },
        RawWindow {
            no_activate: true,
            app_window: true,
            ..window(10)
        },
        RawWindow {
            class: "ApplicationFrameWindow".into(),
            ..window(11)
        },
        RawWindow {
            elevated: true,
            hung: true,
            ..window(12)
        },
    ];
    assert_eq!(ids(windows, 0, &[]), [1, 9, 10, 11, 12]);
}

#[test]
fn an_owner_group_gives_its_last_active_visible_popup_once() {
    let owner = RawWindow {
        last_active_popup: 2,
        ..window(1)
    };
    let dialog = RawWindow {
        owner: 1,
        ..window(2)
    };
    assert_eq!(ids(vec![dialog.clone(), owner.clone()], 0, &[]), [2]);
    let hidden = RawWindow {
        visible: false,
        ..dialog.clone()
    };
    assert_eq!(ids(vec![hidden, owner.clone()], 0, &[]), [1]);
    // A popup with its own taskbar button is a window of its own.
    let own = RawWindow {
        app_window: true,
        ..dialog
    };
    assert_eq!(ids(vec![own, owner], 0, &[]), [2, 1]);
}

#[test]
fn a_popup_of_an_unlisted_owner_is_left_out() {
    let owner = RawWindow {
        tool_window: true,
        last_active_popup: 2,
        ..window(1)
    };
    let dialog = RawWindow {
        owner: 1,
        ..window(2)
    };
    assert!(ids(vec![dialog, owner], 0, &[]).is_empty());
}

#[test]
fn excluded_windows_are_left_out() {
    assert_eq!(ids(vec![window(1), window(2)], 0, &[1]), [2]);
}

#[test]
fn the_foreground_window_is_first_and_topmost_ones_follow_the_normal_ones() {
    let top = RawWindow {
        topmost: true,
        ..window(1)
    };
    let windows = vec![top, window(2), window(3), window(4)];
    assert_eq!(ids(windows.clone(), 3, &[]), [3, 2, 4, 1]);
    assert_eq!(ids(windows, 0, &[]), [2, 3, 4, 1]);
}

#[test]
fn a_foreground_popup_puts_its_group_first() {
    let owner = RawWindow {
        last_active_popup: 3,
        ..window(2)
    };
    let popup = RawWindow {
        owner: 2,
        ..window(3)
    };
    let older = RawWindow {
        owner: 2,
        visible: true,
        ..window(4)
    };
    let windows = vec![window(1), older, popup, owner];
    assert_eq!(ids(windows, 4, &[]), [3, 1]);
}

#[test]
fn identity_prefers_the_window_id_then_the_process_id_then_the_path() {
    let mut w = window(1);
    assert_eq!(app_identity(&w), "pid:1");
    w.exe = Some(PathBuf::from(r"C:\Apps\Tool.exe"));
    assert_eq!(app_identity(&w), r"exe:c:\apps\tool.exe");
    w.process_app_id = Some("Pkg!App".into());
    assert_eq!(app_identity(&w), "id:pkg!app");
    w.window_app_id = Some("Own.Id".into());
    assert_eq!(app_identity(&w), "id:own.id");
}

#[test]
fn the_name_is_the_display_name_then_the_description_then_the_file_name() {
    let mut w = window(1);
    assert_eq!(app_name(&w), "App");
    w.exe = Some(PathBuf::from(r"C:\Apps\Tool.exe"));
    assert_eq!(app_name(&w), "Tool");
    w.description = Some("The Tool".into());
    assert_eq!(app_name(&w), "The Tool");
    w.display_name = Some("Tool Store".into());
    assert_eq!(app_name(&w), "Tool Store");

    // Windows Explorer is shown as File Explorer.
    let mut explorer = window(2);
    explorer.description = Some("Windows Explorer".into());
    assert_eq!(app_name(&explorer), "File Explorer");
}

#[test]
fn a_title_loses_a_trailing_app_name_only_after_a_separator() {
    assert_eq!(short_title("a - b - Editor", "editor"), "a - b");
    assert_eq!(short_title("note \u{2013} Editor", "Editor"), "note");
    assert_eq!(short_title("note \u{2014} A - B", "A - B"), "note");
    assert_eq!(short_title("Editor", "Editor"), "Editor");
    assert_eq!(short_title("My Editor", "Editor"), "My Editor");
    assert_eq!(short_title(" - Editor", "Editor"), " - Editor");
    assert_eq!(short_title("ghi chú - Sổ", "SỔ"), "ghi chú");
}

#[test]
fn browser_and_explorer_titles_strip_certain_suffixes_without_guessing() {
    // Real Microsoft Edge title with zero-width space, Personal profile, and "and N more pages".
    assert_eq!(
        short_title(
            "Xem phim online ... and 4 more pages - Personal - Microsoft\u{200b} Edge",
            "Microsoft Edge"
        ),
        "Xem phim online ..."
    );
    assert_eq!(
        short_title(
            "Release notes and 1 more page - Work - Microsoft\u{200b} Edge",
            "Microsoft Edge"
        ),
        "Release notes"
    );
    // Custom profile directly following "and N more pages" is certain.
    assert_eq!(
        short_title(
            "Design spec and 12 more pages - Studio - Microsoft\u{200b} Edge",
            "Microsoft Edge"
        ),
        "Design spec"
    );
    // Known profiles without "and N more pages".
    assert_eq!(
        short_title("Inbox - Work - Microsoft\u{200b} Edge", "Microsoft Edge"),
        "Inbox"
    );
    assert_eq!(
        short_title("Dashboard - Profile 1 - Google Chrome", "Google Chrome"),
        "Dashboard"
    );
    assert_eq!(
        short_title("Search - InPrivate - Microsoft Edge", "Microsoft Edge"),
        "Search"
    );
    // File Explorer under both "File Explorer" and raw "Windows Explorer".
    assert_eq!(
        short_title("release - File Explorer", "File Explorer"),
        "release"
    );
    assert_eq!(
        short_title("release - File Explorer", "Windows Explorer"),
        "release"
    );
    // Never guess on arbitrary page subtitles or non-browser titles.
    assert_eq!(
        short_title("Intro - Part 2 - Google Chrome", "Google Chrome"),
        "Intro - Part 2"
    );
    assert_eq!(
        short_title("Issue #42 - TinyToys - Microsoft Edge", "Microsoft Edge"),
        "Issue #42 - TinyToys"
    );
    assert_eq!(
        short_title("Notes and 4 more pages - Editor", "Editor"),
        "Notes and 4 more pages"
    );
    // Never return an empty string if only "and N more pages" preceded the profile.
    assert_eq!(
        short_title(
            "and 4 more pages - Personal - Microsoft Edge",
            "Microsoft Edge"
        ),
        "and 4 more pages"
    );
}
